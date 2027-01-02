//! The mixer, as in the design: Master pinned on the left, then a strip per track. Each
//! strip has its effects, pan, the fader and meter, mute and solo, and its name at the
//! bottom on the track's colour. The fader takes whatever height is left.
//!
//! The mute, solo, volume and pan controls are shared with the track headers in the
//! arrange view, so both always show the same values.

use super::DawApp;
use crate::project::Chain;
use eframe::egui::{
    self, Align, Align2, Color32, Layout, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2,
    vec2,
};
use foss_daw_ui_kit::level::{db_text, gain_to_position, position_to_gain};
use foss_daw_ui_kit::widgets::{self as w, Icon, MeterState};
use foss_daw_ui_kit::{Theme, fonts};

/// The narrowest a track's strip gets; past that the mixer scrolls sideways.
const STRIP_MIN: f32 = 104.0;
/// The widest a track's strip gets, so a few tracks don't stretch across the screen.
const STRIP_MAX: f32 = MASTER_WIDTH;
/// Master's strip width.
const MASTER_WIDTH: f32 = 118.0;
/// Master's colour on its name bar.
const MASTER_COLOR: Color32 = Color32::from_rgb(0x9A, 0xA2, 0xAB);
/// Text on a name bar, dark on every track colour.
const NAME_INK: Color32 = Color32::from_rgb(0x15, 0x18, 0x1C);

// The strip's parts, top to bottom, as in the design.
const PAD: f32 = 8.0;
const BOX: f32 = 28.0;
const BOX_GAP: f32 = 6.0;
/// The effects part is as tall as in the design: four rows. Longer chains scroll in it.
const RACK_HEIGHT: f32 = 150.0;
const SENDS_HEIGHT: f32 = 116.0;
const PAN_HEIGHT: f32 = 74.0;
const PAN_KNOB: f32 = 42.0;
const NUMBERS_HEIGHT: f32 = 24.0;
const FADER_PAD: f32 = 22.0;
/// The shortest the fader gets; below that the mixer scrolls up and down.
const FADER_MIN: f32 = 140.0;
const BUTTONS_HEIGHT: f32 = 26.0 + 9.0;
const NAME_HEIGHT: f32 = 32.0;

/// What a strip is for: a track, or the master.
#[derive(Clone, Copy)]
enum StripOf {
    Track(usize),
    Master,
}

impl StripOf {
    fn chain(self) -> Chain {
        match self {
            StripOf::Track(index) => Chain::Track(index),
            StripOf::Master => Chain::Master,
        }
    }
}

impl DawApp {
    pub(super) fn mixer(&mut self, ui: &mut Ui) {
        let tracks = self.project.tracks().len();
        let fixed = RACK_HEIGHT
            + SENDS_HEIGHT
            + PAN_HEIGHT
            + NUMBERS_HEIGHT
            + 2.0 * FADER_PAD
            + BUTTONS_HEIGHT
            + NAME_HEIGHT;

        let theme = Theme::get(ui.ctx());
        let colors = &theme.colors;
        ScrollArea::vertical()
            .id_salt("mixer-height")
            .auto_shrink(false)
            .show(ui, |ui| {
                // The fader takes all the height that's left.
                let height = ui.available_height().max(fixed + FADER_MIN);
                let (area, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                ui.painter().rect_filled(area, 0.0, colors.panel);

                // Master, pinned on the left with a firmer edge.
                let master = Rect::from_min_size(area.min, vec2(MASTER_WIDTH, height));
                self.strip(ui, StripOf::Master, master);
                ui.painter().vline(
                    master.right() + 1.0,
                    area.y_range(),
                    Stroke::new(2.0, colors.text_dim),
                );

                // The tracks, sharing the rest of the width, scrolling when they don't fit.
                let rest =
                    Rect::from_x_y_ranges(master.right() + 2.0..=area.right(), area.y_range());
                let width = if tracks == 0 {
                    STRIP_MIN
                } else {
                    (rest.width() / tracks as f32).clamp(STRIP_MIN, STRIP_MAX)
                };
                let mut inside = ui.new_child(UiBuilder::new().max_rect(rest));
                ScrollArea::horizontal()
                    .id_salt("mixer")
                    .auto_shrink(false)
                    .show(&mut inside, |ui| {
                        let (row, _) = ui.allocate_exact_size(
                            vec2(width * tracks as f32, height),
                            Sense::hover(),
                        );
                        for index in 0..tracks {
                            let rect = Rect::from_min_size(
                                pos2(row.left() + width * index as f32, row.top()),
                                vec2(width, height),
                            );
                            if ui.is_rect_visible(rect) {
                                self.strip(ui, StripOf::Track(index), rect);
                            }
                        }
                    });
            });
    }

    /// One strip in `rect`, as in the design.
    fn strip(&mut self, ui: &mut Ui, of: StripOf, rect: Rect) {
        let theme = Theme::get(ui.ctx());
        let colors = &theme.colors;
        let selected = match of {
            StripOf::Track(i) => self.selected_track == Some(i),
            StripOf::Master => self.master_selected && self.selected_track.is_none(),
        };
        // The selected strip is lighter, fading in and out.
        let lit = foss_daw_ui_kit::anim::fade(
            ui,
            ui.scope_id().with(("lit", chain_key(of.chain()))),
            selected,
        );
        if lit > 0.0 {
            let fill = foss_daw_ui_kit::anim::mix(colors.panel, colors.surface, lit);
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        let painter = ui.painter().clone();
        let line = move |y: f32| {
            painter.hline(rect.x_range(), y + 0.5, Stroke::new(1.0, colors.border));
        };
        let mut y = rect.top();

        // The effects.
        let rack = Rect::from_x_y_ranges(rect.x_range(), y..=y + RACK_HEIGHT);
        self.rack(ui, of.chain(), rack);
        y = rack.bottom();

        // Sends: shown, but they don't do anything yet. The master has none.
        line(y);
        let sends = Rect::from_x_y_ranges(rect.x_range(), y..=y + SENDS_HEIGHT);
        if matches!(of, StripOf::Track(_)) {
            add_send(ui, sends.shrink2(vec2(PAD, 10.0)), chain_key(of.chain()));
        }
        y = sends.bottom();

        // Pan and width. On the master, the pan is a balance.
        line(y);
        let pan = Rect::from_x_y_ranges(rect.x_range(), y..=y + PAN_HEIGHT);
        self.pan_knob(ui, of, pan);
        y = pan.bottom();

        // The fader's level, and the highest peak.
        line(y);
        let numbers = Rect::from_x_y_ranges(
            rect.left() + 12.0..=rect.right() - 12.0,
            y + 8.0..=y + NUMBERS_HEIGHT,
        );
        let gain = match of {
            StripOf::Track(index) => self.project.tracks()[index].gain,
            StripOf::Master => self.project.master_gain(),
        };
        ui.painter().text(
            numbers.left_center(),
            Align2::LEFT_CENTER,
            db_text(gain).trim_end_matches(" dB").to_string(),
            fonts::value(11.0),
            colors.text,
        );
        {
            let mut silent = MeterState::default();
            let meter = match of {
                StripOf::Track(index) => self.meters.get_mut(index).unwrap_or(&mut silent),
                StripOf::Master => &mut self.master_meter,
            };
            let mut right = ui.new_child(
                UiBuilder::new()
                    .max_rect(numbers)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            w::peak_number(&mut right, meter);
        }
        y = numbers.bottom();

        // The fader on the left and the meter on the right, taking the height that's left.
        let bottom = rect.bottom() - NAME_HEIGHT - BUTTONS_HEIGHT;
        let faders = Rect::from_x_y_ranges(
            rect.left() + 8.0..=rect.right() - 12.0,
            y + FADER_PAD..=bottom - FADER_PAD,
        );
        self.fader_and_meter(ui, of, faders);

        // Mute and solo.
        let buttons = Rect::from_x_y_ranges(
            rect.left() + PAD..=rect.right() - PAD,
            bottom..=bottom + 26.0,
        );
        self.strip_mute_solo(ui, of, buttons);

        // The name, on the track's colour.
        let name_bar =
            Rect::from_x_y_ranges(rect.x_range(), rect.bottom() - NAME_HEIGHT..=rect.bottom());
        let (name, color) = match of {
            StripOf::Track(index) => {
                let track = &self.project.tracks()[index];
                let color = colors.tracks[usize::from(track.color) % colors.tracks.len()];
                (track.name.clone(), color)
            }
            StripOf::Master => ("Master".to_string(), MASTER_COLOR),
        };
        ui.painter().rect_filled(name_bar, 0.0, color);
        let galley = ui.painter().layout(
            name.clone(),
            fonts::strong(12.0),
            NAME_INK,
            name_bar.width() - 2.0 * PAD,
        );
        let galley = if galley.rows.len() > 1 {
            let mut job = egui::text::LayoutJob::simple_singleline(
                name.clone(),
                fonts::strong(12.0),
                NAME_INK,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(name_bar.width() - 2.0 * PAD);
            ui.painter().layout_job(job)
        } else {
            galley
        };
        ui.painter()
            .galley(name_bar.center() - galley.size() / 2.0, galley, NAME_INK);
        let id = ui.scope_id().with(("strip-name", chain_key(of.chain())));
        ui.interact(name_bar, id, Sense::hover())
            .on_hover_text(&name);

        // The line between strips, last so it runs over the name bar too.
        if matches!(of, StripOf::Track(_)) {
            ui.painter().vline(
                rect.right() - 0.5,
                rect.y_range(),
                Stroke::new(1.0, colors.border),
            );
        }

        // Any press inside the strip, on a control or not, selects it.
        let pressed = ui.input(|i| i.pointer.any_pressed());
        if pressed && ui.rect_contains_pointer(rect) {
            match of {
                StripOf::Track(index) => {
                    self.selected_track = Some(index);
                    self.master_selected = false;
                }
                StripOf::Master => {
                    self.selected_track = None;
                    self.master_selected = true;
                }
            }
        }
    }

    /// The effects part of a strip, in `rack`: scrolls when the chain is longer than fits.
    fn rack(&mut self, ui: &mut Ui, chain: Chain, rack: Rect) {
        let inner = rack.shrink2(vec2(PAD, 10.0));
        let rows = self.project.inserts(chain).len() + 1;
        let content = rows as f32 * (BOX + BOX_GAP) - BOX_GAP;
        let mut inside = ui.new_child(UiBuilder::new().max_rect(inner));
        ScrollArea::vertical()
            .id_salt(("rack", chain_key(chain)))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut inside, |ui| {
                let (boxes, _) =
                    ui.allocate_exact_size(vec2(inner.width(), content), Sense::hover());
                self.insert_boxes(ui, chain, boxes);
            });
    }

    /// A chain's effects as boxes, then a "+" box to add one, filling `rack` from the top.
    ///
    /// Click an effect to open its window. Right-click it to bypass it or remove it. The
    /// dot shows whether it's on.
    fn insert_boxes(&mut self, ui: &mut Ui, chain: Chain, rack: Rect) {
        let theme = Theme::get(ui.ctx());
        let colors = &theme.colors;
        let slot = |row: usize| {
            Rect::from_min_size(
                pos2(rack.left(), rack.top() + row as f32 * (BOX + BOX_GAP)),
                vec2(rack.width(), BOX),
            )
        };
        let count = self.project.inserts(chain).len();
        for index in 0..count {
            let insert = &self.project.inserts(chain)[index];
            let (name, on) = (insert.name.clone(), !insert.bypassed);
            let has_editor = self.project.insert_has_editor(chain, index);
            let click = if self.project.is_insert_editor_open(chain, index) {
                "close"
            } else {
                "open"
            };
            let rect = slot(index);
            let id = ui.scope_id().with(("insert", chain_key(chain), index));
            let response = ui.interact(rect, id, Sense::click());
            let hover = foss_daw_ui_kit::anim::fade(ui, id.with("hover"), response.hovered());

            let painter = ui.painter();
            let fill = foss_daw_ui_kit::anim::mix(colors.surface, colors.surface_hover, hover);
            painter.rect(
                rect,
                6.0,
                fill,
                Stroke::new(1.0, colors.border),
                egui::StrokeKind::Inside,
            );
            let ink = if on { colors.text } else { colors.text_dim };
            let dot = if on { colors.meter_low } else { colors.border };
            let text_width = rect.width() - 8.0 - 6.0 - 6.0 - 8.0;
            let mut job =
                egui::text::LayoutJob::simple_singleline(name.clone(), fonts::body(11.0), ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
            let galley = painter.layout_job(job);
            painter.galley(
                pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
                galley,
                ink,
            );
            painter.circle_filled(pos2(rect.right() - 8.0 - 3.0, rect.center().y), 3.0, dot);

            let hint = match (has_editor, on) {
                (true, true) => format!("{name}\nClick: {click}. Right-click: bypass, remove"),
                (true, false) => {
                    format!("{name} (bypassed)\nClick: {click}. Right-click: turn on, remove")
                }
                (false, true) => format!("{name}\nRight-click: bypass, remove"),
                (false, false) => format!("{name} (bypassed)\nRight-click: turn on, remove"),
            };
            let response = response.on_hover_text(hint);
            if has_editor && response.clicked() {
                let result = self.project.toggle_insert_editor(chain, index);
                self.error = result.err();
            }
            let mut remove = false;
            response.context_menu(|ui| {
                ui.set_width(160.0);
                let label = if on { "Bypass" } else { "Turn on" };
                if w::menu_item(ui, label, None, true).clicked() {
                    let command = self.project.set_insert_bypass(chain, index, on);
                    self.send(command);
                    ui.close();
                }
                if w::menu_item(ui, "Remove", None, true).clicked() {
                    remove = true;
                    ui.close();
                }
            });
            if remove {
                let commands = self.project.remove_insert(chain, index);
                self.apply(Ok(commands));
                return; // the list changed under us; it's drawn again next frame
            }
        }

        // The "+" box.
        let rect = slot(count);
        let id = ui.scope_id().with(("add-insert", chain_key(chain)));
        let add = ui
            .interact(rect, id, Sense::click())
            .on_hover_text("Add an effect");
        let hover = foss_daw_ui_kit::anim::fade(ui, id.with("hover"), add.hovered());
        let painter = ui.painter();
        let fill = colors.well.gamma_multiply(0.5 + 0.3 * hover);
        painter.rect_filled(rect, 6.0, fill);
        w::paint_icon(painter, Icon::Plus, rect.center(), 12.0, colors.text_dim);
        let plugin = std::path::Path::new(&self.plugin_path)
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        egui::Popup::menu(&add).show(|ui| {
            ui.set_width(200.0);
            let label = format!("Plugin: {plugin}");
            if w::menu_item(ui, &label, None, !plugin.is_empty()).clicked() {
                let result = self.project.add_effect(chain, &self.plugin_path);
                self.apply(result);
                ui.close();
            }
            if w::menu_item(ui, "Utility (volume)", None, true).clicked() {
                let result = self.project.add_utility(chain);
                self.apply(result);
                ui.close();
            }
        });
    }

    /// The fader and meter in `area`: the fader on the left, the meter on the right.
    fn fader_and_meter(&mut self, ui: &mut Ui, of: StripOf, area: Rect) {
        let height = area.height();
        let mut gain = match of {
            StripOf::Track(index) => self.project.tracks()[index].gain,
            StripOf::Master => self.project.master_gain(),
        };
        let mut left = ui.new_child(UiBuilder::new().max_rect(area));
        let moved = w::fader_sized(&mut left, &mut gain, height)
            .on_hover_text(db_text(gain))
            .changed();
        if moved {
            let command = match of {
                StripOf::Track(index) => self.project.set_gain(index, gain),
                StripOf::Master => self.project.set_master_gain(gain),
            };
            self.send(command);
        }
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::right_to_left(Align::Min)),
        );
        let silent = MeterState::default();
        let meter = match of {
            StripOf::Track(index) => self.meters.get(index).unwrap_or(&silent),
            StripOf::Master => &self.master_meter,
        };
        w::meter_sized(&mut right, meter, height);
    }

    /// A strip's M and S, side by side, filling `area`.
    /// The master's M mutes everything; its S is dimmed, since solo doesn't apply to it.
    fn strip_mute_solo(&mut self, ui: &mut Ui, of: StripOf, area: Rect) {
        let mut inside = ui.new_child(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::left_to_right(Align::Center)),
        );
        inside.spacing_mut().item_spacing.x = 4.0;
        let width = (area.width() - 4.0) / 2.0;
        match of {
            StripOf::Track(index) => self.mute_solo_buttons(&mut inside, index, width, 26.0),
            StripOf::Master => {
                let mut muted = self.project.master_muted();
                let mute =
                    w::small_toggle_wide(&mut inside, &mut muted, "M", w::Tone::Mute, width, 26.0)
                        .on_hover_text("Mute the master: silences everything");
                if mute.changed() {
                    let command = self.project.set_master_mute(muted);
                    self.send(command);
                }
                inside.add_enabled_ui(false, |ui| {
                    let mut soloed = false;
                    w::small_toggle_wide(ui, &mut soloed, "S", w::Tone::Accent, width, 26.0)
                        .on_disabled_hover_text("Solo doesn't apply to the master");
                });
            }
        }
    }

    /// A track's Mute and Solo buttons. Solos add up; Ctrl+click solos only this track.
    /// `width` and `height` are each button's size.
    pub(super) fn mute_solo_buttons(&mut self, ui: &mut Ui, index: usize, width: f32, height: f32) {
        let track = &self.project.tracks()[index];
        let (mut muted, mut soloed) = (track.muted, track.soloed);
        ui.horizontal(|ui| {
            if w::small_toggle_wide(ui, &mut muted, "M", w::Tone::Mute, width, height)
                .on_hover_text("Mute")
                .changed()
            {
                let command = self.project.set_mute(index, muted);
                self.send(command);
            }
            let solo = w::small_toggle_wide(ui, &mut soloed, "S", w::Tone::Accent, width, height)
                .on_hover_text("Solo (Ctrl+click: solo only this track)");
            if solo.changed() {
                let exclusive = ui.input(|i| i.modifiers.command);
                // Ctrl+click on a track that's already soloed keeps it soloed, alone.
                let soloed = soloed || exclusive;
                let command = self.project.set_solo(index, soloed, exclusive);
                self.send(command);
            }
        });
    }

    /// A small volume knob, on the same scale as the faders.
    pub(super) fn volume_knob(&mut self, ui: &mut Ui, index: usize, diameter: f32) {
        let gain = self.project.tracks()[index].gain;
        let mut position = gain_to_position(gain);
        let knob = w::knob_sized(
            ui,
            &mut position,
            0.0..=1.0,
            gain_to_position(1.0),
            diameter,
        )
        .on_hover_text(format!("Volume {}", db_text(gain)));
        if knob.changed() {
            let command = self.project.set_gain(index, position_to_gain(position));
            self.send(command);
        }
    }

    /// Pan and Width side by side in `area`, as in the design: each a label over a knob.
    fn pan_knob(&mut self, ui: &mut Ui, of: StripOf, area: Rect) {
        let theme = Theme::get(ui.ctx());
        let (mut pan, mut width) = match of {
            StripOf::Track(index) => {
                let track = &self.project.tracks()[index];
                (track.pan, track.width)
            }
            StripOf::Master => (self.project.master_pan(), self.project.master_width()),
        };
        let top = area.top() + 7.0;
        let column = |offset: f32| area.center().x + offset;
        let label = |ui: &Ui, x: f32, text: &str, ink: Color32| {
            ui.painter().text(
                pos2(x, top + 7.0),
                Align2::CENTER_CENTER,
                text,
                fonts::body(11.0),
                ink,
            );
        };
        let knob_at = |x: f32| {
            Rect::from_min_size(
                pos2(x - PAN_KNOB / 2.0, top + 14.0 + 2.0),
                vec2(PAN_KNOB, PAN_KNOB),
            )
        };
        let (pan_x, width_x) = (column(-26.0), column(26.0));
        label(ui, pan_x, "Pan", theme.colors.text_dim);
        let mut inside = ui.new_child(UiBuilder::new().max_rect(knob_at(pan_x)));
        let knob = w::knob_sized(&mut inside, &mut pan, -1.0..=1.0, 0.0, PAN_KNOB)
            .on_hover_text(pan_text(pan));

        label(ui, width_x, "Width", theme.colors.text_dim);
        let mut width_ui = ui.new_child(UiBuilder::new().max_rect(knob_at(width_x)));
        let width_knob = w::knob_sized(&mut width_ui, &mut width, 0.0..=2.0, 1.0, PAN_KNOB)
            .on_hover_text(format!("Width {:.0}%", width * 100.0));
        if knob.changed() {
            let command = match of {
                StripOf::Track(index) => self.project.set_pan(index, pan),
                StripOf::Master => self.project.set_master_pan(pan),
            };
            self.send(command);
        }
        if width_knob.changed() {
            let command = match of {
                StripOf::Track(index) => self.project.set_width(index, width),
                StripOf::Master => self.project.set_master_width(width),
            };
            self.send(command);
        }
    }

    /// Takes in the engine's latest levels. Runs every frame, mixer open or not, so the
    /// peak numbers keep counting.
    pub(super) fn update_meters(&mut self, now: f64) {
        let levels = self.handle.levels();
        self.meters
            .resize_with(self.project.tracks().len(), MeterState::default);
        for (index, meter) in self.meters.iter_mut().enumerate() {
            if let Some(level) = levels.track(index) {
                meter.update(level.take_peaks(), level.rms_sides(), now);
            }
        }
        let master = levels.master();
        self.master_meter
            .update(master.take_peaks(), master.rms_sides(), now);
    }

    /// Whether any meter is moving, so the mixer needs redrawing.
    pub(super) fn meters_active(&self) -> bool {
        self.master_meter.is_active() || self.meters.iter().any(MeterState::is_active)
    }
}

/// "Add send", as in the design: a "+" and the words, in a row at the top of `area`.
/// Sends don't exist yet, so it's dimmed and does nothing.
fn add_send(ui: &mut Ui, area: Rect, key: usize) {
    let theme = Theme::get(ui.ctx());
    let row = Rect::from_min_size(area.min, vec2(area.width(), BOX));
    let ink = theme.colors.text_dim.gamma_multiply(0.6);
    let painter = ui.painter();
    w::paint_icon(
        painter,
        Icon::Plus,
        pos2(row.left() + 4.0 + 5.0, row.center().y),
        10.0,
        ink,
    );
    painter.text(
        pos2(row.left() + 4.0 + 10.0 + 7.0, row.center().y),
        Align2::LEFT_CENTER,
        "Add send",
        fonts::body(12.0),
        ink,
    );
    ui.interact(row, ui.scope_id().with(("add-send", key)), Sense::hover())
        .on_hover_text("Sends come later");
}

/// Which chain a strip is for, as a number for its widgets' ids.
fn chain_key(chain: Chain) -> usize {
    match chain {
        Chain::Track(index) => index,
        Chain::Master => usize::MAX,
    }
}

/// A pan position as text: "Center", "30% L" or "30% R".
fn pan_text(pan: f32) -> String {
    let percent = (pan.abs() * 100.0).round();
    if percent == 0.0 {
        "Pan: Center".to_string()
    } else if pan < 0.0 {
        format!("Pan: {percent:.0}% L")
    } else {
        format!("Pan: {percent:.0}% R")
    }
}
