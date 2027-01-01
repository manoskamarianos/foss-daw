//! Asking before unsaved changes are lost: New, Open and Quit (the menu's, or the window's
//! close button) first offer to save.

use super::DawApp;
use super::files::Purpose;
use eframe::egui::{self, Id, Key, Modifiers};
use foss_daw_ui_kit::{Theme, widgets as w};

/// What's waiting on the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum After {
    New,
    Open,
    Quit,
}

/// The dialog's buttons.
enum Choice {
    Save,
    DontSave,
    Cancel,
}

impl DawApp {
    /// Does `after`, asking first if there are unsaved changes.
    pub(super) fn guard(&mut self, after: After) {
        if self.project.has_unsaved_changes() {
            self.confirm = Some(after);
        } else {
            self.proceed(after);
        }
    }

    /// Does `after`, no questions asked.
    pub(super) fn proceed(&mut self, after: After) {
        match after {
            After::New => self.new_project(),
            After::Open => self.files.ask(Purpose::Open),
            After::Quit => self.quitting = true,
        }
    }

    /// Catches the window's close button when there are unsaved changes, and closes the
    /// window once quitting is settled.
    pub(super) fn handle_close(&mut self, ctx: &egui::Context) {
        if self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.project.has_unsaved_changes() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(After::Quit);
        }
    }

    /// Shows the "save changes?" dialog while there's a question, and acts on the answer.
    pub(super) fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(after) = self.confirm else {
            return;
        };
        let theme = Theme::get(ctx);
        let title = format!("Save changes to “{}”?", self.project_name());
        let (clicked, clicked_behind) = w::dialog(ctx, Id::unique("save changes"), &title, |ui| {
            ui.label(
                egui::RichText::new("Your changes will be lost if you don't save them.")
                    .color(theme.colors.text_dim),
            );
            let mut choice = None;
            ui.horizontal(|ui| {
                ui.set_min_width(380.0);
                if w::button(ui, "Don't save").clicked() {
                    choice = Some(Choice::DontSave);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::primary_button(ui, "Save").clicked() {
                        choice = Some(Choice::Save);
                    }
                    if w::button(ui, "Cancel").clicked() {
                        choice = Some(Choice::Cancel);
                    }
                });
            });
            choice
        });
        let (enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let choice = match clicked {
            Some(choice) => choice,
            None if enter => Choice::Save,
            None if escape || clicked_behind => Choice::Cancel,
            None => return,
        };
        self.confirm = None;
        match choice {
            Choice::Save => self.save_then(after),
            Choice::DontSave => self.proceed(after),
            Choice::Cancel => {}
        }
    }

    /// Saves, then does `after` if saving worked. With no file yet, asks where first.
    fn save_then(&mut self, after: After) {
        if self.project_path.is_none() {
            self.after_save = Some(after);
            self.files.ask(Purpose::SaveAs);
            return;
        }
        self.save_project();
        if !self.project.has_unsaved_changes() {
            self.proceed(after);
        }
    }
}
