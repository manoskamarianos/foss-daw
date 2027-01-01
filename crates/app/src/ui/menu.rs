//! The main menu, opened from the button at the top left: groups on the left (File, Edit,
//! Create, View, Help), the open group's entries on the right, each with its keys.
//!
//! Entries run the same actions as the keyboard, and show the keymap's keys, so the two
//! can't disagree. Entries for what isn't built yet are shown greyed out.

use super::DawApp;
use super::commands::Action;
use eframe::egui::{self, Id, Pos2, Rect, Sense, Stroke, UiBuilder, vec2};
use foss_daw_ui_kit::gradient::{self, rgba};
use foss_daw_ui_kit::{Theme, widgets as w};

/// The menu's size, as in the design.
const SIZE: egui::Vec2 = vec2(452.0, 346.0);
/// The width of the groups column.
const GROUPS_WIDTH: f32 = 152.0;

/// One entry: its label, what it runs (`None`: not built yet), and whether a line goes
/// above it.
struct Entry {
    label: &'static str,
    action: Option<Action>,
    rule: bool,
}

const fn entry(label: &'static str, action: Option<Action>) -> Entry {
    Entry {
        label,
        action,
        rule: false,
    }
}

/// An entry with a line above it, starting a new part of the group.
const fn after_rule(label: &'static str, action: Option<Action>) -> Entry {
    Entry {
        label,
        action,
        rule: true,
    }
}

const GROUPS: [(&str, &[Entry]); 5] = [
    (
        "File",
        &[
            entry("New project", Some(Action::NewProject)),
            entry("New from template", None),
            entry("Open", Some(Action::Load)),
            entry("Open recent", None),
            after_rule("Save", Some(Action::Save)),
            entry("Save as", Some(Action::SaveAs)),
            entry("Collect files and save", None),
            after_rule("Import audio or MIDI", Some(Action::ImportAudio)),
            entry("Export", None),
            after_rule("Close project", None),
        ],
    ),
    (
        "Edit",
        &[
            entry("Undo", Some(Action::Undo)),
            entry("Redo", Some(Action::Redo)),
            after_rule("Cut", None),
            entry("Copy", None),
            entry("Paste", None),
            entry("Duplicate", None),
            entry("Delete", Some(Action::Delete)),
            after_rule("Select all", None),
        ],
    ),
    (
        "Create",
        &[
            entry("Audio track", Some(Action::AudioTrack)),
            entry("MIDI track", Some(Action::MidiTrack)),
            entry("Group track", None),
            entry("Bus", None),
            after_rule("Section", None),
            entry("Tempo change", None),
            entry("Meter change", None),
        ],
    ),
    (
        "View",
        &[
            entry("Screen 1", Some(Action::Screen(0))),
            entry("Screen 2", Some(Action::Screen(1))),
            entry("Screen 3", Some(Action::Screen(2))),
            after_rule("Browser", Some(Action::Browser)),
            after_rule("Zoom in", None),
            entry("Zoom out", None),
            entry("Fit project to window", None),
            after_rule("Full screen", Some(Action::FullScreen)),
            entry("Reset layout", Some(Action::ResetLayout)),
        ],
    ),
    (
        "Help",
        &[
            entry("User guide", None),
            entry("Keyboard shortcuts", None),
            after_rule("Check for updates", None),
            entry("About", None),
        ],
    ),
];

/// Whether the menu is open, and where.
#[derive(Default)]
pub(super) struct MainMenu {
    pub(super) open: bool,
    /// The group showing on the right.
    group: usize,
    /// The button that opens it, to hang the menu under and to not count as "outside".
    pub(super) button: Option<(Id, Rect)>,
}

impl DawApp {
    /// Whether `action` can run now, for greying out its entry.
    fn can_run(&self, action: Action) -> bool {
        match action {
            Action::Undo => self.project.can_undo(),
            Action::Redo => self.project.can_redo(),
            Action::Screen(index) => index < self.layout.screens.len(),
            _ => true,
        }
    }

    /// Draws the menu when it's open, and runs what's picked.
    pub(super) fn main_menu(&mut self, ctx: &egui::Context) {
        let Some((button_id, button)) = self.menu.button else {
            return;
        };
        if !self.menu.open {
            return;
        }
        let theme = Theme::get(ctx);
        let mut picked = None;
        let area = egui::Area::new(button_id.with("menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(button.left_bottom() + vec2(0.0, 8.0))
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(SIZE, Sense::click());
                let painter = ui.painter();
                gradient::shadow(painter, rect, 10.0, 10, 28, rgba(12, 16, 20, 0.16));
                painter.rect_filled(rect, 10.0, theme.colors.surface);
                let (left, right) = rect.split_left_right_at_x(rect.left() + GROUPS_WIDTH);
                let left_corners = egui::CornerRadius {
                    nw: 10,
                    sw: 10,
                    ..Default::default()
                };
                painter.rect_filled(left, left_corners, theme.colors.panel);
                painter.vline(
                    left.right(),
                    left.y_range(),
                    Stroke::new(1.0, theme.colors.border),
                );
                painter.rect_stroke(
                    rect,
                    10.0,
                    Stroke::new(1.0, theme.colors.border),
                    egui::StrokeKind::Inside,
                );

                // The groups, with Preferences and Quit at the bottom.
                let mut groups = column(ui, left.shrink(5.0));
                for (index, (label, _)) in GROUPS.iter().enumerate() {
                    let response = w::menu_group(&mut groups, label, self.menu.group == index);
                    if response.hovered() || response.clicked() {
                        self.menu.group = index;
                    }
                }
                let bottom = Rect::from_x_y_ranges(
                    left.shrink(5.0).x_range(),
                    left.bottom() - 5.0 - 11.0 - w::MENU_ROW * 2.0..=left.bottom() - 5.0,
                );
                let mut bottom = column(ui, bottom);
                w::menu_rule(&mut bottom);
                w::menu_item(&mut bottom, "Preferences", None, false);
                if w::menu_item(&mut bottom, "Quit", None, true).clicked() {
                    picked = Some(Action::Quit);
                }

                // The open group's entries.
                let mut entries = column(ui, right.shrink(5.0));
                for entry in GROUPS[self.menu.group].1 {
                    if entry.rule {
                        w::menu_rule(&mut entries);
                    }
                    let enabled = entry.action.is_some_and(|action| self.can_run(action));
                    let keys = entry
                        .action
                        .and_then(|action| self.keymap.keys_for(action, ctx));
                    if w::menu_item(&mut entries, entry.label, keys.as_deref(), enabled).clicked() {
                        picked = entry.action;
                    }
                }
            });

        // Esc, or a click anywhere else, closes it.
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|pos: Pos2| {
                    !area.response.rect.contains(pos) && !button.contains(pos)
                })
        });
        if escape || clicked_outside || picked.is_some() {
            self.menu.open = false;
        }
        if let Some(action) = picked {
            self.run(action, ctx);
        }
    }
}

/// A column of rows in `rect`, one under another with no gaps.
fn column(ui: &mut egui::Ui, rect: Rect) -> egui::Ui {
    let mut column = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    column.spacing_mut().item_spacing.y = 0.0;
    column
}
