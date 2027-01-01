//! Commands and the keymap.
//!
//! Everything the keyboard can do is a named [`Action`]. The keymap says which keys run
//! which action, and where: some work anywhere, others only in the panel you last clicked
//! (Delete removes a note in the piano roll, a region in the arrange view). Buttons run the
//! same actions, so a shortcut can never do something different from its button.
//!
//! The default keys follow FL Studio. A file for your own keys, a shortcut editor, and
//! other DAWs' schemes can come later, on this same table.

use super::DawApp;
use super::confirm::After;
use super::files::Purpose;
use super::layout::PanelKind;
use eframe::egui::{self, Key, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    PlayStop,
    NewProject,
    Save,
    SaveAs,
    /// Asks for an audio file, and adds it like the browser's "Add audio".
    ImportAudio,
    Load,
    Undo,
    Redo,
    Metronome,
    /// Deletes what's selected in the panel you last clicked.
    Delete,
    /// Switches to a screen, counting from 0.
    Screen(usize),
    /// Turns the computer keyboard into a piano, or back.
    PianoKeys,
    AudioTrack,
    /// A track with the built-in synth.
    MidiTrack,
    /// Shows or hides the browser, switching to a screen that has one if need be.
    Browser,
    FullScreen,
    ResetLayout,
    Quit,
}

impl Action {
    /// The action's name, as a keymap file would spell it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn name(self) -> String {
        match self {
            Self::PlayStop => "transport.play_stop".into(),
            Self::NewProject => "file.new".into(),
            Self::Save => "file.save".into(),
            Self::SaveAs => "file.save_as".into(),
            Self::ImportAudio => "file.import_audio".into(),
            Self::Load => "file.load".into(),
            Self::Undo => "edit.undo".into(),
            Self::Redo => "edit.redo".into(),
            Self::Metronome => "transport.metronome".into(),
            Self::Delete => "edit.delete".into(),
            Self::Screen(index) => format!("view.screen_{}", index + 1),
            Self::PianoKeys => "keyboard.piano_keys".into(),
            Self::AudioTrack => "create.audio_track".into(),
            Self::MidiTrack => "create.midi_track".into(),
            Self::Browser => "view.browser".into(),
            Self::FullScreen => "view.full_screen".into(),
            Self::ResetLayout => "view.reset_layout".into(),
            Self::Quit => "file.quit".into(),
        }
    }
}

/// Where a key works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Context {
    Anywhere,
    /// Only when this is the panel last clicked.
    In(PanelKind),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Binding {
    pub(super) modifiers: Modifiers,
    pub(super) key: Key,
    pub(super) action: Action,
    pub(super) context: Context,
}

impl Binding {
    fn new(modifiers: Modifiers, key: Key, action: Action) -> Self {
        Self {
            modifiers,
            key,
            action,
            context: Context::Anywhere,
        }
    }

    fn only_in(self, panel: PanelKind) -> Self {
        Self {
            context: Context::In(panel),
            ..self
        }
    }

    /// With Ctrl (Cmd on a Mac) or Alt. Those still work while typing or playing the piano.
    fn has_command_key(&self) -> bool {
        self.modifiers.command || self.modifiers.ctrl || self.modifiers.alt
    }

    /// How many modifiers it needs. Keys needing more are checked first, so Ctrl+Shift+Z
    /// isn't taken for Ctrl+Z.
    fn modifier_count(&self) -> usize {
        let m = self.modifiers;
        [m.command || m.ctrl, m.alt, m.shift]
            .iter()
            .filter(|&&on| on)
            .count()
    }
}

/// The keys that play notes while the computer keyboard is a piano.
fn is_letter(key: Key) -> bool {
    key.name().len() == 1 && key.name().chars().all(|c| c.is_ascii_alphabetic())
}

pub(super) struct Keymap {
    bindings: Vec<Binding>,
}

impl Keymap {
    /// FL Studio's keys for what the app can do so far. Undo is the usual kind (Ctrl+Z back,
    /// Ctrl+Shift+Z or Ctrl+Y forward), with FL's Ctrl+Alt+Z as a second key for it.
    pub(super) fn fl_style() -> Self {
        let ctrl = Modifiers::COMMAND;
        let none = Modifiers::NONE;
        let mut bindings = vec![
            Binding::new(none, Key::Space, Action::PlayStop),
            Binding::new(ctrl, Key::N, Action::NewProject),
            Binding::new(ctrl, Key::S, Action::Save),
            Binding::new(ctrl | Modifiers::SHIFT, Key::S, Action::SaveAs),
            Binding::new(ctrl, Key::I, Action::ImportAudio),
            Binding::new(ctrl, Key::O, Action::Load),
            Binding::new(ctrl, Key::Z, Action::Undo),
            Binding::new(ctrl | Modifiers::ALT, Key::Z, Action::Undo),
            Binding::new(ctrl | Modifiers::SHIFT, Key::Z, Action::Redo),
            Binding::new(ctrl, Key::Y, Action::Redo),
            Binding::new(ctrl, Key::M, Action::Metronome),
            Binding::new(ctrl, Key::T, Action::PianoKeys),
            Binding::new(ctrl, Key::B, Action::Browser),
            Binding::new(none, Key::F11, Action::FullScreen),
            Binding::new(none, Key::Delete, Action::Delete).only_in(PanelKind::Arrange),
            Binding::new(none, Key::Backspace, Action::Delete).only_in(PanelKind::Arrange),
            Binding::new(none, Key::Delete, Action::Delete).only_in(PanelKind::PianoRoll),
            Binding::new(none, Key::Backspace, Action::Delete).only_in(PanelKind::PianoRoll),
        ];
        let numbers = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5];
        for (index, key) in numbers.into_iter().enumerate() {
            bindings.push(Binding::new(Modifiers::ALT, key, Action::Screen(index)));
        }
        bindings.sort_by_key(|b| std::cmp::Reverse(b.modifier_count()));
        Self { bindings }
    }

    /// The keys that can run now. `typing`: a text field has the keyboard, so plain keys
    /// are text, and undo is the field's own. `piano`: plain letters play notes.
    fn active(
        &self,
        focus: PanelKind,
        typing: bool,
        piano: bool,
    ) -> impl Iterator<Item = &Binding> {
        self.bindings.iter().filter(move |b| {
            let here = match b.context {
                Context::Anywhere => true,
                Context::In(panel) => panel == focus,
            };
            let typed_over =
                typing && (!b.has_command_key() || matches!(b.action, Action::Undo | Action::Redo));
            let played_over = piano && !b.has_command_key() && is_letter(b.key);
            here && !typed_over && !played_over
        })
    }

    /// The keys for an action, as shown in hints, like "Ctrl+Z".
    pub(super) fn keys_for(&self, action: Action, ctx: &egui::Context) -> Option<String> {
        self.bindings
            .iter()
            .find(|b| b.action == action)
            .map(|b| ctx.format_shortcut(&egui::KeyboardShortcut::new(b.modifiers, b.key)))
    }
}

impl DawApp {
    /// Runs the actions whose keys were pressed this frame. Called before any panel is
    /// drawn, so a focused button or field can't take the key as well.
    pub(super) fn run_keys(&mut self, ui: &egui::Ui) {
        let typing = ui.ctx().egui_wants_keyboard_input();
        let pressed: Vec<Action> = ui.input_mut(|input| {
            self.keymap
                .active(self.focus, typing, self.piano_keys)
                .filter(|b| input.consume_key(b.modifiers, b.key))
                .map(|b| b.action)
                .collect()
        });
        for action in pressed {
            self.run(action, ui.ctx());
        }
    }

    pub(super) fn run(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::PlayStop => self.toggle_play(),
            Action::Save => self.save_project(),
            Action::NewProject => self.guard(After::New),
            Action::SaveAs => self.files.ask(Purpose::SaveAs),
            Action::Load => self.guard(After::Open),
            Action::ImportAudio => self.files.ask(Purpose::ImportAudio),
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::Metronome => {
                let on = !self.project.metronome();
                let command = self.project.set_metronome(on);
                self.send(command);
            }
            Action::Delete => self.delete_selected(),
            Action::Screen(index) => {
                if index < self.layout.screens.len() {
                    self.layout.current = index;
                }
            }
            Action::PianoKeys => self.set_piano_keys(!self.piano_keys),
            Action::AudioTrack => {
                let command = self.project.add_audio_track();
                self.send(command);
            }
            Action::MidiTrack => {
                let result = self.project.add_synth();
                self.apply(result);
            }
            Action::Browser => {
                if self.layout.shows(PanelKind::Browser) {
                    self.layout.set_hidden(PanelKind::Browser, true);
                } else {
                    self.layout.reveal(PanelKind::Browser);
                }
            }
            Action::FullScreen => {
                let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
            }
            Action::ResetLayout => self.reset_layout(),
            Action::Quit => self.guard(After::Quit),
        }
    }

    /// Deletes the selected note in the piano roll, or the selected region in the arrange
    /// view: whichever was clicked last.
    fn delete_selected(&mut self) {
        match self.focus {
            PanelKind::PianoRoll => {
                if let Some(roll) = &mut self.piano_roll
                    && let Some(note) = roll.selected.take()
                {
                    self.project.delete_note(roll.region, note);
                }
            }
            PanelKind::Arrange => {
                if let Some(id) = self.selected.take() {
                    self.project.delete_region(id);
                }
            }
            PanelKind::Browser | PanelKind::Mixer => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(keymap: &Keymap, focus: PanelKind, typing: bool, piano: bool) -> Vec<Action> {
        keymap
            .active(focus, typing, piano)
            .map(|b| b.action)
            .collect()
    }

    #[test]
    fn delete_works_only_where_it_means_something() {
        let keymap = Keymap::fl_style();
        assert!(actions(&keymap, PanelKind::Arrange, false, false).contains(&Action::Delete));
        assert!(!actions(&keymap, PanelKind::Mixer, false, false).contains(&Action::Delete));
    }

    #[test]
    fn ctrl_shift_z_is_checked_before_ctrl_z() {
        let keymap = Keymap::fl_style();
        let redo = keymap
            .bindings
            .iter()
            .position(|b| b.action == Action::Redo && b.key == Key::Z)
            .unwrap();
        let undo = keymap
            .bindings
            .iter()
            .position(|b| b.action == Action::Undo && b.modifiers == Modifiers::COMMAND)
            .unwrap();
        assert!(redo < undo);
    }

    #[test]
    fn typing_leaves_plain_keys_and_undo_to_the_text_field() {
        let keymap = Keymap::fl_style();
        let left = actions(&keymap, PanelKind::Arrange, true, false);
        assert!(!left.contains(&Action::PlayStop), "Space is a space");
        assert!(
            !left.contains(&Action::Undo),
            "the field undoes its own typing"
        );
        assert!(left.contains(&Action::Save), "Ctrl+S still saves");
    }

    #[test]
    fn piano_mode_keeps_space_and_ctrl_keys() {
        let keymap = Keymap::fl_style();
        let left = actions(&keymap, PanelKind::Arrange, false, true);
        assert!(left.contains(&Action::PlayStop));
        assert!(
            left.contains(&Action::PianoKeys),
            "Ctrl+T turns it off again"
        );
    }

    #[test]
    fn every_action_has_a_name() {
        let keymap = Keymap::fl_style();
        for binding in &keymap.bindings {
            assert!(binding.action.name().contains('.'));
        }
    }
}
