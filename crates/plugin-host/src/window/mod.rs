//! Empty native windows for plugin editors to draw into, shared by every plugin format.
//!
//! Only this part is OS-specific. Each plugin format's editor code takes the window's
//! [`NativeHandle`] and hands it to the plugin in that format's own way.

#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
pub(crate) use x11::NativeWindow;

#[cfg(not(target_os = "linux"))]
mod unsupported;
#[cfg(not(target_os = "linux"))]
pub(crate) use unsupported::NativeWindow;

/// What identifies a native window to a plugin.
#[derive(Clone, Copy)]
pub(crate) enum NativeHandle {
    /// An X11 window ID (Linux).
    #[cfg(target_os = "linux")]
    X11(u32),
}
