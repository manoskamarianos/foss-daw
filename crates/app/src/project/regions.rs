//! Regions: the blocks on a track's timeline. Each one shows a stretch of its own content:
//! notes on an instrument track (see `notes.rs`), or an audio file on an audio track.
//!
//! An audio region plays at the audio's own speed, so its true offset and length are in
//! frames ([`AudioSpan`]). It starts on a tick, so it stays on its bar when the tempo changes,
//! and its `offset` and `length` in ticks are worked out from the frames at the current tempo.
//!
//! Times are whole ticks, 960 to a beat, so they never drift and triplets land exactly.
//! The content is stored apart from the region, under its own ID, so that linked copies
//! (several regions sharing one content) can be added later.

use super::notes::MidiContent;
use super::{Project, SourceSettings};
use std::sync::Arc;

/// Ticks in one beat.
pub const TICKS_PER_BEAT: Ticks = foss_daw_engine::TICKS_PER_BEAT;
/// The shortest a region can be: a sixteenth note.
pub const MIN_REGION_LENGTH: Ticks = TICKS_PER_BEAT / 4;

/// A time or a length, in ticks.
pub type Ticks = i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegionId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ContentId(u64);

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub id: RegionId,
    /// Where the region starts on the timeline.
    pub start: Ticks,
    pub length: Ticks,
    /// How far into its content the region begins. Trimming the left edge raises this, so
    /// the start of the content is hidden instead of moved.
    pub offset: Ticks,
    pub content: ContentId,
    /// For an audio region, the part of the file it plays. `None` for a MIDI region.
    pub audio: Option<AudioSpan>,
}

/// The part of an audio file a region plays, in frames at the project's sample rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioSpan {
    /// The first frame that plays: past 0 when the region's start was trimmed.
    pub offset: u64,
    pub length: u64,
}

/// What an audio region plays: an audio file, loaded as stereo at the project's sample rate.
#[derive(Clone, Debug)]
pub struct AudioContent {
    pub path: String,
    pub samples: Arc<[f32]>,
    /// The waveform, summed up for drawing: the lowest and highest sample of each block of
    /// [`PEAK_BLOCK`] frames, both sides together.
    pub peaks: Arc<[(f32, f32)]>,
}

/// How many frames each of [`AudioContent::peaks`] sums up.
pub const PEAK_BLOCK: usize = 256;

impl AudioContent {
    pub fn new(path: String, samples: Arc<[f32]>) -> Self {
        let peaks = samples
            .chunks(PEAK_BLOCK * 2)
            .map(|block| {
                let low = block.iter().copied().fold(0.0_f32, f32::min);
                let high = block.iter().copied().fold(0.0_f32, f32::max);
                (low, high)
            })
            .collect();
        Self {
            path,
            samples,
            peaks,
        }
    }

    pub fn frames(&self) -> u64 {
        self.samples.len() as u64 / 2
    }
}

/// Compared for undo. Audio is compared by which buffer it is, not sample by sample: it's
/// never edited in place, so the same buffer means the same audio.
impl PartialEq for AudioContent {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && Arc::ptr_eq(&self.samples, &other.samples)
    }
}

/// What a region holds, and so which tracks it can go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    /// Notes, on instrument tracks.
    Midi,
    /// Audio, on audio tracks.
    Audio,
}

impl Region {
    pub fn end(&self) -> Ticks {
        self.start + self.length
    }

    pub fn kind(&self) -> RegionKind {
        if self.audio.is_some() {
            RegionKind::Audio
        } else {
            RegionKind::Midi
        }
    }

    /// Works out an audio region's offset and length in ticks from its frames.
    pub(super) fn sync_ticks(&mut self, frames_per_tick: f64) {
        if let Some(span) = self.audio {
            self.offset = (span.offset as f64 / frames_per_tick).round() as Ticks;
            self.length = ((span.length as f64 / frames_per_tick).round() as Ticks).max(1);
        }
    }
}

impl Project {
    /// Which kind of region a track holds: MIDI on instrument tracks (synths and plugins),
    /// audio on audio tracks. Other tracks hold none.
    pub fn region_kind(&self, track: usize) -> Option<RegionKind> {
        match self.tracks.get(track)?.source {
            SourceSettings::Synth { .. } | SourceSettings::Plugin { .. } => Some(RegionKind::Midi),
            SourceSettings::Audio => Some(RegionKind::Audio),
            SourceSettings::Sine { .. } => None,
        }
    }

    /// Whether a track can hold regions of any kind.
    pub fn accepts_regions(&self, track: usize) -> bool {
        self.region_kind(track).is_some()
    }

    /// Adds an empty region to an instrument track, and returns its ID.
    pub fn add_region(&mut self, track: usize, start: Ticks, length: Ticks) -> Option<RegionId> {
        if self.region_kind(track) != Some(RegionKind::Midi) {
            return None;
        }
        let content = self.new_content(MidiContent::default());
        let region = Region {
            id: self.new_region_id(),
            start: start.max(0),
            length: length.max(MIN_REGION_LENGTH),
            offset: 0,
            content,
            audio: None,
        };
        let id = region.id;
        self.tracks[track].regions.push(region);
        Some(id)
    }

    /// Adds a region playing a whole audio file to an audio track, and returns its ID.
    pub fn add_audio_region(
        &mut self,
        track: usize,
        path: &str,
        start: Ticks,
    ) -> Result<RegionId, String> {
        if self.region_kind(track) != Some(RegionKind::Audio) {
            return Err("audio can only go on an audio track".to_string());
        }
        let content = self.load_audio(path)?;
        if content.frames() == 0 {
            return Err(format!("{path} has no audio in it"));
        }
        let span = AudioSpan {
            offset: 0,
            length: content.frames(),
        };
        let content = self.new_audio_content(content);
        let mut region = Region {
            id: self.new_region_id(),
            start: start.max(0),
            length: 0,
            offset: 0,
            content,
            audio: Some(span),
        };
        region.sync_ticks(self.frames_per_tick());
        let id = region.id;
        self.tracks[track].regions.push(region);
        Ok(id)
    }

    /// Loads an audio file, or shares it if the project already has it.
    pub(super) fn load_audio(&self, path: &str) -> Result<AudioContent, String> {
        if let Some(loaded) = self.audio.values().find(|c| c.path == path) {
            return Ok(loaded.clone());
        }
        let samples = crate::audio_file::load(path, self.sample_rate as u32)?;
        Ok(AudioContent::new(path.to_string(), samples))
    }

    /// What an audio region plays.
    pub fn audio_content(&self, region: &Region) -> Option<&AudioContent> {
        self.audio.get(&region.content)
    }

    pub fn region(&self, id: RegionId) -> Option<&Region> {
        let (track, index) = self.find_region(id)?;
        Some(&self.tracks[track].regions[index])
    }

    /// Moves a region to `start` on `track`. Moving onto a track that can't hold regions
    /// keeps it on its own track, and so does moving onto one of the wrong kind. A region moved to another track lands on top there.
    pub fn move_region(&mut self, id: RegionId, start: Ticks, track: usize) {
        let Some((from, index)) = self.find_region(id) else {
            return;
        };
        let kind = self.tracks[from].regions[index].kind();
        let to = if self.region_kind(track) == Some(kind) {
            track
        } else {
            from
        };
        let mut region = if to == from {
            self.tracks[from].regions[index].clone()
        } else {
            self.tracks[from].regions.remove(index)
        };
        region.start = start.max(0);
        if to == from {
            self.tracks[from].regions[index] = region;
        } else {
            self.tracks[to].regions.push(region);
        }
    }

    /// Moves a region's left edge to `start`, keeping its right edge: the content stays
    /// in place, and more or less of its beginning is hidden. It can't uncover anything
    /// before the content's beginning, or get shorter than the minimum.
    pub fn trim_region_start(&mut self, id: RegionId, start: Ticks) {
        let frames_per_tick = self.frames_per_tick();
        let Some(region) = self.region_mut(id) else {
            return;
        };
        let content_start = region.start - region.offset;
        let start = start
            .max(content_start)
            .max(0)
            .min(region.end() - MIN_REGION_LENGTH);
        let moved = start - region.start;
        region.offset += moved;
        region.length -= moved;
        region.start = start;
        if let Some(span) = &mut region.audio
            && moved != 0
        {
            // Keep the end where it is in the audio, frame for frame.
            let end = span.offset + span.length;
            let offset = span.offset as i64 + (moved as f64 * frames_per_tick).round() as i64;
            span.offset = (offset.max(0) as u64).min(end - 1);
            span.length = end - span.offset;
            region.sync_ticks(frames_per_tick);
        }
    }

    /// Moves a region's right edge to `end`, keeping its left edge. An audio region can't
    /// go past the end of its audio.
    pub fn trim_region_end(&mut self, id: RegionId, end: Ticks) {
        let frames_per_tick = self.frames_per_tick();
        let available = self
            .region(id)
            .and_then(|r| Some(self.audio.get(&r.content)?.frames() - r.audio?.offset));
        let Some(region) = self.region_mut(id) else {
            return;
        };
        let length = (end - region.start).max(MIN_REGION_LENGTH);
        match (&mut region.audio, available) {
            (Some(span), Some(available)) => {
                let frames = (length as f64 * frames_per_tick).round() as u64;
                span.length = frames.clamp(1, available.max(1));
                region.sync_ticks(frames_per_tick);
            }
            _ => region.length = length,
        }
    }

    pub fn delete_region(&mut self, id: RegionId) {
        if let Some((track, index)) = self.find_region(id) {
            let region = self.tracks[track].regions.remove(index);
            self.forget_regions(&[region]);
        }
    }

    /// Cuts a region in two at `at`, and returns the ID of the second part. Each part owns
    /// its own copy of the content, so editing one doesn't change the other.
    pub fn split_region(&mut self, id: RegionId, at: Ticks) -> Option<RegionId> {
        let (track, index) = self.find_region(id)?;
        let first = &self.tracks[track].regions[index];
        if at <= first.start || at >= first.end() {
            return None; // not inside the region
        }
        let content = match self.audio.get(&first.content) {
            Some(audio) => self.new_audio_content(audio.clone()),
            None => {
                let copy = self
                    .contents
                    .get(&first.content)
                    .cloned()
                    .unwrap_or_default();
                self.new_content(copy)
            }
        };
        let frames_per_tick = self.frames_per_tick();
        let new_id = self.new_region_id();

        let first = &mut self.tracks[track].regions[index];
        let mut second = Region {
            id: new_id,
            start: at,
            length: first.end() - at,
            offset: first.offset + (at - first.start),
            content,
            audio: None,
        };
        first.length = at - first.start;
        if let Some(span) = &mut first.audio {
            // Cut the audio on a frame, and give the rest to the second part.
            let cut = ((at - first.start) as f64 * frames_per_tick).round() as u64;
            let cut = cut.clamp(1, span.length.saturating_sub(1).max(1));
            let rest = AudioSpan {
                offset: span.offset + cut,
                length: span.length - cut,
            };
            span.length = cut;
            second.audio = Some(rest);
            first.sync_ticks(frames_per_tick);
            second.sync_ticks(frames_per_tick);
        }
        self.tracks[track].regions.insert(index + 1, second);
        Some(new_id)
    }

    /// Frees the contents of regions that are going away with their track.
    pub(super) fn forget_regions(&mut self, regions: &[Region]) {
        for region in regions {
            self.contents.remove(&region.content);
            self.audio.remove(&region.content);
        }
    }

    /// Which track a region is on.
    pub fn region_track(&self, id: RegionId) -> Option<usize> {
        self.find_region(id).map(|(track, _)| track)
    }

    /// Which track a region is on, and where in that track's list.
    pub(super) fn find_region(&self, id: RegionId) -> Option<(usize, usize)> {
        self.tracks.iter().enumerate().find_map(|(track, t)| {
            let index = t.regions.iter().position(|r| r.id == id)?;
            Some((track, index))
        })
    }

    fn region_mut(&mut self, id: RegionId) -> Option<&mut Region> {
        let (track, index) = self.find_region(id)?;
        Some(&mut self.tracks[track].regions[index])
    }

    pub(super) fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub(super) fn new_region_id(&mut self) -> RegionId {
        RegionId(self.new_id())
    }

    pub(super) fn new_content(&mut self, content: MidiContent) -> ContentId {
        let id = ContentId(self.new_id());
        self.contents.insert(id, content);
        id
    }

    pub(super) fn new_audio_content(&mut self, content: AudioContent) -> ContentId {
        let id = ContentId(self.new_id());
        self.audio.insert(id, content);
        id
    }

    /// How many frames a tick lasts at the current tempo.
    pub(super) fn frames_per_tick(&self) -> f64 {
        self.sample_rate as f64 * 60.0 / (self.tempo * TICKS_PER_BEAT as f64)
    }

    /// Works out every audio region's length and offset in ticks again, after the tempo changed.
    pub(super) fn sync_audio_ticks(&mut self) {
        let frames_per_tick = self.frames_per_tick();
        for region in self.tracks.iter_mut().flat_map(|t| &mut t.regions) {
            region.sync_ticks(frames_per_tick);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: Ticks = 4 * TICKS_PER_BEAT;

    /// A project with an instrument track (0) and a sine track (1).
    fn project() -> Project {
        let mut project = Project::new(48_000.0);
        project.add_synth().unwrap();
        project.add_sine(440.0);
        project
    }

    #[test]
    fn only_instrument_tracks_take_regions() {
        let mut project = project();
        assert!(project.add_region(0, 0, BAR).is_some());
        assert!(project.add_region(1, 0, BAR).is_none(), "a sine track");
        assert!(project.add_region(7, 0, BAR).is_none(), "no such track");
    }

    #[test]
    fn regions_move_along_time_and_between_instrument_tracks() {
        let mut project = project();
        project.add_synth().unwrap(); // track 2
        let id = project.add_region(0, 0, BAR).unwrap();

        project.move_region(id, -500, 0);
        assert_eq!(
            project.region(id).unwrap().start,
            0,
            "nothing before the start"
        );

        project.move_region(id, BAR, 2);
        assert_eq!(project.tracks()[2].regions[0].start, BAR);
        assert!(project.tracks()[0].regions.is_empty());

        project.move_region(id, BAR, 1);
        assert_eq!(
            project.tracks()[2].regions.len(),
            1,
            "a sine track refuses it"
        );
    }

    #[test]
    fn trimming_the_start_hides_content_instead_of_moving_it() {
        let mut project = project();
        let id = project.add_region(0, BAR, BAR).unwrap();

        project.trim_region_start(id, BAR + 960);
        let region = project.region(id).unwrap();
        assert_eq!(
            (region.start, region.length, region.offset),
            (BAR + 960, BAR - 960, 960)
        );
        assert_eq!(region.end(), 2 * BAR, "the right edge stays");

        project.trim_region_start(id, 0);
        let region = project.region(id).unwrap();
        assert_eq!(region.start, BAR, "can't uncover more than the content has");
        assert_eq!(region.offset, 0);

        project.trim_region_start(id, 10 * BAR);
        assert_eq!(project.region(id).unwrap().length, MIN_REGION_LENGTH);
    }

    #[test]
    fn trimming_the_end_keeps_a_minimum_length() {
        let mut project = project();
        let id = project.add_region(0, 0, BAR).unwrap();
        project.trim_region_end(id, 2 * BAR);
        assert_eq!(project.region(id).unwrap().length, 2 * BAR);
        project.trim_region_end(id, -BAR);
        assert_eq!(project.region(id).unwrap().length, MIN_REGION_LENGTH);
    }

    #[test]
    fn splitting_makes_two_regions_with_their_own_content() {
        let mut project = project();
        let id = project.add_region(0, 0, BAR).unwrap();
        assert!(project.split_region(id, 0).is_none(), "not inside");
        assert!(project.split_region(id, BAR).is_none(), "not inside");

        let second = project.split_region(id, 960).unwrap();
        let (a, b) = (project.region(id).unwrap(), project.region(second).unwrap());
        assert_eq!((a.start, a.length), (0, 960));
        assert_eq!((b.start, b.length, b.offset), (960, BAR - 960, 960));
        assert_ne!(a.content, b.content);
        assert_eq!(project.contents.len(), 2);
    }

    #[test]
    fn deleting_regions_or_their_track_frees_their_content() {
        let mut project = project();
        let id = project.add_region(0, 0, BAR).unwrap();
        project.add_region(0, BAR, BAR).unwrap();
        project.delete_region(id);
        assert!(project.region(id).is_none());
        assert_eq!(project.contents.len(), 1);

        project.remove_track(0);
        assert!(project.contents.is_empty());
    }
    // Audio regions. At 120 BPM and 48 kHz a beat is 24,000 frames, and a tick 25.
    const BEAT: Ticks = TICKS_PER_BEAT;

    /// A project with an instrument, a sine and an audio track, and the path of a one-second
    /// WAV file.
    fn audio_project(name: &str) -> (Project, String) {
        let path = std::env::temp_dir()
            .join(name)
            .to_string_lossy()
            .into_owned();
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for n in 0..48_000 {
            writer.write_sample((n % 100) as i16 * 100).unwrap();
        }
        writer.finalize().unwrap();
        let mut project = project();
        project.add_audio_track();
        (project, path)
    }

    fn span(project: &Project, id: RegionId) -> (u64, u64) {
        let span = project.region(id).unwrap().audio.unwrap();
        (span.offset, span.length)
    }

    #[test]
    fn audio_goes_only_on_audio_tracks_and_notes_only_on_instrument_tracks() {
        let (mut project, wav) = audio_project("foss-daw-kinds.wav");

        assert!(project.add_audio_region(0, &wav, 0).is_err());
        assert!(project.add_audio_region(1, &wav, 0).is_err());
        assert!(project.add_region(2, 0, BAR).is_none());

        let audio = project.add_audio_region(2, &wav, BAR).unwrap();
        let region = project.region(audio).unwrap();
        assert_eq!(
            region.length,
            2 * BEAT,
            "one second is two beats at 120 BPM"
        );

        let notes = project.add_region(0, 0, BAR).unwrap();
        project.move_region(notes, 0, 2);
        project.move_region(audio, BAR, 0);
        assert_eq!(
            project.region_track(notes),
            Some(0),
            "notes stay off the audio track"
        );
        assert_eq!(
            project.region_track(audio),
            Some(2),
            "audio stays off the instrument"
        );
    }

    #[test]
    fn trimming_an_audio_regions_start_hides_audio_and_keeps_its_end() {
        let (mut project, wav) = audio_project("foss-daw-trim-start.wav");
        let id = project.add_audio_region(2, &wav, 0).unwrap();

        project.trim_region_start(id, BEAT);
        assert_eq!(span(&project, id), (24_000, 24_000));
        let region = project.region(id).unwrap();
        assert_eq!(
            (region.start, region.length, region.offset),
            (BEAT, BEAT, BEAT)
        );

        project.trim_region_start(id, -BAR);
        assert_eq!(
            span(&project, id),
            (0, 48_000),
            "nothing before the file's start"
        );
    }

    #[test]
    fn an_audio_region_cant_be_longer_than_its_audio() {
        let (mut project, wav) = audio_project("foss-daw-trim-end.wav");
        let id = project.add_audio_region(2, &wav, 0).unwrap();

        project.trim_region_end(id, BEAT);
        assert_eq!(span(&project, id), (0, 24_000));
        project.trim_region_end(id, 10 * BAR);
        assert_eq!(span(&project, id), (0, 48_000));
    }

    #[test]
    fn splitting_audio_cuts_it_on_a_frame_and_shares_the_file() {
        let (mut project, wav) = audio_project("foss-daw-split.wav");
        let first = project.add_audio_region(2, &wav, 0).unwrap();

        let second = project.split_region(first, BEAT).unwrap();

        assert_eq!(span(&project, first), (0, 24_000));
        assert_eq!(span(&project, second), (24_000, 24_000));
        let samples = |id| &project.audio[&project.region(id).unwrap().content].samples;
        assert!(
            Arc::ptr_eq(samples(first), samples(second)),
            "not loaded twice"
        );
    }

    #[test]
    fn after_a_tempo_change_audio_keeps_its_start_and_its_speed() {
        let (mut project, wav) = audio_project("foss-daw-tempo.wav");
        let id = project.add_audio_region(2, &wav, BAR).unwrap();

        project.set_tempo(60.0);

        let region = project.region(id).unwrap();
        assert_eq!(region.start, BAR, "still on its bar");
        assert_eq!(region.length, BEAT, "one second is a beat at 60 BPM");
        assert_eq!(span(&project, id), (0, 48_000), "the same audio");
    }

    #[test]
    fn the_audio_region_on_top_is_the_one_heard() {
        let (mut project, wav) = audio_project("foss-daw-overlap.wav");
        project.add_audio_region(2, &wav, 0).unwrap();
        project.add_audio_region(2, &wav, BEAT).unwrap(); // on top, from beat 2

        let clips = project.audio_clips(2);

        assert_eq!(clips.len(), 2);
        let parts: Vec<_> = clips.iter().map(|c| c.placement()).collect();
        assert_eq!(parts, [(0, 0, 24_000), (BEAT, 0, 48_000)]);
    }

    #[test]
    fn undo_brings_back_a_deleted_audio_region() {
        let (mut project, wav) = audio_project("foss-daw-undo-audio.wav");
        let id = project.add_audio_region(2, &wav, 0).unwrap();
        project.commit();
        project.delete_region(id);
        project.commit();

        project.undo();

        assert_eq!(span(&project, id), (0, 48_000));
        assert!(
            project
                .audio
                .contains_key(&project.region(id).unwrap().content)
        );
    }
}
