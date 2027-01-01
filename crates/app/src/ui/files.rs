//! Picking files: the system's own file dialog, for opening and saving projects and for
//! importing audio.
//!
//! The dialog runs on a thread of its own, so the window keeps drawing (and plugins keep
//! being answered) while it's open. The answer is picked up on a later frame.

use super::DawApp;
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// What the file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Open,
    SaveAs,
    ImportAudio,
}

/// The file dialog that's open, if one is.
#[derive(Default)]
pub(super) struct FilePicker {
    waiting: Option<(Purpose, Receiver<Option<PathBuf>>)>,
}

/// The extension of project files.
const PROJECT_EXTENSION: &str = "fdaw";
/// The audio files we can read.
const AUDIO_EXTENSIONS: [&str; 4] = ["wav", "flac", "mp3", "ogg"];

impl FilePicker {
    /// Opens a dialog for `purpose`. Does nothing if one is already open.
    pub(super) fn ask(&mut self, purpose: Purpose) {
        if self.waiting.is_some() {
            return;
        }
        let (send, receive) = channel();
        std::thread::spawn(move || {
            let dialog = rfd::FileDialog::new();
            let picked = match purpose {
                Purpose::Open => dialog
                    .set_title("Open project")
                    .add_filter("foss-daw project", &[PROJECT_EXTENSION])
                    .pick_file(),
                Purpose::SaveAs => dialog
                    .set_title("Save project as")
                    .add_filter("foss-daw project", &[PROJECT_EXTENSION])
                    .set_file_name(format!("Untitled.{PROJECT_EXTENSION}"))
                    .save_file(),
                Purpose::ImportAudio => dialog
                    .set_title("Import audio")
                    .add_filter("Audio", &AUDIO_EXTENSIONS)
                    .pick_file(),
            };
            // The window may be gone by now; then nobody needs the answer.
            let _ = send.send(picked);
        });
        self.waiting = Some((purpose, receive));
    }

    /// The answer, once the dialog closes: `Some((purpose, None))` if it was cancelled.
    fn answer(&mut self) -> Option<(Purpose, Option<PathBuf>)> {
        let (purpose, receive) = self.waiting.as_ref()?;
        let answer = match receive.try_recv() {
            Ok(path) => Some((*purpose, path)),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Some((*purpose, None)),
        };
        self.waiting = None;
        answer
    }

    pub(super) fn is_open(&self) -> bool {
        self.waiting.is_some()
    }
}

/// `path`, ending in `.fdaw`.
fn with_project_extension(mut path: PathBuf) -> PathBuf {
    let has_it = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(PROJECT_EXTENSION));
    if !has_it {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".");
        name.push(PROJECT_EXTENSION);
        path.set_file_name(name);
    }
    path
}

impl DawApp {
    /// Acts on a file dialog's answer, once it comes. Runs every frame.
    pub(super) fn poll_files(&mut self, ctx: &egui::Context) {
        if self.files.is_open() {
            // Keep frames coming to notice the answer.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let Some((purpose, picked)) = self.files.answer() else {
            return; // none, or still open
        };
        let Some(path) = picked else {
            // Cancelled. A "Save as" from the "save changes?" question cancels what waited.
            if purpose == Purpose::SaveAs {
                self.after_save = None;
            }
            return;
        };
        match purpose {
            Purpose::Open => self.open_project(path),
            Purpose::SaveAs => {
                self.project_path = Some(with_project_extension(path));
                self.save_project();
                if let Some(after) = self.after_save.take()
                    && !self.project.has_unsaved_changes()
                {
                    self.proceed(after);
                }
            }
            Purpose::ImportAudio => {
                self.audio_path = path.to_string_lossy().into_owned();
                self.add_audio();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_adds_the_extension_once() {
        let add = |p: &str| with_project_extension(PathBuf::from(p));
        assert_eq!(add("/songs/night"), PathBuf::from("/songs/night.fdaw"));
        assert_eq!(add("/songs/night.fdaw"), PathBuf::from("/songs/night.fdaw"));
        assert_eq!(
            add("/songs/night.v2"),
            PathBuf::from("/songs/night.v2.fdaw")
        );
    }
}
