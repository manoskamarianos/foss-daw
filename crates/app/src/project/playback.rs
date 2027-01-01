//! Playback: turns the regions into what the engine plays: notes into the sequence, and
//! audio regions into clips.

use super::Project;
use super::regions::{Region, Ticks};
use foss_daw_engine::{AudioClip, NoteEvent};
use std::sync::Arc;

impl Project {
    /// Every note the song plays, as note-on and note-off events sorted by time.
    ///
    /// Only what can be seen plays. Notes hidden by a trim, or under a region on top, are
    /// left out, and a note is cut short where the visible part of its region ends.
    pub fn sequence(&self) -> Vec<NoteEvent> {
        let mut events = Vec::new();
        for (track, settings) in self.tracks.iter().enumerate() {
            for (index, region) in settings.regions.iter().enumerate() {
                let Some(content) = self.contents.get(&region.content) else {
                    continue;
                };
                let origin = region.start - region.offset;
                let parts = visible_parts(region, &settings.regions[index + 1..]);
                for note in &content.notes {
                    let start = origin + note.start;
                    let Some(&(_, part_end)) =
                        parts.iter().find(|(a, b)| (*a..*b).contains(&start))
                    else {
                        continue;
                    };
                    let event = |tick, velocity| NoteEvent {
                        tick,
                        track,
                        pitch: note.pitch,
                        velocity,
                    };
                    events.push(event(start, Some(note.velocity)));
                    events.push(event((origin + note.end()).min(part_end), None));
                }
            }
        }
        // At the same moment, notes end before new ones start, so a repeated note sounds again.
        events.sort_by_key(|e| (e.tick, e.velocity.is_some()));
        events
    }

    /// The clips an audio track plays. Like notes, only what can be seen plays: where a
    /// region lies on top of another, the top one is heard.
    pub(super) fn audio_clips(&self, track: usize) -> Vec<AudioClip> {
        let Some(settings) = self.tracks.get(track) else {
            return Vec::new();
        };
        let frames_per_tick = self.frames_per_tick();
        let mut clips = Vec::new();
        for (index, region) in settings.regions.iter().enumerate() {
            let (Some(span), Some(content)) = (region.audio, self.audio.get(&region.content))
            else {
                continue;
            };
            // Where in the audio a tick of the region falls. Its end is exact.
            let frame_at = |tick: Ticks| {
                if tick >= region.end() {
                    span.offset + span.length
                } else {
                    span.offset + ((tick - region.start) as f64 * frames_per_tick).round() as u64
                }
            };
            for (from, to) in visible_parts(region, &settings.regions[index + 1..]) {
                let (first, last) = (frame_at(from), frame_at(to));
                if last > first {
                    clips.push(AudioClip::new(
                        Arc::clone(&content.samples),
                        from,
                        first,
                        last - first,
                    ));
                }
            }
        }
        clips
    }
}

/// The stretches of `region` that none of the regions `above` it cover.
fn visible_parts(region: &Region, above: &[Region]) -> Vec<(Ticks, Ticks)> {
    let mut parts = vec![(region.start, region.end())];
    for cover in above {
        parts = parts
            .into_iter()
            .flat_map(|(a, b)| [(a, b.min(cover.start)), (a.max(cover.end()), b)])
            .filter(|(a, b)| a < b)
            .collect();
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{RegionId, TICKS_PER_BEAT};

    const BAR: Ticks = 4 * TICKS_PER_BEAT;

    /// A project with one instrument track, holding a one-bar region at bar 2.
    fn project() -> (Project, RegionId) {
        let mut project = Project::new(48_000.0);
        project.add_synth().unwrap();
        let region = project.add_region(0, BAR, BAR).unwrap();
        (project, region)
    }

    /// The sequence as (tick, pitch, true for note on).
    fn played(project: &Project) -> Vec<(Ticks, u8, bool)> {
        project
            .sequence()
            .iter()
            .map(|e| (e.tick, e.pitch, e.velocity.is_some()))
            .collect()
    }

    #[test]
    fn notes_play_at_their_song_time_and_stop_at_the_region_end() {
        let (mut project, region) = project();
        project.add_note(region, BAR, TICKS_PER_BEAT, 60);
        project.add_note(region, BAR + 3 * TICKS_PER_BEAT, BAR, 62); // runs past the end

        assert_eq!(
            played(&project),
            [
                (BAR, 60, true),
                (BAR + TICKS_PER_BEAT, 60, false),
                (BAR + 3 * TICKS_PER_BEAT, 62, true),
                (2 * BAR, 62, false),
            ]
        );
    }

    #[test]
    fn notes_hidden_by_a_trim_dont_play() {
        let (mut project, region) = project();
        project.add_note(region, BAR, TICKS_PER_BEAT, 60);
        project.add_note(region, BAR + 2 * TICKS_PER_BEAT, TICKS_PER_BEAT, 62);

        project.trim_region_start(region, BAR + TICKS_PER_BEAT);

        assert_eq!(
            played(&project),
            [
                (BAR + 2 * TICKS_PER_BEAT, 62, true),
                (BAR + 3 * TICKS_PER_BEAT, 62, false),
            ]
        );
    }

    #[test]
    fn a_region_on_top_hides_the_one_below() {
        let (mut project, below) = project();
        project.add_note(below, BAR, BAR, 60); // the whole bar
        project.add_note(below, BAR + 3 * TICKS_PER_BEAT, TICKS_PER_BEAT, 64);
        // On top, covering the second half of the bar.
        project
            .add_region(0, BAR + 2 * TICKS_PER_BEAT, BAR)
            .unwrap();

        assert_eq!(
            played(&project),
            [(BAR, 60, true), (BAR + 2 * TICKS_PER_BEAT, 60, false)],
            "the note is cut where the top region begins, and the one under it is gone"
        );
    }

    #[test]
    fn a_note_ends_before_the_same_pitch_starts_again() {
        let (mut project, region) = project();
        project.add_note(region, BAR + TICKS_PER_BEAT, TICKS_PER_BEAT, 60);
        project.add_note(region, BAR, TICKS_PER_BEAT, 60);

        assert_eq!(
            played(&project)[1..3],
            [
                (BAR + TICKS_PER_BEAT, 60, false),
                (BAR + TICKS_PER_BEAT, 60, true)
            ]
        );
    }
}
