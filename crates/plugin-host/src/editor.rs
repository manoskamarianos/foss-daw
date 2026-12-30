//! Plugin editor windows.
//!
//! The CLAP side (create, size, attach, show, destroy) is the same on every OS. Only the
//! empty window the plugin draws into is OS-specific, and lives in its own module.

use crate::Host;
use clack_extensions::gui::{GuiConfiguration, GuiSize, PluginGui};
use clack_host::prelude::*;

#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
use x11 as native;

#[cfg(not(target_os = "linux"))]
mod unsupported;
#[cfg(not(target_os = "linux"))]
use unsupported as native;

/// Used when the plugin doesn't say how big its editor is.
const DEFAULT_SIZE: GuiSize = GuiSize {
    width: 800,
    height: 600,
};

/// An open plugin editor: the plugin's GUI, inside our window.
pub(crate) struct Editor {
    gui: PluginGui,
    window: native::NativeWindow,
}

impl Editor {
    /// Opens the plugin's editor in a new window titled `title`.
    pub(crate) fn open(
        instance: &mut PluginInstance<Host>,
        gui: PluginGui,
        title: &str,
    ) -> Result<Self, String> {
        let plugin = instance.plugin_handle();

        // We give the plugin a window to draw into ("embedded"), rather than letting it
        // open its own ("floating"). Embedding is what most plugins support.
        let configuration = GuiConfiguration {
            api_type: native::API,
            is_floating: false,
        };
        if !gui.is_api_supported(&plugin, configuration) {
            return Err("this plugin can't show its editor in our kind of window".into());
        }
        gui.create(&plugin, configuration)
            .map_err(|e| format!("the plugin couldn't create its editor: {e}"))?;

        // From here on, any failure must destroy the plugin's editor again.
        let size = gui.get_size(&plugin).unwrap_or(DEFAULT_SIZE);
        let window = match native::NativeWindow::new(title, size.width, size.height) {
            Ok(window) => window,
            Err(e) => {
                gui.destroy(&plugin);
                return Err(format!("couldn't open a window: {e}"));
            }
        };
        // SAFETY: `window` lives in the returned `Editor`, and `close` destroys the plugin's
        // editor before the window. So the window outlives the plugin's use of it.
        let attached = unsafe { gui.set_parent(&plugin, window.clap_window()) };
        if attached.is_err() || gui.show(&plugin).is_err() {
            gui.destroy(&plugin);
            return Err("the plugin couldn't show its editor".into());
        }
        Ok(Self { gui, window })
    }

    /// Whether the user clicked the window's close button.
    pub(crate) fn close_requested(&self) -> bool {
        self.window.close_requested()
    }

    /// Resizes the window to a size the plugin asked for.
    pub(crate) fn resize(&self, instance: &mut PluginInstance<Host>, size: GuiSize) {
        let plugin = instance.plugin_handle();
        if self.window.resize(size.width, size.height).is_ok() {
            let _ = self.gui.set_size(&plugin, size);
        }
    }

    /// Closes the editor. The plugin's editor goes first, then our window.
    pub(crate) fn close(self, instance: &mut PluginInstance<Host>) {
        let plugin = instance.plugin_handle();
        let _ = self.gui.hide(&plugin);
        self.gui.destroy(&plugin);
        drop(self.window);
    }
}
