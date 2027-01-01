//! Notes: what a MIDI region's content holds.
//!
//! A note's time is counted from the beginning of its content, not of the song, so
//! moving a region moves its notes along with it. The functions here take and give song
//! times, though, because that's what the screen shows; they do the conversion.

use super::Project;
use super::regions::{RegionId, TICKS_PER_BEAT, Ticks};

/// The shortest a note can be: a 64th note.
pub const MIN_NOTE_LENGTH: Ticks = TICKS_PER_BEAT / 16;
/// The highest MIDI note number.
pub(super) const TOP_PITCH: u8 = 127;
/// How hard new notes are played, from 0 to 1, until there's a velocity editor.
const DEFAULT_VELOCITY: f32 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoteId(u64);

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: NoteId,
    /// When it starts, counted from the beginning of its content.
    pub start: Ticks,
    pub length: Ticks,
    /// The MIDI note number: 60 is middle C.
    pub pitch: u8,
    pub velocity: f32,
}

impl Note {
    pub fn end(&self) -> Ticks {
        self.start + self.length
    }
}

/// What a MIDI region plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiContent {
    pub notes: Vec<Note>,
}

impl Project {
    /// A region's notes, with where its content begins on the timeline (add that to a
    /// note's start to get its song time).
    pub fn region_notes(&self, region: RegionId) -> Option<(Ticks, &[Note])> {
        let region = self.region(region)?;
        let content = self.contents.get(&region.content)?;
        Some((region.start - region.offset, &content.notes))
    }

    /// Adds a note at song time `start`, and returns its ID.
    pub fn add_note(
        &mut self,
        region: RegionId,
        start: Ticks,
        length: Ticks,
        pitch: u8,
    ) -> Option<NoteId> {
        let id = self.new_note_id();
        let (origin, content) = self.content_mut(region)?;
        content.notes.push(Note {
            id,
            start: (start - origin).max(0),
            length: length.max(MIN_NOTE_LENGTH),
            pitch: pitch.min(TOP_PITCH),
            velocity: DEFAULT_VELOCITY,
        });
        Some(id)
    }

    /// Moves a note to song time `start` and to `pitch`, keeping its length.
    pub fn move_note(&mut self, region: RegionId, note: NoteId, start: Ticks, pitch: u8) {
        if let Some((origin, note)) = self.note_mut(region, note) {
            note.start = (start - origin).max(0);
            note.pitch = pitch.min(TOP_PITCH);
        }
    }

    /// Moves a note's beginning to song time `start`, keeping its end.
    pub fn trim_note_start(&mut self, region: RegionId, note: NoteId, start: Ticks) {
        if let Some((origin, note)) = self.note_mut(region, note) {
            let end = note.end();
            let start = (start - origin).max(0).min(end - MIN_NOTE_LENGTH);
            note.start = start;
            note.length = end - start;
        }
    }

    /// Moves a note's end to song time `end`, keeping its beginning.
    pub fn trim_note_end(&mut self, region: RegionId, note: NoteId, end: Ticks) {
        if let Some((origin, note)) = self.note_mut(region, note) {
            note.length = (end - origin - note.start).max(MIN_NOTE_LENGTH);
        }
    }

    pub fn delete_note(&mut self, region: RegionId, note: NoteId) {
        if let Some((_, content)) = self.content_mut(region) {
            content.notes.retain(|n| n.id != note);
        }
    }

    pub(super) fn new_note_id(&mut self) -> NoteId {
        NoteId(self.new_id())
    }

    /// A region's content, with where it begins on the timeline.
    fn content_mut(&mut self, region: RegionId) -> Option<(Ticks, &mut MidiContent)> {
        let region = self.region(region)?;
        let (origin, content) = (region.start - region.offset, region.content);
        Some((origin, self.contents.get_mut(&content)?))
    }

    fn note_mut(&mut self, region: RegionId, note: NoteId) -> Option<(Ticks, &mut Note)> {
        let (origin, content) = self.content_mut(region)?;
        let note = content.notes.iter_mut().find(|n| n.id == note)?;
        Some((origin, note))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: Ticks = 4 * TICKS_PER_BEAT;

    /// A project with one instrument track, holding a one-bar region at bar 2.
    fn project() -> (Project, RegionId) {
        let mut project = Project::new(48_000.0);
        project.add_synth().unwrap();
        let region = project.add_region(0, BAR, BAR).unwrap();
        (project, region)
    }

    fn only_note(project: &Project, region: RegionId) -> Note {
        let (_, notes) = project.region_notes(region).unwrap();
        assert_eq!(notes.len(), 1);
        notes[0].clone()
    }

    #[test]
    fn notes_are_stored_relative_to_their_region() {
        let (mut project, region) = project();
        project.add_note(region, BAR + 960, 480, 60).unwrap();
        assert_eq!(only_note(&project, region).start, 960);

        // Moving the region takes the note with it.
        project.move_region(region, 3 * BAR, 0);
        let (origin, notes) = project.region_notes(region).unwrap();
        assert_eq!(origin + notes[0].start, 3 * BAR + 960);
    }

    #[test]
    fn trimming_a_region_leaves_its_notes_where_they_were() {
        let (mut project, region) = project();
        project.add_note(region, BAR + 960, 480, 60).unwrap();
        project.trim_region_start(region, BAR + 480);
        let (origin, notes) = project.region_notes(region).unwrap();
        assert_eq!(origin + notes[0].start, BAR + 960, "same song time");
    }

    #[test]
    fn notes_move_resize_and_stay_in_range() {
        let (mut project, region) = project();
        let id = project.add_note(region, BAR, 480, 60).unwrap();

        project.move_note(region, id, BAR + 960, 200);
        let note = only_note(&project, region);
        assert_eq!(
            (note.start, note.pitch),
            (960, 127),
            "pitch tops out at 127"
        );

        project.move_note(region, id, 0, 60);
        assert_eq!(
            only_note(&project, region).start,
            0,
            "not before the content"
        );

        project.trim_note_end(region, id, BAR + 960);
        assert_eq!(only_note(&project, region).length, 960);
        project.trim_note_end(region, id, 0);
        assert_eq!(only_note(&project, region).length, MIN_NOTE_LENGTH);

        project.trim_note_end(region, id, BAR + 960);
        project.trim_note_start(region, id, BAR + 480);
        let note = only_note(&project, region);
        assert_eq!((note.start, note.end()), (480, 960), "the end stays");
    }

    #[test]
    fn deleting_a_note_removes_only_that_note() {
        let (mut project, region) = project();
        let a = project.add_note(region, BAR, 480, 60).unwrap();
        project.add_note(region, BAR, 480, 64).unwrap();
        project.delete_note(region, a);
        assert_eq!(only_note(&project, region).pitch, 64);
    }

    #[test]
    fn split_parts_have_separate_notes() {
        let (mut project, region) = project();
        project.add_note(region, BAR, 480, 60).unwrap();
        let second = project.split_region(region, BAR + 960).unwrap();
        let id = only_note(&project, second).id;
        project.delete_note(second, id);
        assert_eq!(
            only_note(&project, region).pitch,
            60,
            "the first part keeps it"
        );
    }
}
