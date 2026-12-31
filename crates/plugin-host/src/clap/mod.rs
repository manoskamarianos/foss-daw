//! CLAP plugins, hosted with the `clack` crates.

mod editor;
mod main_thread;

use crate::{PluginInfo, PluginKind};
use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::gui::{GuiSize, HostGui, HostGuiImpl, PluginGui};
use clack_extensions::state::{HostState, PluginState};
use clack_extensions::timer::{HostTimer, PluginTimer};
use clack_host::events::Match;
use clack_host::events::event_types::{NoteOffEvent, NoteOnEvent};
use clack_host::prelude::*;
use editor::Editor;
use foss_daw_engine::{MAX_BLOCK, Processor};
use main_thread::HostMainThread;
use std::error::Error;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Lists the plugins inside a `.clap` file.
pub(crate) fn list(path: &str) -> Result<Vec<PluginInfo>, Box<dyn Error>> {
    // SAFETY: loading a plugin file runs its code. We only load files the user chose.
    let entry = unsafe { PluginEntry::load(path)? };
    let factory = entry
        .get_plugin_factory()
        .ok_or("this file has no plugin factory")?;

    let plugins = factory
        .plugin_descriptors()
        .map(|descriptor| PluginInfo {
            id: descriptor
                .id()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            name: descriptor
                .name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            kind: PluginKind::from_tags(descriptor.features().filter_map(|f| f.to_str().ok())),
        })
        .collect();
    Ok(plugins)
}

// The host's side of the conversation. Plugins call these to ask the host for things.
//
// They can be called from any thread, including the audio thread, so each one only sets a
// flag. The main thread checks the flags in `ClapHandle::poll`.

#[derive(Default)]
struct HostShared {
    /// The plugin wants `on_main_thread` to be called.
    callback_requested: AtomicBool,
    /// The plugin wants to be deactivated and reactivated.
    restart_requested: AtomicBool,
    /// The size the plugin wants its editor to be, packed into a `u64`. 0 means no request.
    requested_editor_size: AtomicU64,
    /// The plugin's editor closed on its own.
    editor_closed: AtomicBool,
}

impl<'a> SharedHandler<'a> for HostShared {
    fn request_restart(&self) {
        self.restart_requested.store(true, Ordering::Release);
    }

    fn request_process(&self) {
        // We run every slot on every block, so the plugin is always being processed.
    }

    fn request_callback(&self) {
        self.callback_requested.store(true, Ordering::Release);
    }
}

impl HostGuiImpl for HostShared {
    fn resize_hints_changed(&self) {
        // Our editor windows aren't resizable by the user, so hints don't matter yet.
    }

    fn request_resize(&self, new_size: GuiSize) -> Result<(), HostError> {
        self.requested_editor_size
            .store(new_size.pack_to_u64(), Ordering::Release);
        Ok(())
    }

    fn request_show(&self) -> Result<(), HostError> {
        Err(HostError::Message("the host opens editors itself"))
    }

    fn request_hide(&self) -> Result<(), HostError> {
        Err(HostError::Message("the host closes editors itself"))
    }

    fn closed(&self, _was_destroyed: bool) {
        self.editor_closed.store(true, Ordering::Release);
    }
}

struct Host;

impl HostHandlers for Host {
    type Shared<'a> = HostShared;
    type MainThread<'a> = HostMainThread;
    type AudioProcessor<'a> = ();

    /// Tells plugins which extensions the host offers.
    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Self::Shared<'_>) {
        builder
            .register::<HostGui>()
            .register::<HostState>()
            .register::<HostTimer>();
        #[cfg(unix)]
        builder.register::<clack_extensions::posix_fd::HostPosixFd>();
    }
}

/// The channel count of each audio port, for either inputs or outputs.
fn port_channels(instance: &mut PluginInstance<Host>, is_input: bool) -> Vec<usize> {
    let handle = instance.plugin_handle();
    let Some(ports) = handle.get_extension::<PluginAudioPorts>() else {
        // No audio-ports extension: assume no inputs and one stereo output.
        return if is_input { vec![] } else { vec![2] };
    };
    let mut buffer = AudioPortInfoBuffer::new();
    (0..ports.count(&handle, is_input))
        .map(|index| {
            ports
                .get(&handle, index, is_input, &mut buffer)
                .map_or(2, |info| info.channel_count as usize)
        })
        .collect()
}

/// The most note events kept between two `process` calls. Fixed, so queuing notes never allocates.
const MAX_EVENTS: usize = 256;

/// The main-thread half of a loaded plugin.
///
/// CLAP splits a plugin in two: this part must stay on the main thread, while its
/// [`ClapPlugin`] runs on the audio thread. Keep this alive as long as the plugin is used.
pub(crate) struct ClapHandle {
    instance: PluginInstance<Host>,
    /// The plugin's extensions we use, if it has them.
    gui: Option<PluginGui>,
    timer: Option<PluginTimer>,
    state: Option<PluginState>,
    #[cfg(unix)]
    posix_fd: Option<clack_extensions::posix_fd::PluginPosixFd>,
    /// The editor window, while it's open.
    editor: Option<Editor>,
}

impl ClapHandle {
    /// The plugin's current settings (its "state"), as bytes only the plugin understands.
    /// `None` if the plugin has nothing to save.
    pub(crate) fn save_state(&mut self) -> Result<Option<Vec<u8>>, String> {
        let Some(state) = self.state else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        state
            .save(&self.instance.plugin_handle(), &mut bytes)
            .map_err(|e| format!("the plugin couldn't save its settings: {e}"))?;
        self.instance
            .access_handler(|host| host.state_changed.set(false));
        Ok(Some(bytes))
    }

    /// Restores settings that [`ClapHandle::save_state`] returned earlier.
    pub(crate) fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let state = self.state.ok_or("this plugin can't load settings")?;
        state
            .load(&self.instance.plugin_handle(), &mut &bytes[..])
            .map_err(|e| format!("the plugin couldn't load its settings: {e}"))?;
        self.instance
            .access_handler(|host| host.state_changed.set(false));
        Ok(())
    }

    /// Whether the plugin's settings changed since they were last saved or loaded.
    pub(crate) fn state_changed(&self) -> bool {
        self.instance
            .access_handler(|host| host.state_changed.get())
    }

    /// Whether the plugin has an editor at all.
    pub(crate) fn has_editor(&self) -> bool {
        self.gui.is_some()
    }

    pub(crate) fn is_editor_open(&self) -> bool {
        self.editor.is_some()
    }

    /// Opens the plugin's editor in a window titled `title`. Does nothing if it's already open.
    pub(crate) fn open_editor(&mut self, title: &str) -> Result<(), String> {
        if self.editor.is_some() {
            return Ok(());
        }
        let gui = self.gui.ok_or("this plugin has no editor")?;
        self.editor = Some(Editor::open(&mut self.instance, gui, title)?);
        Ok(())
    }

    pub(crate) fn close_editor(&mut self) {
        if let Some(editor) = self.editor.take() {
            editor.close(&mut self.instance);
        }
    }

    /// Answers the plugin's requests, and keeps its editor running.
    /// Call it regularly on the main thread: every UI frame, and often while an editor is open.
    pub(crate) fn poll(&mut self) {
        self.answer_requests();
        self.run_timers();
        #[cfg(unix)]
        self.run_fds();
        self.poll_editor();
    }

    fn run_timers(&mut self) {
        let Some(timer) = self.timer else { return };
        // Collect first, then call: the plugin may add or remove timers while it handles one.
        let due = self.instance.access_handler(|host| host.due_timers());
        let plugin = self.instance.plugin_handle();
        for id in due {
            timer.on_timer(&plugin, id);
        }
    }

    #[cfg(unix)]
    fn run_fds(&mut self) {
        let Some(posix_fd) = self.posix_fd else {
            return;
        };
        let ready = self.instance.access_handler(|host| host.ready_fds());
        let plugin = self.instance.plugin_handle();
        for (fd, flags) in ready {
            posix_fd.on_fd(&plugin, fd, flags);
        }
    }

    fn poll_editor(&mut self) {
        let (closed, size) = self.instance.access_shared_handler(|shared| {
            (
                shared.editor_closed.swap(false, Ordering::AcqRel),
                shared.requested_editor_size.swap(0, Ordering::AcqRel),
            )
        });
        let Some(editor) = &self.editor else { return };
        if closed || editor.close_requested() {
            self.close_editor();
        } else if size != 0 {
            editor.resize(&mut self.instance, GuiSize::unpack_from_u64(size));
        }
    }

    fn answer_requests(&mut self) {
        let (callback, restart) = self.instance.access_shared_handler(|shared| {
            (
                shared.callback_requested.swap(false, Ordering::AcqRel),
                shared.restart_requested.swap(false, Ordering::AcqRel),
            )
        });
        if callback {
            self.instance.call_on_main_thread_callback();
        }
        if restart {
            // Restarting means deactivating and reactivating the plugin. Not supported yet.
            eprintln!("a plugin asked to be restarted; this isn't supported yet");
        }
    }
}

/// The audio-thread half of a loaded plugin: a CLAP plugin the engine can run as a [`Processor`].
pub(crate) struct ClapPlugin {
    processor: PluginAudioProcessor<Host>,
    /// Our audio buffers: one Vec per channel, one group of channels per port.
    inputs: Vec<Vec<Vec<f32>>>,
    outputs: Vec<Vec<Vec<f32>>>,
    input_ports: AudioPorts,
    output_ports: AudioPorts,
    /// Notes waiting to be sent with the next `process` call.
    events: EventBuffer,
    /// Events the plugin sends back. Ignored for now.
    output_events: EventBuffer,
}

/// Loads a plugin and prepares it to run as a processor.
///
/// Runs on the main thread: loading, creating and activating a plugin all allocate.
pub(crate) fn load(
    path: &str,
    plugin_id: &str,
    sample_rate: f64,
) -> Result<(ClapHandle, ClapPlugin), Box<dyn Error>> {
    // 1. Load the file and create an instance of the plugin.
    // SAFETY: loading a plugin file runs its code. We only load files the user chose.
    let entry = unsafe { PluginEntry::load(path)? };
    let host_info = HostInfo::new(
        "foss-daw",
        "foss-daw",
        "https://github.com/manoskamarianos/foss-daw",
        env!("CARGO_PKG_VERSION"),
    )?;
    let id = CString::new(plugin_id)?;
    let mut instance = PluginInstance::<Host>::new(
        |_| HostShared::default(),
        |_| HostMainThread::default(),
        &entry,
        &id,
        &host_info,
    )?;

    // 2. Ask the plugin which audio ports it has.
    let input_channels = port_channels(&mut instance, true);
    let output_channels = port_channels(&mut instance, false);
    if output_channels.is_empty() {
        return Err("the plugin has no audio outputs".into());
    }

    // 3. Activate it for blocks of up to MAX_BLOCK frames, the most the engine ever asks for.
    let configuration = PluginAudioConfiguration {
        sample_rate,
        min_frames_count: 1,
        max_frames_count: MAX_BLOCK as u32,
    };
    let processor = instance.activate(|_, _| (), configuration)?;

    // 4. Allocate every buffer now, so processing never has to.
    let buffers = |channels: &[usize]| -> Vec<Vec<Vec<f32>>> {
        channels
            .iter()
            .map(|&count| vec![vec![0.0; MAX_BLOCK]; count])
            .collect()
    };
    let plugin = ClapPlugin {
        processor: processor.into(),
        inputs: buffers(&input_channels),
        outputs: buffers(&output_channels),
        input_ports: AudioPorts::with_capacity(input_channels.iter().sum(), input_channels.len()),
        output_ports: AudioPorts::with_capacity(
            output_channels.iter().sum(),
            output_channels.len(),
        ),
        events: EventBuffer::with_capacity(MAX_EVENTS),
        output_events: EventBuffer::with_capacity(MAX_EVENTS),
    };
    // 5. Look up the extensions we use, before the instance moves into the handle.
    let handle = instance.plugin_handle();
    let gui = handle.get_extension::<PluginGui>();
    let timer = handle.get_extension::<PluginTimer>();
    let state = handle.get_extension::<PluginState>();
    #[cfg(unix)]
    let posix_fd = handle.get_extension();
    let handle = ClapHandle {
        instance,
        gui,
        timer,
        state,
        #[cfg(unix)]
        posix_fd,
        editor: None,
    };
    Ok((handle, plugin))
}

/// A CLAP note address: port 0, channel 0, the given key, any note ID.
fn note_address(note: u8) -> Pckn {
    Pckn::new(0u16, 0u16, note as u16, Match::All)
}

impl Processor for ClapPlugin {
    fn note_on(&mut self, note: u8, velocity: f32) {
        if (self.events.len() as usize) < MAX_EVENTS {
            self.events
                .push(&NoteOnEvent::new(0, note_address(note), velocity as f64));
        }
    }

    fn note_off(&mut self, note: u8) {
        if (self.events.len() as usize) < MAX_EVENTS {
            self.events
                .push(&NoteOffEvent::new(0, note_address(note), 0.0));
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len();

        // CLAP wants processing started on the audio thread, so do it on the first call.
        let started = if self.processor.is_started() {
            self.processor.as_started_mut()
        } else {
            self.processor.start_processing()
        };
        let Ok(processor) = started else {
            // Leave the audio as it came in: silence for an instrument, unchanged for an effect.
            self.events.clear();
            return;
        };

        // In place: the audio so far goes in as the plugin's main input (silence for an
        // instrument). Any other input ports stay silent.
        if let Some(main_input) = self.inputs.first_mut() {
            if let Some(channel) = main_input.get_mut(0) {
                channel[..frames].copy_from_slice(left);
            }
            if let Some(channel) = main_input.get_mut(1) {
                channel[..frames].copy_from_slice(right);
            }
        }

        let input_audio = self
            .input_ports
            .with_input_buffers(self.inputs.iter_mut().map(|port| {
                AudioPortBuffer {
                    latency: 0,
                    channels: AudioPortBufferType::f32_input_only(
                        port.iter_mut()
                            .map(|channel| InputChannel::variable(&mut channel[..frames])),
                    ),
                }
            }));
        let mut output_audio = self
            .output_ports
            .with_output_buffers(self.outputs.iter_mut().map(|port| AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_output_only(
                    port.iter_mut().map(|channel| &mut channel[..frames]),
                ),
            }));

        let result = processor.process(
            &input_audio,
            &mut output_audio,
            &self.events.as_input(),
            &mut self.output_events.as_output(),
            None,
            None,
        );
        self.events.clear();
        self.output_events.clear();

        if result.is_err() {
            return; // leave the audio as it came in
        }

        // Copy the main output port (the first one) into the engine's buffers.
        let main = &self.outputs[0];
        let plugin_left = &main[0][..frames];
        let plugin_right = &main.get(1).unwrap_or(&main[0])[..frames];
        left.copy_from_slice(plugin_left);
        right.copy_from_slice(plugin_right);
    }
}

impl Drop for ClapHandle {
    fn drop(&mut self) {
        // The editor must be destroyed while the plugin still exists.
        self.close_editor();
    }
}
