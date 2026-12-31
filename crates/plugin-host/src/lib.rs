//! Plugin hosting. CLAP and VST3 behind one interface: the rest of the app never needs
//! to know which format a plugin is.
//!
//! A loaded plugin comes in two halves, in every format:
//! - a [`PluginHandle`], which stays on the main thread (editor, settings, housekeeping);
//! - a [`Processor`], which the engine runs on the audio thread.
//!
//! Drop the processor first, then the handle.

mod clap;
mod vst3;
mod window;

use foss_daw_engine::Processor;
use std::error::Error;
use std::path::Path;

/// Basic information about one plugin inside a plugin file.
pub struct PluginInfo {
    /// Identifies the plugin inside its file. Pass it to [`load_plugin`].
    pub id: String,
    pub name: String,
    pub kind: PluginKind,
}

/// What a plugin is for, as it says itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginKind {
    /// Makes sound from notes: goes on an instrument track.
    Instrument,
    /// Changes sound: goes in an insert.
    Effect,
    /// It doesn't say, or it's something else (a MIDI effect, say). Allowed anywhere.
    Unknown,
}

impl PluginKind {
    /// Reads a plugin's tags: CLAP's features (`"instrument"`, `"audio-effect"`) or the
    /// parts of VST3's sub-categories (`"Instrument"`, `"Fx"`). Instrument wins, since some
    /// instruments also tag themselves as effects.
    fn from_tags<'a>(tags: impl IntoIterator<Item = &'a str>) -> Self {
        let mut kind = Self::Unknown;
        for tag in tags {
            match tag.trim().to_ascii_lowercase().as_str() {
                "instrument" => return Self::Instrument,
                "audio-effect" | "analyzer" | "fx" => kind = Self::Effect,
                _ => {}
            }
        }
        kind
    }
}

/// The plugin formats we can host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Clap,
    Vst3,
}

impl Format {
    /// The format of a plugin file, from its extension.
    pub fn of(path: &str) -> Option<Format> {
        let extension = Path::new(path).extension()?.to_str()?;
        match extension.to_ascii_lowercase().as_str() {
            "clap" => Some(Format::Clap),
            "vst3" => Some(Format::Vst3),
            _ => None,
        }
    }
}

fn format_of(path: &str) -> Result<Format, Box<dyn Error>> {
    Format::of(path).ok_or_else(|| format!("{path}: not a .clap or .vst3 plugin").into())
}

/// Lists the plugins inside a `.clap` or `.vst3` file.
pub fn list_plugins(path: &str) -> Result<Vec<PluginInfo>, Box<dyn Error>> {
    match format_of(path)? {
        Format::Clap => clap::list(path),
        Format::Vst3 => vst3::list(path),
    }
}

/// Loads a plugin and prepares it to run.
///
/// Runs on the main thread: loading, creating and activating a plugin all allocate.
pub fn load_plugin(
    path: &str,
    plugin_id: &str,
    sample_rate: f64,
) -> Result<(PluginHandle, Box<dyn Processor>), Box<dyn Error>> {
    match format_of(path)? {
        Format::Clap => {
            let (handle, plugin) = clap::load(path, plugin_id, sample_rate)?;
            Ok((
                PluginHandle(Inner::Clap(Box::new(handle))),
                Box::new(plugin),
            ))
        }
        Format::Vst3 => {
            let (handle, plugin) = vst3::load(path, plugin_id, sample_rate)?;
            Ok((
                PluginHandle(Inner::Vst3(Box::new(handle))),
                Box::new(plugin),
            ))
        }
    }
}

/// The main-thread half of a loaded plugin, whatever its format.
///
/// Keep it alive as long as its processor is in use, and drop it after the processor.
pub struct PluginHandle(Inner);

enum Inner {
    Clap(Box<clap::ClapHandle>),
    Vst3(Box<vst3::Vst3Handle>),
}

/// Calls the same method on whichever format the handle holds.
macro_rules! dispatch {
    ($self:ident, $handle:ident => $call:expr) => {
        match &mut $self.0 {
            Inner::Clap($handle) => $call,
            Inner::Vst3($handle) => $call,
        }
    };
    (ref $self:ident, $handle:ident => $call:expr) => {
        match &$self.0 {
            Inner::Clap($handle) => $call,
            Inner::Vst3($handle) => $call,
        }
    };
}

impl PluginHandle {
    pub fn format(&self) -> Format {
        match self.0 {
            Inner::Clap(_) => Format::Clap,
            Inner::Vst3(_) => Format::Vst3,
        }
    }

    /// The plugin's current settings (its "state"), as bytes only the plugin understands.
    /// `None` if the plugin has nothing to save.
    pub fn save_state(&mut self) -> Result<Option<Vec<u8>>, String> {
        dispatch!(self, h => h.save_state())
    }

    /// Restores settings that [`PluginHandle::save_state`] returned earlier.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        dispatch!(self, h => h.load_state(bytes))
    }

    /// Whether the plugin's settings changed since they were last saved or loaded.
    pub fn state_changed(&self) -> bool {
        dispatch!(ref self, h => h.state_changed())
    }

    /// Whether the plugin has an editor at all.
    pub fn has_editor(&self) -> bool {
        dispatch!(ref self, h => h.has_editor())
    }

    pub fn is_editor_open(&self) -> bool {
        dispatch!(ref self, h => h.is_editor_open())
    }

    /// Opens the plugin's editor in a window titled `title`. Does nothing if it's already open.
    pub fn open_editor(&mut self, title: &str) -> Result<(), String> {
        dispatch!(self, h => h.open_editor(title))
    }

    pub fn close_editor(&mut self) {
        dispatch!(self, h => h.close_editor())
    }

    /// Answers the plugin's requests, and keeps its editor running.
    /// Call it regularly on the main thread: every UI frame, and often while an editor is open.
    pub fn poll(&mut self) {
        dispatch!(self, h => h.poll())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_comes_from_the_extension() {
        assert_eq!(Format::of("/a/Surge XT.clap"), Some(Format::Clap));
        assert_eq!(Format::of("/a/Surge XT.vst3"), Some(Format::Vst3));
        assert_eq!(Format::of("/a/Thing.VST3"), Some(Format::Vst3));
        assert_eq!(Format::of("/a/song.wav"), None);
    }

    #[test]
    fn plugin_kinds_come_from_their_tags() {
        let kind = |tags: &[&str]| PluginKind::from_tags(tags.iter().copied());
        assert_eq!(kind(&["instrument", "synthesizer"]), PluginKind::Instrument);
        assert_eq!(kind(&["audio-effect", "reverb"]), PluginKind::Effect);
        assert_eq!(kind(&["Fx", "Delay"]), PluginKind::Effect);
        assert_eq!(kind(&["Instrument", "Synth"]), PluginKind::Instrument);
        assert_eq!(kind(&["Fx", "Instrument"]), PluginKind::Instrument);
        assert_eq!(kind(&["note-effect"]), PluginKind::Unknown);
        assert_eq!(kind(&[]), PluginKind::Unknown);
    }
}
