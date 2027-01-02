//! Screens and their layouts: which panels are where, and how big.
//!
//! A layout is a tree. A split divides its space between two parts, tabs show one of
//! several panels, and at the leaves are the panels themselves. Each screen has its own
//! tree; the numbered buttons in the top bar (or Alt+1, Alt+2…) switch between them. A
//! panel can be on several screens, and it's the same panel on each, not a copy.
//!
//! The layout is the user's, not the project's: it's kept in the settings folder and saved
//! whenever it changes. Dragging panels around (docking) can come later, on this same tree.

use super::DawApp;
use eframe::egui::{self, CursorIcon, Id, Rect, Sense, Stroke, Ui, UiBuilder};
use foss_daw_ui_kit::{Theme, widgets as w};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How thick the handle between two parts of a split is, in pixels.
const DIVIDER: f32 = 6.0;
/// A split never gives either part less than this share of its space.
const MIN_FRACTION: f32 = 0.08;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PanelKind {
    Browser,
    Arrange,
    Mixer,
    PianoRoll,
}

impl PanelKind {
    fn title(self) -> &'static str {
        match self {
            Self::Browser => "Browser",
            Self::Arrange => "Arrange",
            Self::Mixer => "Mixer",
            Self::PianoRoll => "Piano roll",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Direction {
    /// Side by side: the first part on the left.
    Across,
    /// One above the other: the first part on top.
    Down,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Node {
    Split {
        direction: Direction,
        /// The first part's share of the space, from 0 to 1.
        fraction: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
    Tabs {
        tabs: Vec<PanelKind>,
        /// Which tab is in front.
        active: usize,
    },
    Panel {
        panel: PanelKind,
    },
}

impl Node {
    fn split(direction: Direction, fraction: f32, first: Node, second: Node) -> Self {
        Self::Split {
            direction,
            fraction,
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    fn panel(panel: PanelKind) -> Self {
        Self::Panel { panel }
    }

    pub(super) fn contains(&self, kind: PanelKind) -> bool {
        match self {
            Self::Split { first, second, .. } => first.contains(kind) || second.contains(kind),
            Self::Tabs { tabs, .. } => tabs.contains(&kind),
            Self::Panel { panel } => *panel == kind,
        }
    }

    /// Whether anything here is left to show once the `hidden` panels are taken away.
    fn shows_anything(&self, hidden: &[PanelKind]) -> bool {
        match self {
            Self::Split { first, second, .. } => {
                first.shows_anything(hidden) || second.shows_anything(hidden)
            }
            Self::Tabs { tabs, .. } => tabs.iter().any(|t| !hidden.contains(t)),
            Self::Panel { panel } => !hidden.contains(panel),
        }
    }

    /// Whether `kind` is on screen: in the tree, not hidden, and in front if it's a tab.
    fn shows(&self, kind: PanelKind, hidden: &[PanelKind]) -> bool {
        if hidden.contains(&kind) {
            return false;
        }
        match self {
            Self::Split { first, second, .. } => {
                first.shows(kind, hidden) || second.shows(kind, hidden)
            }
            Self::Tabs { tabs, active } => tabs.get(*active) == Some(&kind),
            Self::Panel { panel } => *panel == kind,
        }
    }

    /// Brings `kind`'s tab to the front, if it's in a tab group here.
    fn bring_forward(&mut self, kind: PanelKind) {
        match self {
            Self::Split { first, second, .. } => {
                first.bring_forward(kind);
                second.bring_forward(kind);
            }
            Self::Tabs { tabs, active } => {
                if let Some(index) = tabs.iter().position(|&t| t == kind) {
                    *active = index;
                }
            }
            Self::Panel { .. } => {}
        }
    }

    /// Fixes what a hand-edited file could get wrong: empty tab groups, a tab that isn't
    /// there, splits out of range. Returns `None` if nothing is left.
    fn repaired(self) -> Option<Node> {
        match self {
            Self::Split {
                direction,
                fraction,
                first,
                second,
            } => match (first.repaired(), second.repaired()) {
                (Some(first), Some(second)) => Some(Node::split(
                    direction,
                    clamp_fraction(fraction),
                    first,
                    second,
                )),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            },
            Self::Tabs { tabs, active } if !tabs.is_empty() => Some(Self::Tabs {
                active: active.min(tabs.len() - 1),
                tabs,
            }),
            Self::Tabs { .. } => None,
            panel @ Self::Panel { .. } => Some(panel),
        }
    }
}

fn clamp_fraction(fraction: f32) -> f32 {
    if fraction.is_finite() {
        fraction.clamp(MIN_FRACTION, 1.0 - MIN_FRACTION)
    } else {
        0.5
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Screen {
    pub(super) name: String,
    pub(super) root: Node,
    /// Panels in the tree that are switched off on this screen, like a hidden browser.
    #[serde(default)]
    pub(super) hidden: Vec<PanelKind>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Layout {
    pub(super) screens: Vec<Screen>,
    /// The screen that's showing.
    #[serde(default)]
    pub(super) current: usize,
}

impl Layout {
    /// The starting layout, arranged like Ableton Live's: the browser on the left, the
    /// timeline in the middle and the editors along the bottom. A second screen is all mixer.
    pub(super) fn preset() -> Self {
        let arrange = Node::split(
            Direction::Across,
            0.19,
            Node::panel(PanelKind::Browser),
            Node::split(
                Direction::Down,
                0.6,
                Node::panel(PanelKind::Arrange),
                Node::Tabs {
                    tabs: vec![PanelKind::PianoRoll, PanelKind::Mixer],
                    active: 1,
                },
            ),
        );
        Self {
            screens: vec![
                Screen {
                    name: "Arrange".to_string(),
                    root: arrange,
                    hidden: Vec::new(),
                },
                Screen {
                    name: "Mix".to_string(),
                    root: Node::panel(PanelKind::Mixer),
                    hidden: Vec::new(),
                },
            ],
            current: 0,
        }
    }

    pub(super) fn screen(&self) -> &Screen {
        &self.screens[self.current]
    }

    fn screen_mut(&mut self) -> &mut Screen {
        &mut self.screens[self.current]
    }

    /// Whether `kind` is on screen right now.
    pub(super) fn shows(&self, kind: PanelKind) -> bool {
        let screen = self.screen();
        screen.root.shows(kind, &screen.hidden)
    }

    /// Whether the current screen has `kind` in its layout, shown or hidden.
    pub(super) fn has(&self, kind: PanelKind) -> bool {
        self.screen().root.contains(kind)
    }

    /// Shows or hides `kind` on the current screen.
    pub(super) fn set_hidden(&mut self, kind: PanelKind, hide: bool) {
        let hidden = &mut self.screen_mut().hidden;
        hidden.retain(|&k| k != kind);
        if hide {
            hidden.push(kind);
        }
    }

    /// Brings `kind` into view: where it is on this screen (its tab to the front), or else
    /// on the first screen that has it. Nothing happens if no screen has it.
    pub(super) fn reveal(&mut self, kind: PanelKind) {
        let screen = if self.has(kind) {
            Some(self.current)
        } else {
            self.screens.iter().position(|s| s.root.contains(kind))
        };
        if let Some(index) = screen {
            self.current = index;
            self.set_hidden(kind, false);
            self.screen_mut().root.bring_forward(kind);
        }
    }

    /// Fixes a layout read from a file, or gives the preset if nothing usable is left.
    fn repaired(self) -> Self {
        let screens: Vec<Screen> = self
            .screens
            .into_iter()
            .filter_map(|screen| {
                Some(Screen {
                    root: screen.root.repaired()?,
                    ..screen
                })
            })
            .collect();
        if screens.is_empty() {
            return Self::preset();
        }
        Self {
            current: self.current.min(screens.len() - 1),
            screens,
        }
    }

    /// Reads a layout from JSON, fixing what it can.
    pub(super) fn from_json(json: &str) -> Result<Self, String> {
        let layout: Layout = serde_json::from_str(json).map_err(|e| e.to_string())?;
        Ok(layout.repaired())
    }

    pub(super) fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a layout is always valid JSON")
    }

    /// The saved layout, or the preset if there's none yet. A file that can't be read gives
    /// the preset too, and a warning.
    pub(super) fn load() -> (Self, Option<String>) {
        let Some(path) = file_path() else {
            return (Self::preset(), None);
        };
        match std::fs::read_to_string(&path) {
            Ok(json) => match Self::from_json(&json) {
                Ok(layout) => (layout, None),
                Err(e) => (
                    Self::preset(),
                    Some(format!(
                        "{} couldn't be read ({e}), so the default layout is used",
                        path.display()
                    )),
                ),
            },
            Err(_) => (Self::preset(), None), // not saved yet
        }
    }

    pub(super) fn save(&self) -> Result<(), String> {
        let path = file_path().ok_or("no settings folder: HOME isn't set")?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, self.to_json())
            .map_err(|e| format!("couldn't save {}: {e}", path.display()))
    }
}

/// Where the layout is saved: `~/.config/foss-daw/layout.json`, or under `$XDG_CONFIG_HOME`.
fn file_path() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(config.join("foss-daw").join("layout.json"))
}

impl DawApp {
    /// Draws the current screen's layout into `rect`.
    pub(super) fn screen(&mut self, ui: &mut Ui, rect: Rect) {
        // A copy to draw from, so the panels can use `self`. Split sizes and tabs changed
        // while drawing are written back.
        let screen = self.layout.screen().clone();
        let mut root = screen.root;
        self.node(
            ui,
            &mut root,
            rect,
            &screen.hidden,
            ui.scope_id().with(("screen", self.layout.current)),
        );
        self.layout.screen_mut().root = root;
    }

    fn node(&mut self, ui: &mut Ui, node: &mut Node, rect: Rect, hidden: &[PanelKind], id: Id) {
        match node {
            Node::Split {
                direction,
                fraction,
                first,
                second,
            } => {
                // A part with nothing to show gives its space to the other.
                match (first.shows_anything(hidden), second.shows_anything(hidden)) {
                    (true, false) => return self.node(ui, first, rect, hidden, id.with(0)),
                    (false, true) => return self.node(ui, second, rect, hidden, id.with(1)),
                    (false, false) => return,
                    (true, true) => {}
                }
                let (a, divider, b) = split_rect(rect, *direction, *fraction);
                self.node(ui, first, a, hidden, id.with(0));
                self.node(ui, second, b, hidden, id.with(1));
                if let Some(new) = drag_divider(ui, rect, divider, *direction, id.with("divider")) {
                    *fraction = new;
                }
            }
            Node::Tabs { tabs, active } => {
                let shown: Vec<PanelKind> = tabs
                    .iter()
                    .copied()
                    .filter(|t| !hidden.contains(t))
                    .collect();
                if shown.len() == 1 {
                    return self.panel(ui, shown[0], rect);
                }
                let theme = Theme::get(ui.ctx());
                let strip_height = theme.sizes.control_height + theme.sizes.spacing * 2.0;
                let (strip, body) = rect.split_top_bottom_at_y(rect.top() + strip_height);
                ui.painter().rect_filled(strip, 0.0, theme.colors.panel);
                let mut strip_ui = ui.new_child(
                    UiBuilder::new()
                        .max_rect(strip.shrink(theme.sizes.spacing))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                for (index, &tab) in tabs.iter().enumerate() {
                    if hidden.contains(&tab) {
                        continue;
                    }
                    let mut on = *active == index;
                    if w::toggle(&mut strip_ui, &mut on, tab.title()).clicked() {
                        *active = index;
                    }
                }
                if let Some(&tab) = tabs.get(*active) {
                    self.panel(ui, tab, body);
                }
            }
            Node::Panel { panel } => self.panel(ui, *panel, rect),
        }
    }

    /// Draws one panel into `rect`.
    fn panel(&mut self, ui: &mut Ui, kind: PanelKind, rect: Rect) {
        // A click anywhere in a panel gives it the keys, even if a widget there takes the click.
        let clicked_here = ui.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
        });
        if clicked_here {
            self.focus = kind;
        }
        let theme = Theme::get(ui.ctx());
        // The timeline and the mixer fill their space; the other panels get a margin.
        let (fill, margin) = match kind {
            PanelKind::Arrange => (theme.colors.background, 0.0),
            // The mixer's strips run to the panel's edges, as in the design.
            PanelKind::Mixer => (theme.colors.panel, 0.0),
            _ => (theme.colors.panel, theme.sizes.spacing * 1.5),
        };
        ui.painter().rect_filled(rect, 0.0, fill);
        let inner = rect.shrink(margin);
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(kind.title())
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        match kind {
            PanelKind::Browser => {
                egui::ScrollArea::vertical()
                    .id_salt("browser")
                    .show(&mut child, |ui| self.browser(ui));
            }
            PanelKind::Arrange => self.arrange(&mut child),
            PanelKind::Mixer => self.mixer(&mut child),
            PanelKind::PianoRoll => {
                if self.piano_roll.is_some() {
                    self.piano_roll(&mut child);
                } else {
                    w::dim_label(
                        &mut child,
                        "Double-click a MIDI region to edit its notes here.",
                    );
                }
            }
        }
    }
}

/// Divides `rect` into the first part, the divider, and the second part.
fn split_rect(rect: Rect, direction: Direction, fraction: f32) -> (Rect, Rect, Rect) {
    let fraction = clamp_fraction(fraction);
    match direction {
        Direction::Across => {
            let x = rect.left() + (rect.width() - DIVIDER) * fraction;
            let (first, rest) = rect.split_left_right_at_x(x);
            let (divider, second) = rest.split_left_right_at_x(x + DIVIDER);
            (first, divider, second)
        }
        Direction::Down => {
            let y = rect.top() + (rect.height() - DIVIDER) * fraction;
            let (first, rest) = rect.split_top_bottom_at_y(y);
            let (divider, second) = rest.split_top_bottom_at_y(y + DIVIDER);
            (first, divider, second)
        }
    }
}

/// The handle between two parts: draws it, and returns the new split while it's dragged.
fn drag_divider(ui: &Ui, rect: Rect, divider: Rect, direction: Direction, id: Id) -> Option<f32> {
    let theme = Theme::get(ui.ctx());
    let response = ui.interact(divider, id, Sense::drag());
    let active = response.hovered() || response.dragged();
    let color = if active {
        theme.colors.accent
    } else {
        theme.colors.border
    };
    let (icon, line) = match direction {
        Direction::Across => (
            CursorIcon::ResizeHorizontal,
            [divider.center_top(), divider.center_bottom()],
        ),
        Direction::Down => (
            CursorIcon::ResizeVertical,
            [divider.left_center(), divider.right_center()],
        ),
    };
    ui.painter()
        .rect_filled(divider, 0.0, theme.colors.background);
    ui.painter().line_segment(line, Stroke::new(1.0, color));
    if active {
        ui.ctx().set_cursor_icon(icon);
    }
    let pos = response
        .interact_pointer_pos()
        .filter(|_| response.dragged())?;
    let fraction = match direction {
        Direction::Across => (pos.x - rect.left()) / (rect.width() - DIVIDER).max(1.0),
        Direction::Down => (pos.y - rect.top()) / (rect.height() - DIVIDER).max(1.0),
    };
    Some(clamp_fraction(fraction))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn the_preset_has_the_browser_on_the_first_screen_only() {
        let mut layout = Layout::preset();
        assert!(layout.has(PanelKind::Browser));
        layout.current = 1;
        assert!(!layout.has(PanelKind::Browser));
        assert!(layout.shows(PanelKind::Mixer));
    }

    #[test]
    fn revealing_a_tab_brings_it_to_the_front() {
        let mut layout = Layout::preset();
        assert!(
            !layout.shows(PanelKind::PianoRoll),
            "the mixer tab is in front"
        );

        layout.reveal(PanelKind::PianoRoll);

        assert!(layout.shows(PanelKind::PianoRoll));
        assert!(!layout.shows(PanelKind::Mixer));
    }

    #[test]
    fn revealing_a_panel_the_screen_lacks_switches_to_one_that_has_it() {
        let mut layout = Layout::preset();
        layout.current = 1; // the mixer screen
        layout.reveal(PanelKind::PianoRoll);
        assert_eq!(layout.current, 0);
        assert!(layout.shows(PanelKind::PianoRoll));
    }

    #[test]
    fn each_screen_remembers_its_hidden_browser() {
        let mut layout = Layout::preset();
        layout.set_hidden(PanelKind::Browser, true);
        assert!(!layout.shows(PanelKind::Browser));
        assert!(layout.has(PanelKind::Browser), "hidden, not gone");

        let back = Layout::from_json(&layout.to_json()).unwrap();
        assert_eq!(back, layout);
    }

    #[test]
    fn a_broken_file_is_repaired() {
        let json = r#"{ "current": 7, "screens": [
            { "name": "A", "root": { "type": "tabs", "tabs": ["mixer"], "active": 5 } },
            { "name": "Empty", "root": { "type": "tabs", "tabs": [], "active": 0 } }
        ] }"#;
        let layout = Layout::from_json(json).unwrap();
        assert_eq!(layout.screens.len(), 1, "the empty screen is dropped");
        assert_eq!(layout.current, 0);
        assert!(layout.shows(PanelKind::Mixer));
    }

    #[test]
    fn a_split_keeps_both_parts_visible() {
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(1000.0, 500.0));
        let (a, divider, b) = split_rect(rect, Direction::Across, 0.0);
        assert!(a.width() > 50.0, "never squeezed to nothing");
        assert_eq!(divider.width(), DIVIDER);
        assert!((a.width() + divider.width() + b.width() - 1000.0).abs() < 0.01);
    }
}
