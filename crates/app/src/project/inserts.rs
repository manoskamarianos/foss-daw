//! Inserts: the effects on a track or on the master, run in order before the fader.
//!
//! Each effect lives in its own engine slot, like an instrument does. The track (or the
//! master) only holds the list of slots, which is sent to the engine whenever it changes.

use super::Project;
use foss_daw_engine::{Command, Insert, Processor, Utility};
use foss_daw_plugin_host::{PluginHandle, PluginKind};

/// Where a chain of inserts is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chain {
    Track(usize),
    Master,
}

/// One effect, as the app remembers it.
#[derive(Clone, PartialEq)]
pub struct InsertSettings {
    pub name: String,
    /// The engine slot its processor lives in.
    pub slot: usize,
    pub bypassed: bool,
    pub effect: EffectSettings,
}

#[derive(Clone, PartialEq)]
pub enum EffectSettings {
    /// The built-in volume effect.
    Utility { gain: f32 },
    /// A plugin: the `.clap` or `.vst3` file, and which plugin inside it.
    Plugin { path: String, id: String },
}

impl InsertSettings {
    /// What the engine needs to know: which slot to run, and whether to skip it.
    pub(super) fn engine(&self) -> Insert {
        Insert {
            slot: self.slot,
            bypassed: self.bypassed,
        }
    }
}

/// The gain new Utility effects start with: 0 dB, so adding one changes nothing.
const UTILITY_GAIN: f32 = 1.0;

impl Project {
    /// A chain's inserts, in order.
    pub fn inserts(&self, chain: Chain) -> &[InsertSettings] {
        match chain {
            Chain::Track(track) => self.tracks.get(track).map_or(&[], |t| &t.inserts),
            Chain::Master => &self.master_inserts,
        }
    }

    /// Adds the built-in Utility effect at the end of a chain.
    pub fn add_utility(&mut self, chain: Chain) -> Result<Vec<Command>, String> {
        let effect = EffectSettings::Utility { gain: UTILITY_GAIN };
        let processor = Box::new(Utility::new(UTILITY_GAIN));
        self.add_insert(chain, "Utility".to_string(), effect, processor)
    }

    /// Loads the first plugin in a `.clap` or `.vst3` file and adds it at the end of a
    /// chain. Instruments are refused: they belong on a track of their own.
    pub fn add_effect(&mut self, chain: Chain, path: &str) -> Result<Vec<Command>, String> {
        let plugins = foss_daw_plugin_host::list_plugins(path).map_err(|e| e.to_string())?;
        let info = plugins.first().ok_or("no plugins in this file")?;
        if info.kind == PluginKind::Instrument {
            return Err(format!(
                "{} is an instrument: add it as a plugin track instead",
                info.name
            ));
        }
        let (handle, processor) =
            foss_daw_plugin_host::load_plugin(path, &info.id, self.sample_rate as f64)
                .map_err(|e| e.to_string())?;
        let effect = EffectSettings::Plugin {
            path: path.to_string(),
            id: info.id.clone(),
        };
        let name = info.name.clone();
        self.add_plugin_insert(chain, name, effect, handle, processor)
    }

    /// Adds a plugin effect that's already loaded.
    fn add_plugin_insert(
        &mut self,
        chain: Chain,
        name: String,
        effect: EffectSettings,
        handle: PluginHandle,
        processor: Box<dyn Processor>,
    ) -> Result<Vec<Command>, String> {
        let commands = self.add_insert(chain, name, effect, processor)?;
        let slot = self.inserts(chain).last().expect("just added").slot;
        self.plugins.push((slot, handle));
        Ok(commands)
    }

    /// Puts a processor into a free slot and adds it at the end of a chain. Returns the
    /// commands that make it so: fill the slot first, then send the new chain.
    fn add_insert(
        &mut self,
        chain: Chain,
        name: String,
        effect: EffectSettings,
        processor: Box<dyn Processor>,
    ) -> Result<Vec<Command>, String> {
        if let Chain::Track(track) = chain
            && track >= self.tracks.len()
        {
            return Err("no such track".to_string());
        }
        let slot = self.take_slot()?;
        let insert = InsertSettings {
            name,
            slot,
            bypassed: false,
            effect,
        };
        self.chain_mut(chain).push(insert);
        Ok(vec![
            Command::SetSlot { slot, processor },
            self.chain_command(chain),
        ])
    }

    /// Removes an insert. Its slot is emptied after the chain stops using it; a plugin is
    /// finished off in [`Project::slot_freed`], like a removed track's.
    pub fn remove_insert(&mut self, chain: Chain, index: usize) -> Vec<Command> {
        let Some(slot) = self.inserts(chain).get(index).map(|i| i.slot) else {
            return Vec::new();
        };
        if let Some(plugin) = self.plugin_in_slot(slot) {
            plugin.close_editor();
        }
        self.chain_mut(chain).remove(index);
        let clear = self.retire_slot(slot);
        vec![self.chain_command(chain), clear]
    }

    pub fn set_insert_bypass(&mut self, chain: Chain, index: usize, bypassed: bool) -> Command {
        if let Some(insert) = self.chain_mut(chain).get_mut(index) {
            insert.bypassed = bypassed;
        }
        self.chain_command(chain)
    }

    /// Whether an insert is a plugin with an editor.
    pub fn insert_has_editor(&self, chain: Chain, index: usize) -> bool {
        self.insert_plugin(chain, index)
            .is_some_and(PluginHandle::has_editor)
    }

    pub fn is_insert_editor_open(&self, chain: Chain, index: usize) -> bool {
        self.insert_plugin(chain, index)
            .is_some_and(PluginHandle::is_editor_open)
    }

    /// Opens an insert's plugin editor, or closes it if it's open.
    pub fn toggle_insert_editor(&mut self, chain: Chain, index: usize) -> Result<(), String> {
        let insert = self.inserts(chain).get(index).ok_or("no such insert")?;
        let place = match chain {
            Chain::Track(track) => self.tracks[track].name.clone(),
            Chain::Master => "Master".to_string(),
        };
        let title = format!("{} on {place} — foss-daw", insert.name);
        let slot = insert.slot;
        let plugin = self
            .plugin_in_slot(slot)
            .ok_or("this effect has no editor")?;
        if plugin.is_editor_open() {
            plugin.close_editor();
            Ok(())
        } else {
            plugin.open_editor(&title)
        }
    }

    /// Takes every insert out of a chain that's going away, and returns the commands that
    /// empty their slots. The caller sends the chain itself.
    pub(super) fn take_out_inserts(&mut self, chain: Chain) -> Vec<Command> {
        let slots: Vec<usize> = self.inserts(chain).iter().map(|i| i.slot).collect();
        for &slot in &slots {
            if let Some(plugin) = self.plugin_in_slot(slot) {
                plugin.close_editor();
            }
        }
        self.chain_mut(chain).clear();
        slots
            .into_iter()
            .map(|slot| self.retire_slot(slot))
            .collect()
    }

    /// The master's inserts, as the engine runs them.
    pub(super) fn master_chain(&self) -> Vec<Insert> {
        self.master_inserts
            .iter()
            .map(InsertSettings::engine)
            .collect()
    }

    /// The command that sends a changed chain to the engine. A track's chain is part of the
    /// track list, so that's sent again; the master's has its own command.
    fn chain_command(&self, chain: Chain) -> Command {
        match chain {
            Chain::Track(_) => Command::SetTracks(self.build_tracks()),
            Chain::Master => Command::SetMasterInserts(self.master_chain()),
        }
    }

    pub(super) fn chain_mut(&mut self, chain: Chain) -> &mut Vec<InsertSettings> {
        match chain {
            Chain::Track(track) => &mut self.tracks[track].inserts,
            Chain::Master => &mut self.master_inserts,
        }
    }

    fn insert_plugin(&self, chain: Chain, index: usize) -> Option<&PluginHandle> {
        let slot = self.inserts(chain).get(index)?.slot;
        self.plugins
            .iter()
            .find(|(s, _)| *s == slot)
            .map(|(_, p)| p)
    }

    pub(super) fn plugin_in_slot(&mut self, slot: usize) -> Option<&mut PluginHandle> {
        self.plugins
            .iter_mut()
            .find(|(s, _)| *s == slot)
            .map(|(_, p)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project with a sine track, holding two Utility inserts.
    fn project() -> Project {
        let mut project = Project::new(48_000.0);
        project.add_sine(220.0);
        project.add_utility(Chain::Track(0)).unwrap();
        project.add_utility(Chain::Track(0)).unwrap();
        project
    }

    #[test]
    fn inserts_get_their_own_slots_and_fill_them_first() {
        let mut project = project();
        let slots: Vec<usize> = project
            .inserts(Chain::Track(0))
            .iter()
            .map(|i| i.slot)
            .collect();
        assert_eq!(slots.len(), 2);
        assert_ne!(slots[0], slots[1]);

        let commands = project.add_utility(Chain::Master).unwrap();
        assert!(matches!(commands[0], Command::SetSlot { .. }), "slot first");
        assert!(matches!(commands[1], Command::SetMasterInserts(ref i) if i.len() == 1));
    }

    #[test]
    fn removing_an_insert_stops_using_it_then_empties_its_slot() {
        let mut project = project();
        let slot = project.inserts(Chain::Track(0))[0].slot;

        let commands = project.remove_insert(Chain::Track(0), 0);

        assert_eq!(project.inserts(Chain::Track(0)).len(), 1);
        assert!(matches!(commands[0], Command::SetTracks(_)));
        assert!(matches!(commands[1], Command::ClearSlot { slot: s } if s == slot));
    }

    #[test]
    fn bypass_is_remembered_and_sent() {
        let mut project = project();
        project.set_insert_bypass(Chain::Track(0), 1, true);
        assert!(project.inserts(Chain::Track(0))[1].bypassed);

        let command = project.set_insert_bypass(Chain::Master, 0, true);
        assert!(
            matches!(command, Command::SetMasterInserts(_)),
            "no such insert: no change"
        );
    }

    #[test]
    fn removing_a_track_empties_its_inserts_slots_too() {
        let mut project = project();
        let commands = project.remove_track(0);
        let cleared = commands
            .iter()
            .filter(|c| matches!(c, Command::ClearSlot { .. }))
            .count();
        assert_eq!(cleared, 2);
    }

    #[test]
    fn inserts_on_a_missing_track_are_refused() {
        let mut project = project();
        assert!(project.add_utility(Chain::Track(9)).is_err());
    }
}
