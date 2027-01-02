//! The bar along the top, laid out like the design: the menu, the project and the screens on
//! the left, the transport and its readout in the middle, key mode and the CPU meter on the
//! right.

use super::commands::Action;
use super::files::Purpose;
use super::layout::PanelKind;
use super::{BEATS_PER_BAR, DawApp};
use crate::project::Ticks;
use eframe::egui::{self, Rect, Stroke, UiBuilder, vec2};
use foss_daw_engine::Command;
use foss_daw_ui_kit::widgets::{self as w, Icon};
use foss_daw_ui_kit::{Theme, fonts};
use std::path::PathBuf;

/// How high the top bar is.
pub(super) const BAR_HEIGHT: f32 = 56.0;
/// The space between the bar's groups.
const GAP: f32 = 12.0;
/// The transport buttons: five 34 px ones, the 46 px Play button, and the gaps.
const TRANSPORT_WIDTH: f32 = 5.0 * 34.0 + 46.0 + 5.0 * 4.0;
/// The readout: bar and beat, time, tempo, meter.
/// The space left and right of the bar's contents.
pub(super) const BAR_MARGIN: f32 = 14.0;

const DISPLAY_WIDTH: f32 = 118.0 + 84.0 + 62.0 + 48.0;

impl DawApp {
    pub(super) fn transport_bar(&mut self, ui: &mut egui::Ui) {
        let theme = Theme::get(ui.ctx());
        let rect = ui.max_rect();
        // The border runs the window's full width, past the bar's side margins.
        let mut edge = ui.painter().clone();
        let full = rect.expand2(egui::vec2(BAR_MARGIN, 0.0));
        edge.set_clip_rect(full);
        edge.hline(
            full.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme.colors.border),
        );
        // The transport sits in the middle of the window, with the rest on either side.
        let middle = Rect::from_center_size(
            rect.center(),
            vec2(TRANSPORT_WIDTH + GAP + DISPLAY_WIDTH, rect.height()),
        );
        let side = |min: f32, max: f32, layout: egui::Layout| {
            UiBuilder::new()
                .max_rect(Rect::from_x_y_ranges(min..=max, rect.y_range()))
                .layout(layout)
        };
        let left_to_right = egui::Layout::left_to_right(egui::Align::Center);
        let mut left = ui.new_child(side(rect.left(), middle.left() - GAP, left_to_right));
        left.spacing_mut().item_spacing.x = 14.0;
        self.top_left(&mut left);

        let mut centre = ui.new_child(side(middle.left(), middle.right(), left_to_right));
        centre.spacing_mut().item_spacing.x = 4.0;
        self.transport_buttons(&mut centre);
        centre.add_space(GAP - 4.0);
        self.display(&mut centre);

        let right_to_left = egui::Layout::right_to_left(egui::Align::Center);
        let mut right = ui.new_child(side(middle.right() + GAP, rect.right(), right_to_left));
        right.spacing_mut().item_spacing.x = 12.0;
        self.cpu_meter(&mut right);
        let hint = self.hint(
            "Key mode: play notes from the computer keyboard",
            Action::PianoKeys,
            &right,
        );
        let mut keys = self.piano_keys;
        if w::icon_toggle(&mut right, &mut keys, Icon::Keys)
            .on_hover_text(hint)
            .changed()
        {
            self.set_piano_keys(keys);
        }
    }

    /// The menu, the project's name, the screens, and the browser button.
    fn top_left(&mut self, ui: &mut egui::Ui) {
        let mut open = self.menu.open;
        let button = w::icon_toggle(ui, &mut open, Icon::Menu).on_hover_text("Main menu");
        self.menu.button = Some((button.id, button.rect));
        if button.clicked() {
            self.menu.open = open;
        }

        let name = self.project_name();
        let status = if self.project.has_unsaved_changes() {
            "Unsaved"
        } else {
            "Saved"
        };
        w::title_and_status(ui, &name, status);

        let labels: Vec<String> = (1..=self.layout.screens.len())
            .map(|n| n.to_string())
            .collect();
        let buttons = w::segmented(ui, &labels, self.layout.current);
        for (index, button) in buttons.into_iter().enumerate() {
            let name = &self.layout.screens[index].name;
            if button
                .on_hover_text(format!("{name} (Alt+{})", index + 1))
                .clicked()
            {
                self.layout.current = index;
            }
        }

        // Only on screens with a browser in their layout.
        if self.layout.has(PanelKind::Browser) {
            let mut shown = self.layout.shows(PanelKind::Browser);
            if w::icon_toggle(ui, &mut shown, Icon::Browser)
                .on_hover_text("Browser")
                .changed()
            {
                self.layout.set_hidden(PanelKind::Browser, !shown);
            }
        }
    }

    /// Back to the start, Play, Record, Loop, the metronome and Follow.
    fn transport_buttons(&mut self, ui: &mut egui::Ui) {
        if w::icon_button(ui, Icon::ToStart)
            .on_hover_text("Stop, back to where Play started. Again: back to bar 1")
            .clicked()
        {
            self.stop();
        }
        let hint = self.hint("Play / stop", Action::PlayStop, ui);
        if w::play_button(ui, self.playing)
            .on_hover_text(hint)
            .clicked()
        {
            self.toggle_play();
        }
        ui.add_enabled_ui(false, |ui| {
            w::record_toggle(ui, &mut false).on_disabled_hover_text("Recording: coming soon");
        });

        let mut looping = self.project.looping();
        let loop_hint = if self.project.loop_range().is_some() {
            "Loop on and off. Shift+drag on the ruler to change it"
        } else {
            "Loop. Shift+drag on the ruler to set one"
        };
        if w::icon_toggle(ui, &mut looping, Icon::Loop)
            .on_hover_text(loop_hint)
            .changed()
        {
            let command = self.project.set_looping(looping);
            self.send(command);
        }
        let hint = self.hint("Metronome", Action::Metronome, ui);
        let mut click = self.project.metronome();
        if w::icon_toggle(ui, &mut click, Icon::Metronome)
            .on_hover_text(hint)
            .changed()
        {
            let command = self.project.set_metronome(click);
            self.send(command);
        }
        w::icon_toggle(ui, &mut self.follow, Icon::Follow)
            .on_hover_text("Follow: keep the playhead in view while playing");
    }

    /// The readout: bar and beat, the time, the tempo, and the meter.
    fn display(&mut self, ui: &mut egui::Ui) {
        let theme = Theme::get(ui.ctx());
        let colors = &theme.colors;
        let (rect, _) = ui.allocate_exact_size(vec2(DISPLAY_WIDTH, 40.0), egui::Sense::hover());
        ui.painter().rect(
            rect,
            9.0,
            colors.surface,
            Stroke::new(1.0, colors.border),
            egui::StrokeKind::Inside,
        );

        let seconds = self.handle.position() as f64 / self.project.sample_rate() as f64;
        let beats = self.position_beats();
        let bar = (beats / BEATS_PER_BAR) as u64 + 1; // counted from 1
        let beat = (beats % BEATS_PER_BAR) as u64 + 1;
        let sixteenth = (beats.fract() * 4.0) as u64 + 1;
        let time = format!(
            "{:02}:{:02}.{}",
            (seconds / 60.0) as u64,
            (seconds % 60.0) as u64,
            (seconds.fract() * 10.0) as u64
        );

        let mut x = rect.left();
        let mut cell = |width: f32| {
            let cell = Rect::from_x_y_ranges(x..=x + width, rect.y_range());
            x += width;
            cell
        };
        let bars = cell(118.0);
        ui.painter().text(
            bars.center(),
            egui::Align2::CENTER_CENTER,
            format!("{bar:02}.{beat}.{sixteenth}"),
            fonts::number(20.0),
            colors.text,
        );
        let time_cell = cell(84.0);
        w::readout_cell(ui, time_cell, &time, "Time");
        let tempo_cell = cell(62.0);
        self.tempo_cell(ui, tempo_cell);
        let meter_cell = cell(48.0);
        w::readout_cell(ui, meter_cell, "4/4", "Meter");
    }

    /// The tempo: drag up or down to change it, or double-click to type it.
    fn tempo_cell(&mut self, ui: &mut egui::Ui, cell: Rect) {
        let id = ui.scope_id().with("tempo");
        if let Some(text) = &mut self.tempo_edit {
            let inner = cell.shrink2(vec2(8.0, 4.0));
            let edit = ui.put(
                inner,
                egui::TextEdit::singleline(text)
                    .font(fonts::value(12.0))
                    .frame(egui::Frame::NONE)
                    .id(id.with("typing")),
            );
            if !edit.has_focus() && !edit.lost_focus() {
                edit.request_focus();
            }
            if edit.lost_focus() {
                let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
                if let (false, Ok(tempo)) = (cancelled, text.trim().parse::<f64>()) {
                    let command = self.project.set_tempo(tempo.clamp(20.0, 300.0));
                    self.send(command);
                }
                self.tempo_edit = None;
            }
            return;
        }

        let tempo = self.project.tempo();
        w::readout_cell(ui, cell, &format!("{tempo:.1}"), "Tempo");
        let response = ui
            .interact(cell, id, egui::Sense::click_and_drag())
            .on_hover_text("Tempo: drag up or down, or double-click to type")
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if response.double_clicked() {
            self.tempo_edit = Some(format!("{tempo:.1}"));
        } else if response.dragged() {
            let step = if ui.input(|i| i.modifiers.shift) {
                0.01
            } else {
                0.1
            };
            let new = (tempo - response.drag_delta().y as f64 * step).clamp(20.0, 300.0);
            if new != tempo {
                let command = self.project.set_tempo(new);
                self.send(command);
            }
        }
    }

    /// How busy the audio engine is.
    fn cpu_meter(&self, ui: &mut egui::Ui) {
        let load = self.handle.load();
        w::cpu_meter(ui, load).on_hover_text(format!(
            "The audio engine uses {:.0}% of the time it has",
            load * 100.0
        ));
    }

    /// Starts playing from the playhead.
    fn play(&mut self) {
        self.playing = true;
        self.send(Command::Play);
    }

    /// Stops. While playing it goes back to where Play started; when already stopped, back
    /// to bar 1.
    pub(super) fn stop(&mut self) {
        if !self.playing {
            self.play_start = 0;
        }
        self.playing = false;
        self.send(Command::Stop);
        self.send(Command::Locate(self.play_start));
    }

    /// A hover hint with the action's key, like "Metronome (Ctrl+M)".
    fn hint(&self, text: &str, action: Action, ui: &egui::Ui) -> String {
        match self.keymap.keys_for(action, ui.ctx()) {
            Some(keys) => format!("{text} ({keys})"),
            None => text.to_string(),
        }
    }

    pub(super) fn toggle_play(&mut self) {
        if self.playing {
            self.stop();
        } else {
            self.play();
        }
    }

    /// Moves the playhead, playing or not. Play starts there from now on.
    pub(super) fn locate(&mut self, tick: Ticks) {
        self.play_start = tick.max(0);
        self.send(Command::Locate(self.play_start));
    }

    /// Saves to the project's file, or asks where first if it has none yet.
    pub(super) fn save_project(&mut self) {
        let Some(path) = &self.project_path else {
            self.files.ask(Purpose::SaveAs);
            return;
        };
        match self.project.save(&path.to_string_lossy()) {
            Ok(warnings) => {
                self.error = None;
                self.warnings = warnings;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The project's name: its file's, without `.fdaw`, or "Untitled".
    pub(super) fn project_name(&self) -> String {
        self.project_path
            .as_deref()
            .and_then(|path| path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string())
    }

    /// Loads the project in `path`, in place of this one.
    pub(super) fn open_project(&mut self, path: PathBuf) {
        match self.project.load(&path.to_string_lossy()) {
            Ok(loaded) => {
                self.warnings = loaded.warnings;
                self.apply(Ok(loaded.commands));
                self.project_path = Some(path);
                self.forget_selection();
            }
            Err(e) => self.apply(Err(e)),
        }
    }

    /// Starts over with an empty project, not saved anywhere yet.
    pub(super) fn new_project(&mut self) {
        self.stop();
        let commands = self.project.clear();
        self.apply(Ok(commands));
        self.project_path = None;
        self.warnings.clear();
        self.forget_selection();
        self.locate(0);
    }

    /// Forgets what was selected and open, for a project that's been replaced.
    fn forget_selection(&mut self) {
        self.selected = None;
        self.selected_track = None;
        self.piano_roll = None;
        self.drag = None;
        self.loop_drag = None;
    }
}
