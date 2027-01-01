//! The window. Only drawing and input: all project logic lives in `project`.
//!
//! Everything is drawn with our own components (`ui-kit`), never egui's defaults, so the
//! look can change without touching these files.
//!
//! The layout: the transport bar on top, the browser on the left, the arrange view in the
//! middle, and a status bar at the bottom when there's an error or warning to show.

mod arrange;
mod browser;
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

/// What the bottom panel shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bottom {
    Mixer,
    PianoRoll,
}

struct DawApp {
    project: Project,
    handle: EngineHandle,
    playing: bool,
    show_browser: bool,
    /// Which stretch of time the arrange view shows.
    timeline: TimelineView,
    /// Keep the playhead in view while playing, turning the page when it runs off.
    follow: bool,
    /// The selected region, if any.
    selected: Option<crate::project::RegionId>,
    /// The track last clicked, where "Add audio" puts its clip if it's an audio track.
    selected_track: Option<usize>,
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
    /// What the bottom panel shows, if it's open.
    bottom: Option<Bottom>,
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
    project_path: String,
    /// The last error to show the user, if any.
    error: Option<String>,
    /// Warnings from the last save or load, e.g. a plugin that lost its settings.
    warnings: Vec<String>,
    /// Whether the window title shows unsaved changes, so it's only changed when needed.
    title_unsaved: bool,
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

    /// The bottom panel: tabs to pick what it shows, then that.
    fn bottom_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let mut tab = |ui: &mut egui::Ui, text: &str, which: Bottom| {
                let mut on = self.bottom == Some(which);
                if w::toggle(ui, &mut on, text).clicked() {
                    self.bottom = Some(which);
                }
            };
            tab(ui, "Mixer", Bottom::Mixer);
            if self.piano_roll.is_some() {
                tab(ui, "Piano roll", Bottom::PianoRoll);
            }
        });
        ui.separator();
        match self.bottom {
            Some(Bottom::Mixer) => self.mixer(ui),
            Some(Bottom::PianoRoll) => {
                self.piano_roll(ui);
                if self.piano_roll.is_none() {
                    self.bottom = None; // its close button was clicked
                }
            }
            None => {}
        }
    }

    /// Ends an edit once it's really finished: the mouse is let go and nothing is being
    /// typed. So a whole drag, or a whole typed value, is one undo step.
    fn finish_edit(&mut self, ui: &egui::Ui) {
        let busy = ui.input(|i| i.pointer.any_down()) || ui.ctx().egui_wants_keyboard_input();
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

    /// Ctrl+Z undoes; Ctrl+Shift+Z or Ctrl+Y redoes. Not while typing: text fields have
    /// their own undo.
    fn undo_keys(&mut self, ui: &egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        use egui::{Key, Modifiers};
        let (undo, redo) = ui.input_mut(|i| {
            // Shift first: Ctrl+Shift+Z would otherwise count as Ctrl+Z.
            let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::COMMAND, Key::Y);
            let undo = i.consume_key(Modifiers::COMMAND, Key::Z);
            (undo, redo)
        });
        if undo {
            self.undo();
        } else if redo {
            self.redo();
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

    fn keyboard(&mut self, ui: &mut egui::Ui) {
        // Letters typed into a text field are text, not notes.
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        // The track of the region open in the piano roll, or else the first instrument track.
        let open = self.piano_roll.as_ref();
        let open_track = open.and_then(|roll| self.project.region_track(roll.region));
        let Some(track) = open_track.or(self.project.instrument_track()) else {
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
                        ..
                    } => {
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

        self.space_key(ui);
        self.undo_keys(ui);

        // Panels go outside-in: first the edges, then the middle takes what's left.
        egui::Panel::top("transport")
            .frame(theme.panel_frame())
            .resizable(false)
            .show(ui, |ui| self.transport_bar(ui));
        if self.error.is_some() || !self.warnings.is_empty() {
            egui::Panel::bottom("status")
                .frame(theme.panel_frame())
                .resizable(false)
                .show(ui, |ui| self.status_bar(ui));
        }
        let mut show_browser = self.show_browser;
        egui::Panel::left("browser")
            .frame(theme.panel_frame())
            .resizable(true)
            .default_size(theme.sizes.browser_width)
            .size_range(160.0..=480.0)
            // A copy, because the browser itself needs `self` (and dragging it closed sets this).
            .show_collapsible(ui, &mut show_browser, |ui| self.browser(ui));
        self.show_browser = show_browser;
        if self.bottom.is_some() {
            egui::Panel::bottom("bottom")
                .frame(theme.panel_frame())
                .resizable(true)
                .default_size(theme.sizes.piano_roll_height)
                .size_range(160.0..=800.0)
                .show(ui, |ui| self.bottom_panel(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme.colors.background))
            .show(ui, |ui| self.arrange(ui));
        self.keyboard(ui);
        self.send_sequence();
        self.send_audio();
        self.finish_edit(ui);

        let meters_moving = self.bottom == Some(Bottom::Mixer) && self.meters_active();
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
    let app = DawApp {
        project,
        handle,
        playing: false,
        show_browser: true,
        timeline: TimelineView::default(),
        follow: true,
        selected: None,
        selected_track: None,
        drag: None,
        split_at: 0,
        free_placement: false,
        play_start: 0,
        loop_drag: None,
        piano_roll: None,
        bottom: None,
        meters: Vec::new(),
        master_meter: MeterState::default(),
        sequence: Vec::new(),
        audio_layout: Vec::new(),
        plugin_path: format!("{home}/.nix-profile/lib/clap/Surge XT.clap"),
        audio_path: String::new(),
        project_path: "project.fdaw".to_string(),
        error: None,
        warnings: Vec::new(),
        title_unsaved: false,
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
