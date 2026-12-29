//! Plugin hosting. Everything CLAP-specific lives here.

use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_host::events::Match;
use clack_host::events::event_types::{NoteOffEvent, NoteOnEvent};
use clack_host::prelude::*;
use foss_daw_engine::{MAX_BLOCK, Processor};
use std::error::Error;
use std::ffi::CString;

/// Basic information about one plugin inside a plugin file.
pub struct PluginInfo {
    pub id: String,
    pub name: String,
}

/// Lists the plugins inside a `.clap` file.
pub fn list_plugins(path: &str) -> Result<Vec<PluginInfo>, Box<dyn Error>> {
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
        })
        .collect();
    Ok(plugins)
}

// The host's side of the conversation. Plugins can call these to ask the host for things.
// For this first test we ignore every request.

struct HostShared;

impl<'a> SharedHandler<'a> for HostShared {
    fn request_restart(&self) {}
    fn request_process(&self) {}
    fn request_callback(&self) {}
}

struct Host;

impl HostHandlers for Host {
    type Shared<'a> = HostShared;
    type MainThread<'a> = ();
    type AudioProcessor<'a> = ();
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
pub struct PluginHandle {
    _instance: PluginInstance<Host>,
}

/// The audio-thread half of a loaded plugin: a CLAP plugin the engine can run as a [`Processor`].
pub struct ClapPlugin {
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
pub fn load_plugin(
    path: &str,
    plugin_id: &str,
    sample_rate: f64,
) -> Result<(PluginHandle, ClapPlugin), Box<dyn Error>> {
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
    let mut instance =
        PluginInstance::<Host>::new(|_| HostShared, |_| (), &entry, &id, &host_info)?;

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
    Ok((
        PluginHandle {
            _instance: instance,
        },
        plugin,
    ))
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
