//! Main-thread services the host offers plugins: timers, and (on Unix) watching files.
//!
//! Plugins with an editor need these to stay responsive: timers to repaint, and file
//! watching to hear about mouse and keyboard input from the windowing system.
//!
//! The plugin only registers things here. `PluginHandle::poll` does the actual work.

use clack_extensions::state::HostStateImpl;
use clack_extensions::timer::{HostTimerImpl, TimerId};
use clack_host::prelude::*;
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

/// We run timers from the UI's frames, so ticking faster than ~60 Hz isn't possible anyway.
const MIN_TIMER_PERIOD: Duration = Duration::from_millis(15);

struct Timer {
    id: TimerId,
    period: Duration,
    next: Instant,
}

/// The host's main-thread state for one plugin.
///
/// The plugin calls into this through `&self`, so the lists live in `RefCell`s.
#[derive(Default)]
pub(crate) struct HostMainThread {
    timers: RefCell<Vec<Timer>>,
    next_timer_id: Cell<u32>,
    /// The plugin's settings changed since we last asked (CLAP's `mark_dirty`).
    pub(crate) state_changed: Cell<bool>,
    #[cfg(unix)]
    fds: RefCell<
        Vec<(
            std::os::unix::io::RawFd,
            clack_extensions::posix_fd::FdFlags,
        )>,
    >,
}

impl<'a> MainThreadHandler<'a> for HostMainThread {}

impl HostMainThread {
    /// The timers that are due now. Each one's next tick is scheduled as it's returned.
    pub(crate) fn due_timers(&self) -> Vec<TimerId> {
        let now = Instant::now();
        self.timers
            .borrow_mut()
            .iter_mut()
            .filter(|timer| timer.next <= now)
            .map(|timer| {
                timer.next = now + timer.period;
                timer.id
            })
            .collect()
    }
}

impl HostStateImpl for HostMainThread {
    fn mark_dirty(&self) {
        self.state_changed.set(true);
    }
}

impl HostTimerImpl for HostMainThread {
    fn register_timer(&self, period_ms: u32) -> Result<TimerId, HostError> {
        let id = TimerId(self.next_timer_id.get());
        self.next_timer_id.set(id.0 + 1);
        let period = Duration::from_millis(period_ms.into()).max(MIN_TIMER_PERIOD);
        self.timers.borrow_mut().push(Timer {
            id,
            period,
            next: Instant::now() + period,
        });
        Ok(id)
    }

    fn unregister_timer(&self, timer_id: TimerId) -> Result<(), HostError> {
        let mut timers = self.timers.borrow_mut();
        let before = timers.len();
        timers.retain(|timer| timer.id != timer_id);
        if timers.len() < before {
            Ok(())
        } else {
            Err(HostError::Message("unknown timer"))
        }
    }
}

#[cfg(unix)]
pub(crate) mod fd {
    use super::HostMainThread;
    use clack_extensions::posix_fd::{FdFlags, HostPosixFdImpl};
    use clack_host::prelude::HostError;
    use std::os::unix::io::RawFd;

    impl HostPosixFdImpl for HostMainThread {
        fn register_fd(&self, fd: RawFd, flags: FdFlags) -> Result<(), HostError> {
            let mut fds = self.fds.borrow_mut();
            if fds.iter().any(|&(f, _)| f == fd) {
                return Err(HostError::Message("file descriptor already registered"));
            }
            fds.push((fd, flags));
            Ok(())
        }

        fn modify_fd(&self, fd: RawFd, flags: FdFlags) -> Result<(), HostError> {
            let mut fds = self.fds.borrow_mut();
            let entry = fds
                .iter_mut()
                .find(|(f, _)| *f == fd)
                .ok_or(HostError::Message("unknown file descriptor"))?;
            entry.1 = flags;
            Ok(())
        }

        fn unregister_fd(&self, fd: RawFd) -> Result<(), HostError> {
            let mut fds = self.fds.borrow_mut();
            let before = fds.len();
            fds.retain(|&(f, _)| f != fd);
            if fds.len() < before {
                Ok(())
            } else {
                Err(HostError::Message("unknown file descriptor"))
            }
        }
    }

    impl HostMainThread {
        /// Checks every watched file without waiting, and returns the ones with something to report.
        pub(crate) fn ready_fds(&self) -> Vec<(RawFd, FdFlags)> {
            let mut polls: Vec<libc::pollfd> = self
                .fds
                .borrow()
                .iter()
                .map(|&(fd, flags)| libc::pollfd {
                    fd,
                    events: poll_events(flags),
                    revents: 0,
                })
                .collect();
            if polls.is_empty() {
                return Vec::new();
            }

            // SAFETY: `polls` is a valid array of `polls.len()` pollfd structs.
            // A timeout of 0 means this returns immediately and never blocks the UI.
            let ready = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, 0) };
            if ready <= 0 {
                return Vec::new();
            }
            polls
                .iter()
                .filter(|p| p.revents != 0)
                .map(|p| (p.fd, fd_flags(p.revents)))
                .collect()
        }
    }

    /// CLAP's flags to `poll`'s.
    fn poll_events(flags: FdFlags) -> libc::c_short {
        let mut events = 0;
        if flags.contains(FdFlags::READ) {
            events |= libc::POLLIN;
        }
        if flags.contains(FdFlags::WRITE) {
            events |= libc::POLLOUT;
        }
        if flags.contains(FdFlags::ERROR) {
            events |= libc::POLLERR;
        }
        events
    }

    /// `poll`'s results to CLAP's flags.
    fn fd_flags(revents: libc::c_short) -> FdFlags {
        let mut flags = FdFlags::empty();
        if revents & libc::POLLIN != 0 {
            flags |= FdFlags::READ;
        }
        if revents & libc::POLLOUT != 0 {
            flags |= FdFlags::WRITE;
        }
        if revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            flags |= FdFlags::ERROR;
        }
        flags
    }
}
