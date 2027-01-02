//! Undo and redo, by snapshots: before each edit, a copy of the project's data is kept,
//! and undo puts the previous copy back.
//!
//! Only data is copied: tracks, regions, notes, mixer values, effects, tempo and the loop.
//! The running instruments and effects aren't (a plugin can't be copied). Each one has a
//! key that stays the same while it lives. When it's removed, its settings are kept by
//! key; when an undo needs it again, it's made again from those.
//!
//! The window decides when an edit is finished, so that one drag is one step: it calls
//! [`Project::commit`] once the mouse is let go.

use super::InsertSettings;
use super::inserts::EffectSettings;
use super::regions::{AudioContent, ContentId};
use super::{MidiContent, Project, SourceSettings, Ticks, TrackSettings};
use foss_daw_engine::{Command, Processor, Synth, Utility};
use std::collections::{HashMap, HashSet};

/// How many steps can be undone.
const MAX_STEPS: usize = 200;

/// The project's data at one moment: everything an undo puts back.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Snapshot {
    tempo: f64,
    master_gain: f32,
    master_pan: f32,
    master_width: f32,
    master_muted: bool,
    metronome: bool,
    loop_range: Option<(Ticks, Ticks)>,
    looping: bool,
    tracks: Vec<TrackSettings>,
    master_inserts: Vec<InsertSettings>,
    contents: HashMap<ContentId, MidiContent>,
    audio: HashMap<ContentId, AudioContent>,
    /// Which processor was in each slot, by key.
    keys: HashMap<usize, u64>,
}

/// A snapshot, and a number that tells versions apart (for "unsaved changes").
type Version = (Snapshot, u64);

pub(super) struct History {
    undo: Vec<Version>,
    redo: Vec<Version>,
    /// The state as of the last commit.
    current: Version,
    last_number: u64,
    /// The version number that was last saved to (or loaded from) a file.
    saved: u64,
}

impl History {
    /// A fresh history, starting at `start`, which counts as saved.
    pub(super) fn new(start: Snapshot) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            current: (start, 0),
            last_number: 0,
            saved: 0,
        }
    }
}

/// How to make an instrument or effect again.
enum Recipe {
    Synth,
    Utility(f32),
    Plugin { path: String, id: String },
}

impl Project {
    /// Finishes an edit: if anything changed since the last commit, the state before it
    /// becomes an undo step. Cheap when nothing changed, so it can run every frame.
    pub fn commit(&mut self) {
        if !self.differs_from(&self.history.current.0) {
            return;
        }
        let number = self.history.last_number + 1;
        self.history.last_number = number;
        let now = (self.snapshot(), number);
        let before = std::mem::replace(&mut self.history.current, now);
        self.history.undo.push(before);
        if self.history.undo.len() > MAX_STEPS {
            self.history.undo.remove(0);
        }
        self.history.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty() || self.differs_from(&self.history.current.0)
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// Goes back one step. Returns the engine commands, and warnings about anything that
    /// couldn't come back (a plugin whose file is gone, say).
    pub fn undo(&mut self) -> (Vec<Command>, Vec<String>) {
        self.commit(); // an edit still in progress counts as a step
        let Some(previous) = self.history.undo.pop() else {
            return (Vec::new(), Vec::new());
        };
        let (snapshot, number) = previous;
        let now = std::mem::replace(&mut self.history.current, (snapshot.clone(), number));
        self.history.redo.push(now);
        self.go_to(snapshot, number)
    }

    /// Goes forward again, after an undo.
    pub fn redo(&mut self) -> (Vec<Command>, Vec<String>) {
        let Some(next) = self.history.redo.pop() else {
            return (Vec::new(), Vec::new());
        };
        let (snapshot, number) = next;
        let now = std::mem::replace(&mut self.history.current, (snapshot.clone(), number));
        self.history.undo.push(now);
        self.go_to(snapshot, number)
    }

    /// Whether the project changed since it was last saved or loaded.
    pub fn has_unsaved_changes(&self) -> bool {
        self.history.current.1 != self.history.saved || self.differs_from(&self.history.current.0)
    }

    /// Notes that the project as it is now has been saved.
    pub(super) fn mark_saved(&mut self) {
        self.commit();
        self.history.saved = self.history.current.1;
    }

    /// Starts the history over, at the project as it is now: after loading a file.
    pub(super) fn reset_history(&mut self) {
        self.history = History::new(self.snapshot());
        self.stash.clear();
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            tempo: self.tempo,
            master_gain: self.master_gain,
            master_pan: self.master_pan,
            master_width: self.master_width,
            master_muted: self.master_muted,
            metronome: self.metronome,
            loop_range: self.loop_range,
            looping: self.looping,
            tracks: self.tracks.clone(),
            master_inserts: self.master_inserts.clone(),
            contents: self.contents.clone(),
            audio: self.audio.clone(),
            keys: self.keys.clone(),
        }
    }

    /// Whether the project differs from a snapshot. Compares in place, without copying.
    fn differs_from(&self, s: &Snapshot) -> bool {
        self.tempo != s.tempo
            || self.master_gain != s.master_gain
            || self.master_pan != s.master_pan
            || self.master_width != s.master_width
            || self.master_muted != s.master_muted
            || self.metronome != s.metronome
            || self.loop_range != s.loop_range
            || self.looping != s.looping
            || self.tracks != s.tracks
            || self.master_inserts != s.master_inserts
            || self.contents != s.contents
            || self.audio != s.audio
            || self.keys != s.keys
    }

    /// Takes a processor out of its slot for good (as far as this project knows). A plugin's
    /// settings are kept first, in case an undo needs it back.
    pub(super) fn retire_slot(&mut self, slot: usize) -> Command {
        if let Some(key) = self.keys.remove(&slot)
            && let Some(plugin) = self.plugin_in_slot(slot)
        {
            plugin.close_editor();
            if let Ok(Some(state)) = plugin.save_state() {
                self.stash.insert(key, state);
            }
        }
        Command::ClearSlot { slot }
    }

    /// Puts the project into the state of `snapshot`. Processors still running are kept
    /// where they are; ones that are gone are made again, in new slots; ones the snapshot
    /// doesn't have are taken out.
    fn go_to(&mut self, mut snapshot: Snapshot, number: u64) -> (Vec<Command>, Vec<String>) {
        let mut fill = Vec::new();
        let mut warnings = Vec::new();
        let running: HashMap<u64, usize> = self.keys.iter().map(|(&s, &k)| (k, s)).collect();
        let mut wanted = HashSet::new();
        let mut new_slots = HashMap::new(); // the snapshot's slot numbers → today's

        for (old_slot, recipe) in recipes(&snapshot) {
            let Some(&key) = snapshot.keys.get(&old_slot) else {
                continue;
            };
            wanted.insert(key);
            if let Some(&slot) = running.get(&key) {
                new_slots.insert(old_slot, slot);
                continue;
            }
            // Gone since: make it again. Its slot stays taken even if that fails, so it
            // plays silence instead of whatever might land there later.
            match self.take_slot() {
                Ok(slot) => {
                    self.keys.insert(slot, key);
                    new_slots.insert(old_slot, slot);
                    match self.make(recipe, key, slot, &mut warnings) {
                        Ok(processor) => fill.push(Command::SetSlot { slot, processor }),
                        Err(e) => warnings.push(e),
                    }
                }
                Err(e) => {
                    warnings.push(e);
                    new_slots.insert(old_slot, usize::MAX); // no such slot: skipped
                }
            }
        }

        // What runs now but isn't in the snapshot goes, once nothing uses it.
        let unwanted: Vec<usize> = self
            .keys
            .iter()
            .filter(|(_, key)| !wanted.contains(key))
            .map(|(&slot, _)| slot)
            .collect();
        let clear: Vec<Command> = unwanted.into_iter().map(|s| self.retire_slot(s)).collect();

        renumber(&mut snapshot, &new_slots);
        self.tempo = snapshot.tempo;
        self.master_gain = snapshot.master_gain;
        self.master_pan = snapshot.master_pan;
        self.master_width = snapshot.master_width;
        self.master_muted = snapshot.master_muted;
        self.metronome = snapshot.metronome;
        self.loop_range = snapshot.loop_range;
        self.looping = snapshot.looping;
        self.tracks = snapshot.tracks;
        self.master_inserts = snapshot.master_inserts;
        self.contents = snapshot.contents;
        self.audio = snapshot.audio;
        // The slots moved, so remember this state as it really is now.
        self.history.current = (self.snapshot(), number);

        let mut commands = fill;
        commands.extend([
            Command::SetTempo(self.tempo),
            Command::SetMasterGain(self.master_gain),
            Command::SetMasterPan(self.master_pan),
            Command::SetMasterWidth(self.master_width),
            Command::SetMasterMute(self.master_muted),
            Command::SetMetronome(self.metronome),
            self.loop_command(),
            Command::SetTracks(self.build_tracks()),
            Command::SetMasterInserts(self.master_chain()),
        ]);
        commands.extend(clear);
        (commands, warnings)
    }

    /// Makes an instrument or effect again. A plugin gets back the settings it had.
    fn make(
        &mut self,
        recipe: Recipe,
        key: u64,
        slot: usize,
        warnings: &mut Vec<String>,
    ) -> Result<Box<dyn Processor>, String> {
        match recipe {
            Recipe::Synth => Ok(Box::new(Synth::new(self.sample_rate))),
            Recipe::Utility(gain) => Ok(Box::new(Utility::new(gain))),
            Recipe::Plugin { path, id } => {
                let (mut handle, processor) =
                    foss_daw_plugin_host::load_plugin(&path, &id, self.sample_rate as f64)
                        .map_err(|e| format!("couldn't load {path} again: {e}"))?;
                if let Some(state) = self.stash.get(&key)
                    && let Err(e) = handle.load_state(state)
                {
                    warnings.push(format!("{path} came back with default settings: {e}"));
                }
                self.plugins.push((slot, handle));
                Ok(processor)
            }
        }
    }
}

/// Every slot a snapshot uses, with how to make what's in it.
fn recipes(snapshot: &Snapshot) -> Vec<(usize, Recipe)> {
    let mut found = Vec::new();
    let effect = |insert: &InsertSettings| match &insert.effect {
        EffectSettings::Utility { gain } => Recipe::Utility(*gain),
        EffectSettings::Plugin { path, id } => Recipe::Plugin {
            path: path.clone(),
            id: id.clone(),
        },
    };
    for track in &snapshot.tracks {
        match &track.source {
            SourceSettings::Synth { slot } => found.push((*slot, Recipe::Synth)),
            SourceSettings::Plugin { slot, path, id } => found.push((
                *slot,
                Recipe::Plugin {
                    path: path.clone(),
                    id: id.clone(),
                },
            )),
            SourceSettings::Sine { .. } | SourceSettings::Audio => {}
        }
        found.extend(track.inserts.iter().map(|i| (i.slot, effect(i))));
    }
    found.extend(snapshot.master_inserts.iter().map(|i| (i.slot, effect(i))));
    found
}

/// Points a snapshot's tracks and effects at the slots their processors are in today.
fn renumber(snapshot: &mut Snapshot, new_slots: &HashMap<usize, usize>) {
    let moved = |slot: &mut usize| {
        if let Some(&new) = new_slots.get(slot) {
            *slot = new;
        }
    };
    for track in &mut snapshot.tracks {
        if let SourceSettings::Synth { slot } | SourceSettings::Plugin { slot, .. } =
            &mut track.source
        {
            moved(slot);
        }
        track.inserts.iter_mut().for_each(|i| moved(&mut i.slot));
    }
    snapshot
        .master_inserts
        .iter_mut()
        .for_each(|i| moved(&mut i.slot));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Chain;

    fn gain(project: &Project) -> f32 {
        project.tracks()[0].gain
    }

    fn project() -> Project {
        let mut project = Project::new(48_000.0);
        project.add_sine(220.0);
        project.commit();
        project
    }

    #[test]
    fn a_change_can_be_undone_and_redone() {
        let mut project = project();
        project.set_gain(0, 0.5);
        project.commit();

        project.undo();
        assert_eq!(gain(&project), 0.2);
        project.redo();
        assert_eq!(gain(&project), 0.5);
    }

    #[test]
    fn many_changes_before_a_commit_are_one_step() {
        let mut project = project();
        for step in 1..=10 {
            project.set_gain(0, step as f32 / 10.0); // a fader being dragged
        }
        project.commit();

        project.undo();
        assert_eq!(gain(&project), 0.2, "back to before the whole drag");
    }

    #[test]
    fn an_edit_not_yet_committed_is_undone_too() {
        let mut project = project();
        project.set_gain(0, 0.5);
        project.undo();
        assert_eq!(gain(&project), 0.2);
    }

    #[test]
    fn a_new_edit_after_undo_clears_redo() {
        let mut project = project();
        project.set_gain(0, 0.5);
        project.commit();
        project.undo();

        project.set_pan(0, -1.0);
        project.commit();

        assert!(!project.can_redo());
    }

    #[test]
    fn a_commit_without_changes_adds_no_step() {
        let mut project = project();
        project.commit();
        project.commit();
        project.undo(); // undoes adding the track
        assert!(project.tracks().is_empty());
        assert!(!project.can_undo());
    }

    #[test]
    fn a_removed_instrument_comes_back_in_a_new_slot() {
        let mut project = Project::new(48_000.0);
        project.add_synth().unwrap();
        project.add_utility(Chain::Track(0)).unwrap();
        project.commit();
        project.remove_track(0);
        project.commit();

        let (commands, warnings) = project.undo();

        assert!(warnings.is_empty());
        assert_eq!(project.tracks().len(), 1);
        let filled = commands
            .iter()
            .filter(|c| matches!(c, Command::SetSlot { .. }))
            .count();
        assert_eq!(filled, 2, "the synth and its effect are made again");
        let SourceSettings::Synth { slot } = project.tracks()[0].source else {
            panic!("should be the synth again");
        };
        assert!(
            slot > 1,
            "the old slots aren't free until the engine hands them back"
        );

        let (commands, _) = project.redo();
        assert!(project.tracks().is_empty());
        let cleared = commands
            .iter()
            .filter(|c| matches!(c, Command::ClearSlot { .. }))
            .count();
        assert_eq!(cleared, 2);
    }

    #[test]
    fn processors_that_are_still_running_are_kept() {
        let mut project = Project::new(48_000.0);
        project.add_synth().unwrap();
        project.commit();
        project.set_gain(0, 0.9);
        project.commit();

        let (commands, _) = project.undo();

        assert!(
            !commands
                .iter()
                .any(|c| matches!(c, Command::SetSlot { .. } | Command::ClearSlot { .. })),
            "a gain change shouldn't touch the synth"
        );
    }

    #[test]
    fn undoing_an_added_effect_takes_it_out() {
        let mut project = project();
        project.add_utility(Chain::Master).unwrap();
        project.commit();

        let (commands, _) = project.undo();

        assert!(project.inserts(Chain::Master).is_empty());
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, Command::ClearSlot { .. }))
        );
    }

    #[test]
    fn only_the_last_200_steps_are_kept() {
        let mut project = project();
        for step in 0..250 {
            project.set_gain(0, step as f32);
            project.commit();
        }
        let mut undone = 0;
        while project.history.undo.pop().is_some() {
            undone += 1;
        }
        assert_eq!(undone, MAX_STEPS);
    }

    #[test]
    fn unsaved_changes_follow_the_history() {
        let mut project = project();
        project.mark_saved();
        assert!(!project.has_unsaved_changes());

        project.set_gain(0, 0.5);
        assert!(project.has_unsaved_changes(), "even before the commit");
        project.commit();
        project.undo();
        assert!(!project.has_unsaved_changes(), "back to what was saved");
        project.redo();
        assert!(project.has_unsaved_changes());
    }
}
