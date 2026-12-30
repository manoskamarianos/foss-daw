//! VST3 plugin editors: the plugin's view, inside one of our windows.
//!
//! On Linux the plugin also needs a run loop from us: timers and file watching, just like
//! CLAP's `timer` and `posix-fd`. It asks the frame we give it for one.

use crate::window::{NativeHandle, NativeWindow};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::time::{Duration, Instant};
use vst3::Steinberg::Linux::{
    FileDescriptor, IEventHandler, IEventHandlerTrait, IRunLoop, IRunLoopTrait, ITimerHandler,
    ITimerHandlerTrait, TimerInterval,
};
use vst3::Steinberg::Vst::{IEditController, IEditControllerTrait, ViewType};
use vst3::Steinberg::{
    FIDString, IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewTrait, ViewRect, kInvalidArgument,
    kResultFalse, kResultOk, tresult,
};
use vst3::{Class, ComPtr, ComRef, ComWrapper};

/// Used when the plugin doesn't say how big its editor is.
const DEFAULT_SIZE: (u32, u32) = (800, 600);
/// We run timers from the UI's frames, so ticking faster than ~60 Hz isn't possible anyway.
const MIN_TIMER_PERIOD: Duration = Duration::from_millis(15);

/// The windowing system our editor windows use on this OS, in VST3's terms.
fn platform_type() -> Option<FIDString> {
    #[cfg(target_os = "linux")]
    return Some(vst3::Steinberg::kPlatformTypeX11EmbedWindowID);
    #[cfg(not(target_os = "linux"))]
    return None;
}

/// Our window, in the form VST3's `attached` wants.
fn parent_pointer(handle: NativeHandle) -> *mut c_void {
    match handle {
        #[cfg(target_os = "linux")]
        NativeHandle::X11(id) => id as usize as *mut c_void,
    }
}

/// An open VST3 editor.
pub(crate) struct Editor {
    view: ComPtr<IPlugView>,
    frame: ComWrapper<Frame>,
    window: NativeWindow,
}

impl Editor {
    pub(crate) fn open(controller: &ComPtr<IEditController>, title: &str) -> Result<Self, String> {
        let platform = platform_type().ok_or("plugin editors aren't supported on this OS yet")?;

        // SAFETY: the controller is initialized; `createView` hands us one reference.
        let view = unsafe { ComPtr::from_raw(controller.createView(ViewType::kEditor)) }
            .ok_or("this plugin has no editor")?;
        // SAFETY: `platform` is one of VST3's platform type strings.
        if unsafe { view.isPlatformTypeSupported(platform) } != kResultOk {
            return Err("this plugin can't show its editor in our kind of window".into());
        }

        // The frame must be set before `attached`: that's when the plugin asks it for a run loop.
        let frame = ComWrapper::new(Frame::default());
        let frame_pointer = frame
            .as_com_ref::<IPlugFrame>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr());
        // SAFETY: the frame outlives the view's use of it: `close` clears it first.
        unsafe { view.setFrame(frame_pointer) };

        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `rect` is a valid place to write the size.
        let (width, height) = if unsafe { view.getSize(&mut rect) } == kResultOk {
            size_of_rect(&rect).unwrap_or(DEFAULT_SIZE)
        } else {
            DEFAULT_SIZE
        };

        let window = match NativeWindow::new(title, width, height) {
            Ok(window) => window,
            Err(e) => {
                // SAFETY: undoing `setFrame` above.
                unsafe { view.setFrame(std::ptr::null_mut()) };
                return Err(format!("couldn't open a window: {e}"));
            }
        };
        // SAFETY: the window lives in the returned `Editor`, and `close` calls `removed`
        // before the window is destroyed.
        if unsafe { view.attached(parent_pointer(window.handle()), platform) } != kResultOk {
            // SAFETY: undoing `setFrame` above.
            unsafe { view.setFrame(std::ptr::null_mut()) };
            return Err("the plugin couldn't show its editor".into());
        }
        Ok(Self {
            view,
            frame,
            window,
        })
    }

    /// Keeps the editor running: timers, input, and resize requests.
    /// Returns `false` once the user has closed the window.
    pub(crate) fn poll(&mut self) -> bool {
        self.frame.run_timers();
        #[cfg(unix)]
        self.frame.run_fds();

        if let Some(mut rect) = self.frame.requested_size.take()
            && let Some((width, height)) = size_of_rect(&rect)
            && self.window.resize(width, height).is_ok()
        {
            // SAFETY: the view is attached, and `rect` is a valid size.
            unsafe { self.view.onSize(&mut rect) };
        }
        !self.window.close_requested()
    }

    /// Closes the editor. The plugin's view goes first, then our window.
    pub(crate) fn close(self) {
        // SAFETY: the view is attached to our window, which still exists.
        unsafe {
            self.view.removed();
            self.view.setFrame(std::ptr::null_mut());
        }
        drop(self.view);
        drop(self.frame);
        drop(self.window);
    }
}

/// The width and height of a VST3 rectangle, if it isn't empty.
fn size_of_rect(rect: &ViewRect) -> Option<(u32, u32)> {
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    (width > 0 && height > 0).then_some((width as u32, height as u32))
}

struct Timer {
    handler: ComPtr<ITimerHandler>,
    period: Duration,
    next: Instant,
}

/// What we give the plugin's view: a way to ask for a new size, and (on Linux) a run loop.
///
/// The plugin calls these on the main thread only, so plain `Cell`s are enough.
#[derive(Default)]
struct Frame {
    requested_size: Cell<Option<ViewRect>>,
    timers: RefCell<Vec<Timer>>,
    fds: RefCell<Vec<(ComPtr<IEventHandler>, FileDescriptor)>>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame, IRunLoop);
}

impl Frame {
    fn run_timers(&self) {
        let now = Instant::now();
        // Collect first, then call: the plugin may add or remove timers from inside one.
        let due: Vec<ComPtr<ITimerHandler>> = self
            .timers
            .borrow_mut()
            .iter_mut()
            .filter(|timer| timer.next <= now)
            .map(|timer| {
                timer.next = now + timer.period;
                timer.handler.clone()
            })
            .collect();
        for handler in due {
            // SAFETY: the plugin registered this handler and hasn't unregistered it.
            unsafe { handler.onTimer() };
        }
    }

    #[cfg(unix)]
    fn run_fds(&self) {
        let mut polls: Vec<libc::pollfd> = self
            .fds
            .borrow()
            .iter()
            .map(|&(_, fd)| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        if polls.is_empty() {
            return;
        }
        // SAFETY: `polls` is a valid array of `polls.len()` pollfd structs.
        // A timeout of 0 means this returns immediately and never blocks the UI.
        let ready = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, 0) };
        if ready <= 0 {
            return;
        }
        let ready: Vec<(ComPtr<IEventHandler>, FileDescriptor)> = polls
            .iter()
            .filter(|p| p.revents != 0)
            .filter_map(|p| {
                let fds = self.fds.borrow();
                let (handler, _) = fds.iter().find(|(_, fd)| *fd == p.fd)?;
                Some((handler.clone(), p.fd))
            })
            .collect();
        for (handler, fd) in ready {
            // SAFETY: the plugin registered this handler for this file and hasn't removed it.
            unsafe { handler.onFDIsSet(fd) };
        }
    }
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, _view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        if new_size.is_null() {
            return kInvalidArgument;
        }
        // Done on the next poll, outside the plugin's call.
        // SAFETY: checked for null; the plugin passes a valid rectangle.
        self.requested_size.set(Some(unsafe { *new_size }));
        kResultOk
    }
}

/// A reference of our own to a handler the plugin passed in.
unsafe fn own<I: vst3::Interface>(pointer: *mut I) -> Option<ComPtr<I>> {
    // SAFETY: the plugin passes a valid object or null. `to_com_ptr` adds a reference.
    unsafe { ComRef::from_raw(pointer) }.map(|r| r.to_com_ptr())
}

impl IRunLoopTrait for Frame {
    unsafe fn registerEventHandler(
        &self,
        handler: *mut IEventHandler,
        fd: FileDescriptor,
    ) -> tresult {
        // SAFETY: the plugin passes a valid handler or null.
        let Some(handler) = (unsafe { own(handler) }) else {
            return kInvalidArgument;
        };
        self.fds.borrow_mut().push((handler, fd));
        kResultOk
    }

    unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
        let mut fds = self.fds.borrow_mut();
        let before = fds.len();
        fds.retain(|(h, _)| h.as_ptr() != handler);
        if fds.len() < before {
            kResultOk
        } else {
            kResultFalse
        }
    }

    unsafe fn registerTimer(
        &self,
        handler: *mut ITimerHandler,
        milliseconds: TimerInterval,
    ) -> tresult {
        // SAFETY: the plugin passes a valid handler or null.
        let Some(handler) = (unsafe { own(handler) }) else {
            return kInvalidArgument;
        };
        let period = Duration::from_millis(milliseconds).max(MIN_TIMER_PERIOD);
        self.timers.borrow_mut().push(Timer {
            handler,
            period,
            next: Instant::now() + period,
        });
        kResultOk
    }

    unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
        let mut timers = self.timers.borrow_mut();
        let before = timers.len();
        timers.retain(|t| t.handler.as_ptr() != handler);
        if timers.len() < before {
            kResultOk
        } else {
            kResultFalse
        }
    }
}
