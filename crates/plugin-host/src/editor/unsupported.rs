//! Stand-in for the OSes where editor windows aren't written yet (Windows and macOS).
//! Everything builds; opening an editor just reports that it isn't supported.

use clack_extensions::gui::{GuiApiType, Window};
use std::convert::Infallible;
use std::error::Error;

pub const API: GuiApiType<'static> = if cfg!(target_os = "windows") {
    GuiApiType::WIN32
} else {
    GuiApiType::COCOA
};

/// Can never be created: `Infallible` has no values.
pub struct NativeWindow(Infallible);

impl NativeWindow {
    pub fn new(_title: &str, _width: u32, _height: u32) -> Result<Self, Box<dyn Error>> {
        Err("plugin editors aren't supported on this OS yet".into())
    }

    pub fn clap_window(&self) -> Window<'static, 'static> {
        match self.0 {}
    }

    pub fn resize(&self, _width: u32, _height: u32) -> Result<(), Box<dyn Error>> {
        match self.0 {}
    }

    pub fn close_requested(&self) -> bool {
        match self.0 {}
    }
}
