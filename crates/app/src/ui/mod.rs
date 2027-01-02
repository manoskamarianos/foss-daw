//! The window. Only drawing and input: all project logic lives in `project`.
//!
//! Everything is drawn with our own components (`ui-kit`), never egui's defaults, so the
//! look can change without touching these files.
//!
//! The layout: the transport bar on top, then the current screen (see `layout.rs`), and a
//! status bar at the bottom when there's an error or warning to show.

mod arrange;
mod browser;
mod commands;
mod confirm;
mod files;
mod layout;
mod menu;
mod mixer;
mod piano_roll;
mod regions;
mod transport;

use crate::project::Project;
use eframe::egui;
use foss_daw_engine::{Command, EngineHandle, NoteEvent};
use foss_daw_ui_kit::widgets::{self as w, MeterState};
use foss_daw_ui_kit::{Theme, TimelineView};

/// Computer keys laid out like a piano, starting at middle C (note 60).
const PIANO_KEYS: [(egui::Key, u8); 13] = [
    (egui::Key::A, 60),
    (egui::Key::W, 61),
    (egui::Key::S, 62),
    (egui::Key::E, 63),
    (egui::Key::D, 64),
    (egui::Key::F, 65),
    (egui::Key::T, 66),
    (egui::Key::G, 67),
    (egui::Key::Y, 68),
    (egui::Key::H, 69),
    (egui::Key::U, 70),
    (egui::Key::J, 71),
    (egui::Key::K, 72),
];

/// Beats in a bar. Fixed at 4/4 until the project has a time signature.
const BEATS_PER_BAR: f64 = 4.0;
/// How long the mouse wheel must rest before its changes become an undo step, in seconds.
const WHEEL_PAUSE: f64 = 0.4;

struct DawApp {
    project: Project,
    handle: EngineHandle,
    playing: bool,
    /// Which stretch of time the arrange view shows.
    timeline: TimelineView,
    /// Keep the playhead in view while playing, turning the page when it runs off.
    follow: bool,
    /// The tempo being typed into the top bar, if it is.
    tempo_edit: Option<String>,
    /// The selected region, if any.
    selected: Option<crate::project::RegionId>,
    /// The track last clicked, where "Add audio" puts its clip if it's an audio track.
    selected_track: Option<usize>,
    /// Whether the master strip is selected in the mixer. Only while no track is.
    master_selected: bool,
    /// When the mouse wheel last turned, in seconds, so a burst of it is one undo step.
    last_wheel: f64,
    /// The region being dragged with the mouse, if any.
    drag: Option<regions::RegionDrag>,
    /// Where "Split here" cuts: the spot that was right-clicked.
    split_at: crate::project::Ticks,
    /// Where Play starts, and where Stop goes back to.
    play_start: crate::project::Ticks,
    /// Where a Shift+drag on the ruler began, while it sets the loop.
    loop_drag: Option<crate::project::Ticks>,
    /// Alt is held: regions go exactly where the mouse is, not onto the grid.
    free_placement: bool,
    /// The region open in the piano roll, if any.
    piano_roll: Option<piano_roll::PianoRoll>,
    /// The screens, and which panels are where on them.
    layout: layout::Layout,
    /// The layout as last saved, to tell when it needs saving again.
    saved_layout: layout::Layout,
    /// What each track's meter shows, by track, and the master's.
    meters: Vec<MeterState>,
    master_meter: MeterState,
    /// The notes the engine was last sent, to tell when they need sending again.
    sequence: Vec<NoteEvent>,
    /// The audio clips the engine was last sent, to tell when the tracks need sending again.
    audio_layout: Vec<Vec<foss_daw_engine::AudioClip>>,
    /// The `.clap` or `.vst3` file the "Add plugin track" button loads.
    plugin_path: String,
    /// The audio file the "Add audio" button loads.
    audio_path: String,
    /// The project file Save and Load use.
    /// Where the project is saved. `None` until it first is.
    project_path: Option<std::path::PathBuf>,
    /// The file dialog, while one is open.
    files: files::FilePicker,
    /// The "save changes?" question, while it's asked, and what waits on it.
    confirm: Option<confirm::After>,
    /// What to do once a "Save as" from that question has saved.
    after_save: Option<confirm::After>,
    /// Set once quitting is settled: the window closes.
    quitting: bool,
    /// The last error to show the user, if any.
    error: Option<String>,
    /// Warnings from the last save or load, e.g. a plugin that lost its settings.
    warnings: Vec<String>,
    /// Whether the window title shows unsaved changes, so it's only changed when needed.
    title_unsaved: bool,
    /// Which key runs which action.
    keymap: commands::Keymap,
    /// The panel last clicked in: it gets the keys that depend on where you are.
    focus: layout::PanelKind,
    /// Whether the computer keyboard plays notes (Ctrl+T). Off: letters are shortcuts.
    piano_keys: bool,
    /// The main menu: whether it's open, and where.
    menu: menu::MainMenu,
}

impl DawApp {
    fn send(&mut self, command: Command) {
        if let Err(err) = self.handle.send(command) {
            eprintln!("{err}");
        }
    }

    /// Sends a project change's commands, or shows its error.
    fn apply(&mut self, result: Result<Vec<Command>, String>) {
        match result {
            Ok(commands) => {
                self.error = None;
                for command in commands {
                    self.send(command);
                }
            }
            Err(err) => self.error = Some(err),
        }
    }

    /// Sends the engine the notes to play, if they changed this frame. Rebuilding them every
    /// frame is simpler than tracking every edit, and cheap at this size.
    fn send_sequence(&mut self) {
        let sequence = self.project.sequence();
        if sequence == self.sequence {
            return;
        }
        // Only remembered once sent, so a full queue is retried next frame.
        match self.handle.send(Command::SetSequence(sequence.clone())) {
            Ok(()) => self.sequence = sequence,
            Err(err) => eprintln!("{err}"),
        }
    }

    /// Sends the tracks again when the audio clips changed: an audio region was moved,
    /// trimmed, split or deleted, or the tempo moved where they're cut.
    fn send_audio(&mut self) {
        let layout = self.project.audio_layout();
        if layout == self.audio_layout {
            return;
        }
        match self.handle.send(self.project.tracks_command()) {
            Ok(()) => self.audio_layout = layout,
            Err(err) => eprintln!("{err}"),
        }
    }

    /// Saves the layout when it changed, once the mouse is let go (not on every frame of
    /// dragging a divider).
    fn save_layout(&mut self, ui: &egui::Ui) {
        if self.layout == self.saved_layout || ui.input(|i| i.pointer.any_down()) {
            return;
        }
        if let Err(e) = self.layout.save() {
            self.warnings = vec![e];
        }
        self.saved_layout = self.layout.clone();
    }

    /// Puts the starting layout back.
    pub(super) fn reset_layout(&mut self) {
        self.layout = layout::Layout::preset();
    }

    /// Ends an edit once it's really finished: the mouse is let go and nothing is being
    /// typed, and the mouse wheel has rested. So a whole drag, a whole typed value or a
    /// burst of wheel steps is one undo step.
    fn finish_edit(&mut self, ui: &egui::Ui) {
        // A burst of mouse-wheel steps (on a fader, say) is one undo step, like a drag.
        let (now, wheeled) = ui.input(|i| {
            let wheel = |e: &egui::Event| matches!(e, egui::Event::MouseWheel { .. });
            (i.time, i.raw.events.iter().any(wheel))
        });
        if wheeled {
            self.last_wheel = now;
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(WHEEL_PAUSE));
        }
        let wheeling = now - self.last_wheel < WHEEL_PAUSE;
        let busy =
            ui.input(|i| i.pointer.any_down()) || ui.ctx().egui_wants_keyboard_input() || wheeling;
        if !busy {
            self.project.commit();
        }
        let unsaved = self.project.has_unsaved_changes();
        if unsaved != self.title_unsaved {
            self.title_unsaved = unsaved;
            let title = if unsaved { "foss-daw •" } else { "foss-daw" };
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Title(title.to_string()));
        }
    }

    pub(super) fn undo(&mut self) {
        let (commands, warnings) = self.project.undo();
        self.after_history(commands, warnings);
    }

    pub(super) fn redo(&mut self) {
        let (commands, warnings) = self.project.redo();
        self.after_history(commands, warnings);
    }

    /// Sends an undo's or redo's commands. A region drag in progress is dropped: what it
    /// was dragging may be gone.
    fn after_history(&mut self, commands: Vec<Command>, warnings: Vec<String>) {
        self.drag = None;
        self.warnings = warnings;
        self.apply(Ok(commands));
    }

    /// Where playback is, in beats from the start.
    fn position_beats(&self) -> f64 {
        let seconds = self.handle.position() as f64 / self.project.sample_rate() as f64;
        seconds * self.project.tempo() / 60.0
    }

    /// The last error and any warnings, with a button to dismiss them.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                if let Some(error) = &self.error {
                    w::error_text(ui, error);
                }
                for warning in &self.warnings {
                    w::warning_text(ui, warning);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if w::button(ui, "Dismiss").clicked() {
                    self.error = None;
                    self.warnings.clear();
                }
            });
        });
    }

    /// The track the computer keyboard plays: the one whose region is open in the piano
    /// roll, or else the first instrument track.
    fn piano_track(&self) -> Option<usize> {
        let open = self.piano_roll.as_ref();
        let open_track = open.and_then(|roll| self.project.region_track(roll.region));
        open_track.or(self.project.instrument_track())
    }

    /// Turns the computer-keyboard piano on or off. Turning it off lets go of any held note.
    pub(super) fn set_piano_keys(&mut self, on: bool) {
        if self.piano_keys
            && !on
            && let Some(track) = self.piano_track()
        {
            for (_, note) in PIANO_KEYS {
                self.send(Command::NoteOff { track, note });
            }
        }
        self.piano_keys = on;
    }

    fn keyboard(&mut self, ui: &mut egui::Ui) {
        // Off, letters are shortcuts; and letters typed into a text field are text.
        if !self.piano_keys || ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let Some(track) = self.piano_track() else {
            return; // no instrument track yet
        };

        let commands: Vec<Command> = ui.ctx().input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        modifiers,
                        ..
                    } if !(modifiers.command || modifiers.ctrl || modifiers.alt) => {
                        let (_, note) = PIANO_KEYS.iter().find(|(k, _)| k == key)?;
                        Some(if *pressed {
                            Command::NoteOn {
                                track,
                                note: *note,
                                velocity: 0.8,
                            }
                        } else {
                            Command::NoteOff { track, note: *note }
                        })
                    }
                    _ => None,
                })
                .collect()
        });

        for command in commands {
            self.send(command);
        }
    }
}

impl eframe::App for DawApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let theme = Theme::get(ui.ctx());
        let now = ui.input(|i| i.time);
        self.update_meters(now);

        // Not while a dialog asks something: it has the keyboard.
        if self.confirm.is_none() {
            self.run_keys(ui);
        }

        // Panels go outside-in: first the edges, then the middle takes what's left.
        egui::Panel::top("transport")
            .frame(
                egui::Frame::new()
                    .fill(theme.colors.panel)
                    .inner_margin(egui::Margin::symmetric(transport::BAR_MARGIN as i8, 0)),
            )
            .exact_size(transport::BAR_HEIGHT)
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| self.transport_bar(ui));
        if self.error.is_some() || !self.warnings.is_empty() {
            egui::Panel::bottom("status")
                .frame(theme.panel_frame())
                .resizable(false)
                .show(ui, |ui| self.status_bar(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme.colors.background))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                self.screen(ui, rect);
            });
        self.main_menu(ui.ctx());
        self.poll_files(ui.ctx());
        self.confirm_dialog(ui.ctx());
        self.handle_close(ui.ctx());
        self.keyboard(ui);
        self.send_sequence();
        self.send_audio();
        self.finish_edit(ui);
        self.save_layout(ui);

        // Meters are in the mixer, and in the arrange view's track headers.
        let meters_shown = self.layout.shows(layout::PanelKind::Mixer)
            || self.layout.shows(layout::PanelKind::Arrange);
        let meters_moving = meters_shown && self.meters_active();
        if self.playing || meters_moving {
            ui.ctx().request_repaint();
        } else if self.project.any_editor_open() {
            // An open editor runs on our polling: its timers and input need ~60 checks a second.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        } else if self.project.has_plugins() {
            // Plugins' requests are answered once per frame, so keep frames coming.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        // Free what the engine sent back first: a removed plugin's handle must go after it.
        self.handle
            .collect_garbage(|slot| self.project.slot_freed(slot));
        self.project.poll_plugins();
    }
}

/// Opens the window and runs until it's closed.
pub fn run(
    project: Project,
    handle: EngineHandle,
    theme: Theme,
) -> Result<(), Box<dyn std::error::Error>> {
    let home = std::env::var("HOME").unwrap_or_default();
    let (layout, layout_warning) = layout::Layout::load();
    let saved_layout = layout.clone();
    let app = DawApp {
        project,
        handle,
        playing: false,
        timeline: TimelineView::default(),
        follow: true,
        tempo_edit: None,
        selected: None,
        selected_track: None,
        master_selected: false,
        last_wheel: f64::NEG_INFINITY,
        drag: None,
        split_at: 0,
        free_placement: false,
        play_start: 0,
        loop_drag: None,
        piano_roll: None,
        layout,
        saved_layout,
        meters: Vec::new(),
        master_meter: MeterState::default(),
        sequence: Vec::new(),
        audio_layout: Vec::new(),
        plugin_path: format!("{home}/.nix-profile/lib/clap/Surge XT.clap"),
        audio_path: String::new(),
        project_path: None,
        files: files::FilePicker::default(),
        confirm: None,
        after_save: None,
        quitting: false,
        error: None,
        warnings: layout_warning.into_iter().collect(),
        title_unsaved: false,
        keymap: commands::Keymap::fl_style(),
        focus: layout::PanelKind::Arrange,
        piano_keys: false,
        menu: menu::MainMenu::default(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([800.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "foss-daw",
        options,
        Box::new(|cc| {
            theme.apply(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}
