//! An empty X11 window for a plugin to draw its editor into. Linux only.
//!
//! This uses its own connection to the X server, separate from the app's main window.
//! The plugin opens yet another connection and puts its own window inside ours.

use clack_extensions::gui::{GuiApiType, Window};
use std::error::Error;
use x11rb::connection::Connection;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// The windowing system plugins must support to show their editor in this window.
pub const API: GuiApiType<'static> = GuiApiType::X11;

pub struct NativeWindow {
    connection: RustConnection,
    window: u32,
    /// The message the window manager sends when the user clicks the close button.
    delete_message: u32,
}

impl NativeWindow {
    /// Creates and shows an empty window of the given size, in pixels.
    pub fn new(title: &str, width: u32, height: u32) -> Result<Self, Box<dyn Error>> {
        let (connection, screen_number) = x11rb::connect(None)?;
        let screen = &connection.setup().roots[screen_number];
        let window = connection.generate_id()?;

        connection.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            screen.root,
            0,
            0,
            width as u16,
            height as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new()
                .background_pixel(screen.black_pixel)
                .event_mask(EventMask::STRUCTURE_NOTIFY),
        )?;

        // The title bar text.
        connection.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        )?;

        // Ask the window manager to tell us when the close button is clicked,
        // instead of killing our connection.
        let protocols = connection
            .intern_atom(false, b"WM_PROTOCOLS")?
            .reply()?
            .atom;
        let delete_message = connection
            .intern_atom(false, b"WM_DELETE_WINDOW")?
            .reply()?
            .atom;
        connection.change_property32(
            PropMode::REPLACE,
            window,
            protocols,
            AtomEnum::ATOM,
            &[delete_message],
        )?;

        let native = Self {
            connection,
            window,
            delete_message,
        };
        native.set_fixed_size(width, height)?;
        native.connection.map_window(window)?;

        // Wait until the X server has done all of the above, so the window exists
        // before the plugin (on its own connection) tries to use it.
        native.connection.get_input_focus()?.reply()?;
        Ok(native)
    }

    /// The window, in the form CLAP's `set_parent` wants.
    pub fn clap_window(&self) -> Window<'static, 'static> {
        Window::from_x11_handle(self.window.into())
    }

    /// Resizes the window, e.g. when the plugin asks for a different size.
    pub fn resize(&self, width: u32, height: u32) -> Result<(), Box<dyn Error>> {
        self.set_fixed_size(width, height)?;
        self.connection.configure_window(
            self.window,
            &ConfigureWindowAux::new().width(width).height(height),
        )?;
        self.connection.flush()?;
        Ok(())
    }

    /// Whether the user clicked the window's close button since the last check.
    pub fn close_requested(&self) -> bool {
        let mut requested = false;
        while let Ok(Some(event)) = self.connection.poll_for_event() {
            if let Event::ClientMessage(message) = event
                && message.data.as_data32()[0] == self.delete_message
            {
                requested = true;
            }
        }
        requested
    }

    /// Stops the user from resizing the window: the plugin decides its size.
    fn set_fixed_size(&self, width: u32, height: u32) -> Result<(), Box<dyn Error>> {
        let size = (width as i32, height as i32);
        let hints = WmSizeHints {
            min_size: Some(size),
            max_size: Some(size),
            ..WmSizeHints::default()
        };
        hints.set_normal_hints(&self.connection, self.window)?;
        Ok(())
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        let _ = self.connection.destroy_window(self.window);
        let _ = self.connection.flush();
    }
}
