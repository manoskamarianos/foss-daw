//! Regions: the blocks on an instrument track's timeline. Each one shows a stretch of its
//! own content: its notes (see `notes.rs`).
//!
//! Times are whole ticks, 960 to a beat, so they never drift and triplets land exactly.
//! The content is stored apart from the region, under its own ID, so that linked copies
//! (several regions sharing one content) can be added later.

use super::Project;
use super::notes::MidiContent;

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
}

impl Region {
    pub fn end(&self) -> Ticks {
        self.start + self.length
    }
}

impl Project {
    /// Whether a track can hold regions: only instrument tracks (synths and plugins) can.
    pub fn accepts_regions(&self, track: usize) -> bool {
        self.tracks
            .get(track)
            .is_some_and(|t| t.source.slot().is_some())
    }

    /// Adds an empty region to an instrument track, and returns its ID.
    pub fn add_region(&mut self, track: usize, start: Ticks, length: Ticks) -> Option<RegionId> {
        if !self.accepts_regions(track) {
            return None;
        }
        let content = self.new_content(MidiContent::default());
        let region = Region {
            id: self.new_region_id(),
            start: start.max(0),
            length: length.max(MIN_REGION_LENGTH),
            offset: 0,
            content,
        };
        let id = region.id;
        self.tracks[track].regions.push(region);
        Some(id)
    }

    pub fn region(&self, id: RegionId) -> Option<&Region> {
        let (track, index) = self.find_region(id)?;
        Some(&self.tracks[track].regions[index])
    }

    /// Moves a region to `start` on `track`. Moving onto a track that can't hold regions
    /// keeps it on its own track. A region moved to another track lands on top there.
    pub fn move_region(&mut self, id: RegionId, start: Ticks, track: usize) {
        let Some((from, index)) = self.find_region(id) else {
            return;
        };
        let to = if self.accepts_regions(track) {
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
    }

    /// Moves a region's right edge to `end`, keeping its left edge.
    pub fn trim_region_end(&mut self, id: RegionId, end: Ticks) {
        if let Some(region) = self.region_mut(id) {
            region.length = (end - region.start).max(MIN_REGION_LENGTH);
        }
    }

    pub fn delete_region(&mut self, id: RegionId) {
        if let Some((track, index)) = self.find_region(id) {
            let region = self.tracks[track].regions.remove(index);
            self.contents.remove(&region.content);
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
        let copy = self
            .contents
            .get(&first.content)
            .cloned()
            .unwrap_or_default();
        let content = self.new_content(copy);
        let new_id = self.new_region_id();

        let first = &mut self.tracks[track].regions[index];
        let second = Region {
            id: new_id,
            start: at,
            length: first.end() - at,
            offset: first.offset + (at - first.start),
            content,
        };
        first.length = at - first.start;
        self.tracks[track].regions.insert(index + 1, second);
        Some(new_id)
    }

    /// Frees the contents of regions that are going away with their track.
    pub(super) fn forget_regions(&mut self, regions: &[Region]) {
        for region in regions {
            self.contents.remove(&region.content);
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
}
