//! VST3 plugins, hosted with the raw `vst3` bindings.
//!
//! A VST3 plugin usually comes in two halves: the *component* (the audio part) and the
//! *controller* (parameters and the editor). Some plugins are both in one object; others,
//! including every JUCE plugin, are two objects we create and connect to each other.

mod editor;
mod host;
mod module;
mod processor;

use crate::{PluginInfo, PluginKind};
use editor::Editor;
use foss_daw_engine::MAX_BLOCK;
use host::{ComponentHandler, HostApplication, MemoryStream};
use module::Module;
use processor::Vst3Plugin;
use std::error::Error;
use std::ffi::{CStr, c_char, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use vst3::Steinberg::Vst::BusDirections_::{kInput, kOutput};
use vst3::Steinberg::Vst::MediaTypes_::{kAudio, kEvent};
use vst3::Steinberg::Vst::ProcessModes_::kRealtime;
use vst3::Steinberg::Vst::RestartFlags_::{kIoChanged, kLatencyChanged, kReloadComponent};
use vst3::Steinberg::Vst::SpeakerArr::kStereo;
use vst3::Steinberg::Vst::SymbolicSampleSizes_::kSample32;
use vst3::Steinberg::Vst::{
    BusInfo, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler, IComponentTrait,
    IConnectionPoint, IConnectionPointTrait, IEditController, IEditControllerTrait, ProcessSetup,
    SpeakerArrangement,
};
use vst3::Steinberg::{
    FUnknown, IBStream, IPluginBaseTrait, IPluginFactory2, IPluginFactory2Trait, IPluginFactory3,
    IPluginFactory3Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2, TUID, kResultOk,
};
use vst3::{ComPtr, ComWrapper, Interface};

/// The category of classes that are plugins (rather than, say, their controllers).
const AUDIO_MODULE_CLASS: &CStr = c"Audio Module Class";
/// How many parameter edits can wait for the audio thread.
const MAX_PENDING_EDITS: usize = 1024;

/// A class ID as text: 32 hex digits, the way VST3 tools usually print them.
fn id_to_string(cid: &TUID) -> String {
    cid.iter()
        .map(|&byte| format!("{:02X}", byte as u8))
        .collect()
}

fn id_from_string(text: &str) -> Result<TUID, String> {
    let bad = || format!("\"{text}\" isn't a VST3 class ID");
    if text.len() != 32 || !text.is_ascii() {
        return Err(bad());
    }
    let mut cid: TUID = [0; 16];
    for (i, byte) in cid.iter_mut().enumerate() {
        let hex = &text[i * 2..i * 2 + 2];
        *byte = u8::from_str_radix(hex, 16).map_err(|_| bad())? as c_char;
    }
    Ok(cid)
}

/// A fixed-size C string from a VST3 struct, as Rust text.
fn text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Whether a class is an instrument or an effect, from its sub-categories (like
/// "Instrument|Synth" or "Fx|Delay"). Those need the newer factory interface; without
/// it, the plugin doesn't say.
fn kind_of(factory: &ComPtr<vst3::Steinberg::IPluginFactory>, index: i32) -> PluginKind {
    let Some(factory2) = factory.cast::<IPluginFactory2>() else {
        return PluginKind::Unknown;
    };
    // SAFETY: an all-zero `PClassInfo2` is valid (it's plain numbers and characters).
    let mut info: PClassInfo2 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a valid place to write the class info.
    if unsafe { factory2.getClassInfo2(index, &mut info) } != kResultOk {
        return PluginKind::Unknown;
    }
    PluginKind::from_tags(text(&info.subCategories).split('|'))
}

/// Lists the plugins inside a `.vst3` bundle.
pub(crate) fn list(path: &str) -> Result<Vec<PluginInfo>, Box<dyn Error>> {
    let module = Module::open(path)?;
    let factory = module.factory();
    let mut plugins = Vec::new();
    // SAFETY: the factory is valid while `module` lives.
    for index in 0..unsafe { factory.countClasses() } {
        // SAFETY: an all-zero `PClassInfo` is valid (it's plain numbers and characters).
        let mut info: PClassInfo = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is a valid place to write the class info.
        if unsafe { factory.getClassInfo(index, &mut info) } != kResultOk {
            continue;
        }
        if text(&info.category) == AUDIO_MODULE_CLASS.to_str().unwrap_or_default() {
            plugins.push(PluginInfo {
                id: id_to_string(&info.cid),
                name: text(&info.name),
                kind: kind_of(factory, index),
            });
        }
    }
    Ok(plugins)
}

/// A created and initialized plugin. Shared by its two halves (handle and processor),
/// and shut down when the last of them is dropped, which is always on the main thread.
pub(crate) struct Instance {
    component: ComPtr<IComponent>,
    controller: Option<ComPtr<IEditController>>,
    /// Whether the controller is a separate object we created (and must shut down).
    separate_controller: bool,
    /// The two halves' connection points, when they're separate objects.
    connection: Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>,
    active: AtomicBool,
    host: ComWrapper<HostApplication>,
    handler: ComWrapper<ComponentHandler>,
    /// The binary. Declared last, so it's unloaded after everything above is released.
    _module: Arc<Module>,
}

// SAFETY: the audio thread only holds an `Arc` to this, to keep the plugin alive; it never
// calls anything through it. All calls here happen on the main thread.
unsafe impl Send for Instance {}
unsafe impl Sync for Instance {}

impl Instance {
    fn host_context(&self) -> *mut FUnknown {
        self.host
            .as_com_ref::<vst3::Steinberg::Vst::IHostApplication>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr() as *mut FUnknown)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the reverse of setting up, on the main thread, with no processing left.
        unsafe {
            if self.active.load(Ordering::Acquire) {
                self.component.setActive(0);
            }
            if let Some((component_point, controller_point)) = &self.connection {
                component_point.disconnect(controller_point.as_ptr());
                controller_point.disconnect(component_point.as_ptr());
            }
            if let Some(controller) = &self.controller {
                controller.setComponentHandler(std::ptr::null_mut());
                if self.separate_controller {
                    controller.terminate();
                }
            }
            self.component.terminate();
        }
    }
}

/// Creates an object of class `cid` from the factory, asking for interface `I`.
unsafe fn create<I: Interface>(module: &Module, cid: &TUID) -> Option<ComPtr<I>> {
    let mut object: *mut c_void = std::ptr::null_mut();
    // SAFETY: valid IDs and a valid place to write the new object.
    let result = unsafe {
        module
            .factory()
            .createInstance(cid.as_ptr(), I::IID.as_ptr() as *const c_char, &mut object)
    };
    if result != kResultOk {
        return None;
    }
    // SAFETY: on success, `object` is a new reference to an `I`.
    unsafe { ComPtr::from_raw(object as *mut I) }
}

/// The channel count of each audio bus in one direction.
unsafe fn bus_channels(component: &ComPtr<IComponent>, direction: i32) -> Vec<usize> {
    // SAFETY: the component is initialized.
    let count = unsafe { component.getBusCount(kAudio as i32, direction) };
    (0..count)
        .map(|index| {
            // SAFETY: an all-zero `BusInfo` is valid, and it's a valid place to write.
            let mut info: BusInfo = unsafe { std::mem::zeroed() };
            let ok = unsafe { component.getBusInfo(kAudio as i32, direction, index, &mut info) };
            if ok == kResultOk {
                info.channelCount.max(0) as usize
            } else {
                0
            }
        })
        .collect()
}

/// Asks for stereo on the main buses, keeping every other bus as the plugin has it.
/// Plugins may refuse; then they keep their own layout, which also works.
unsafe fn request_stereo(processor: &ComPtr<IAudioProcessor>, inputs: usize, outputs: usize) {
    let arrangements = |direction: i32, count: usize| -> Vec<SpeakerArrangement> {
        (0..count)
            .map(|index| {
                if index == 0 {
                    return kStereo;
                }
                let mut arrangement: SpeakerArrangement = 0;
                // SAFETY: the processor is initialized; a valid place to write.
                unsafe { processor.getBusArrangement(direction, index as i32, &mut arrangement) };
                arrangement
            })
            .collect()
    };
    let mut ins = arrangements(kInput as i32, inputs);
    let mut outs = arrangements(kOutput as i32, outputs);
    // SAFETY: both arrays hold one arrangement per bus.
    unsafe {
        processor.setBusArrangements(
            ins.as_mut_ptr(),
            ins.len() as i32,
            outs.as_mut_ptr(),
            outs.len() as i32,
        )
    };
}

/// Loads a VST3 plugin and prepares it to run.
pub(crate) fn load(
    path: &str,
    plugin_id: &str,
    sample_rate: f64,
) -> Result<(Vst3Handle, Vst3Plugin), Box<dyn Error>> {
    let cid = id_from_string(plugin_id)?;
    let module = Arc::new(Module::open(path)?);
    let host = ComWrapper::new(HostApplication);
    let (edits_tx, edits_rx) = rtrb::RingBuffer::new(MAX_PENDING_EDITS);
    let handler = ComWrapper::new(ComponentHandler::new(edits_tx));

    // 1. Create the component, the audio half.
    let host_context = host
        .as_com_ref::<vst3::Steinberg::Vst::IHostApplication>()
        .map_or(std::ptr::null_mut(), |r| r.as_ptr() as *mut FUnknown);
    if let Some(factory3) = module.factory().cast::<IPluginFactory3>() {
        // SAFETY: the host object lives as long as the plugin (it's in `Instance`).
        unsafe { factory3.setHostContext(host_context) };
    }
    // SAFETY: a valid class ID from this module.
    let component =
        unsafe { create::<IComponent>(&module, &cid) }.ok_or("the plugin couldn't be created")?;
    // SAFETY: initializing a new component with our host object.
    if unsafe { component.initialize(host_context) } != kResultOk {
        return Err("the plugin failed to initialize".into());
    }

    // From here on, `Instance`'s drop shuts the plugin down if anything fails.
    let mut instance = Instance {
        component,
        controller: None,
        separate_controller: false,
        connection: None,
        active: AtomicBool::new(false),
        host,
        handler,
        _module: Arc::clone(&module),
    };

    // 2. Find the controller: the same object, or a separate one we create and connect.
    if let Some(controller) = instance.component.cast::<IEditController>() {
        instance.controller = Some(controller);
    } else {
        let mut controller_cid: TUID = [0; 16];
        // SAFETY: a valid place to write the controller's class ID.
        if unsafe { instance.component.getControllerClassId(&mut controller_cid) } == kResultOk
            && let Some(controller) = unsafe { create::<IEditController>(&module, &controller_cid) }
            && unsafe { controller.initialize(instance.host_context()) } == kResultOk
        {
            instance.controller = Some(controller);
            instance.separate_controller = true;
        }
    }
    if instance.separate_controller
        && let Some(controller) = &instance.controller
        && let (Some(a), Some(b)) = (
            instance.component.cast::<IConnectionPoint>(),
            controller.cast::<IConnectionPoint>(),
        )
    {
        // SAFETY: both halves are initialized. They talk through these connection points.
        unsafe {
            a.connect(b.as_ptr());
            b.connect(a.as_ptr());
        }
        instance.connection = Some((a, b));
    }
    if let Some(controller) = &instance.controller {
        let handler = instance
            .handler
            .as_com_ref::<IComponentHandler>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr());
        // SAFETY: the handler lives as long as the controller (both are in `Instance`).
        unsafe { controller.setComponentHandler(handler) };
        // Show the controller the component's starting settings, as hosts are expected to.
        let stream = ComWrapper::new(MemoryStream::default());
        let stream_pointer = stream_pointer(&stream);
        // SAFETY: a valid stream for the component to write to and the controller to read.
        unsafe {
            if instance.component.getState(stream_pointer) == kResultOk {
                stream.rewind();
                controller.setComponentState(stream_pointer);
            }
        }
    }

    // 3. Audio: buses, processing setup, and activation.
    let processor = instance
        .component
        .cast::<IAudioProcessor>()
        .ok_or("the plugin has no audio processor")?;
    // SAFETY: the processor is part of the initialized component.
    unsafe {
        if processor.canProcessSampleSize(kSample32 as i32) != kResultOk {
            return Err("the plugin can't process 32-bit audio".into());
        }
        let inputs = bus_channels(&instance.component, kInput as i32).len();
        let outputs = bus_channels(&instance.component, kOutput as i32).len();
        request_stereo(&processor, inputs, outputs);
    }
    // SAFETY: the component is initialized.
    let (input_channels, output_channels) = unsafe {
        (
            bus_channels(&instance.component, kInput as i32),
            bus_channels(&instance.component, kOutput as i32),
        )
    };
    if output_channels.is_empty() {
        return Err("the plugin has no audio outputs".into());
    }
    // SAFETY: the component is initialized, and these buses exist (checked by count).
    unsafe {
        // Only the main buses are switched on; the rest (sidechains etc.) stay off for now.
        if !input_channels.is_empty() {
            instance
                .component
                .activateBus(kAudio as i32, kInput as i32, 0, 1);
        }
        instance
            .component
            .activateBus(kAudio as i32, kOutput as i32, 0, 1);
        if instance.component.getBusCount(kEvent as i32, kInput as i32) > 0 {
            instance
                .component
                .activateBus(kEvent as i32, kInput as i32, 0, 1);
        }
        let mut setup = ProcessSetup {
            processMode: kRealtime as i32,
            symbolicSampleSize: kSample32 as i32,
            maxSamplesPerBlock: MAX_BLOCK as i32,
            sampleRate: sample_rate,
        };
        if processor.setupProcessing(&mut setup) != kResultOk {
            return Err("the plugin refused our sample rate or block size".into());
        }
        if instance.component.setActive(1) != kResultOk {
            return Err("the plugin failed to activate".into());
        }
    }
    instance.active.store(true, Ordering::Release);

    let instance = Arc::new(instance);
    let plugin = Vst3Plugin::new(
        Arc::clone(&instance),
        processor,
        &input_channels,
        &output_channels,
        edits_rx,
    );
    let handle = Vst3Handle {
        instance,
        editor: None,
    };
    Ok((handle, plugin))
}

fn stream_pointer(stream: &ComWrapper<MemoryStream>) -> *mut IBStream {
    stream
        .as_com_ref::<IBStream>()
        .map_or(std::ptr::null_mut(), |r| r.as_ptr())
}

/// Marks our state blobs, so a damaged or foreign blob is refused rather than misread.
const STATE_MAGIC: &[u8; 4] = b"FDV3";

/// Splits a saved state blob into the component's and the controller's settings.
fn split_state(state: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let damaged = || "these settings aren't from a VST3 plugin, or are damaged".to_string();
    let rest = state.strip_prefix(STATE_MAGIC).ok_or_else(damaged)?;
    let (length, rest) = rest.split_first_chunk::<4>().ok_or_else(damaged)?;
    let length = u32::from_le_bytes(*length) as usize;
    if rest.len() < length {
        return Err(damaged());
    }
    Ok(rest.split_at(length))
}

/// The main-thread half of a loaded VST3 plugin.
pub(crate) struct Vst3Handle {
    instance: Arc<Instance>,
    /// The editor window, while it's open.
    editor: Option<Editor>,
}

impl Vst3Handle {
    /// The settings of both halves, packed as: magic, component length, component, controller.
    pub(crate) fn save_state(&mut self) -> Result<Option<Vec<u8>>, String> {
        let component_stream = ComWrapper::new(MemoryStream::default());
        // SAFETY: a valid stream for the component to write its settings to.
        if unsafe {
            self.instance
                .component
                .getState(stream_pointer(&component_stream))
        } != kResultOk
        {
            return Err("the plugin couldn't save its settings".into());
        }
        let controller_stream = ComWrapper::new(MemoryStream::default());
        if let Some(controller) = &self.instance.controller {
            // SAFETY: as above. Plugins without controller settings just write nothing.
            unsafe { controller.getState(stream_pointer(&controller_stream)) };
        }

        let component = component_stream.bytes();
        let controller = controller_stream.bytes();
        let mut state = Vec::with_capacity(8 + component.len() + controller.len());
        state.extend_from_slice(STATE_MAGIC);
        state.extend_from_slice(&(component.len() as u32).to_le_bytes());
        state.extend_from_slice(&component);
        state.extend_from_slice(&controller);
        self.instance
            .handler
            .state_changed
            .store(false, Ordering::Release);
        Ok(Some(state))
    }

    /// Restores settings that [`Vst3Handle::save_state`] returned earlier.
    pub(crate) fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        let (component, controller_bytes) = split_state(state)?;

        let component_stream = MemoryStream::from_bytes(component);
        // SAFETY: a valid stream holding the component's settings.
        if unsafe {
            self.instance
                .component
                .setState(stream_pointer(&component_stream))
        } != kResultOk
        {
            return Err("the plugin couldn't load its settings".into());
        }
        if let Some(controller) = &self.instance.controller {
            component_stream.rewind();
            let controller_stream = MemoryStream::from_bytes(controller_bytes);
            // SAFETY: valid streams. The controller learns the component's new settings,
            // then gets its own.
            unsafe {
                controller.setComponentState(stream_pointer(&component_stream));
                if !controller_bytes.is_empty() {
                    controller.setState(stream_pointer(&controller_stream));
                }
            }
        }
        self.instance
            .handler
            .state_changed
            .store(false, Ordering::Release);
        Ok(())
    }

    pub(crate) fn state_changed(&self) -> bool {
        self.instance.handler.state_changed.load(Ordering::Acquire)
    }

    pub(crate) fn has_editor(&self) -> bool {
        self.instance.controller.is_some()
    }

    pub(crate) fn is_editor_open(&self) -> bool {
        self.editor.is_some()
    }

    pub(crate) fn open_editor(&mut self, title: &str) -> Result<(), String> {
        if self.editor.is_some() {
            return Ok(());
        }
        let controller = self
            .instance
            .controller
            .as_ref()
            .ok_or("this plugin has no editor")?;
        self.editor = Some(Editor::open(controller, title)?);
        Ok(())
    }

    pub(crate) fn close_editor(&mut self) {
        if let Some(editor) = self.editor.take() {
            editor.close();
        }
    }

    pub(crate) fn poll(&mut self) {
        let flags = self
            .instance
            .handler
            .restart_flags
            .swap(0, Ordering::AcqRel);
        if flags & (kReloadComponent | kIoChanged | kLatencyChanged) != 0 {
            // These need the plugin deactivated and set up again. Not supported yet.
            eprintln!(
                "a VST3 plugin asked to be restarted (flags {flags:#x}); this isn't supported yet"
            );
        }
        if let Some(editor) = &mut self.editor
            && !editor.poll()
        {
            self.close_editor();
        }
    }
}

impl Drop for Vst3Handle {
    fn drop(&mut self) {
        // The editor must be closed while the plugin still exists.
        self.close_editor();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vst3::Steinberg::IBStream_::IStreamSeekMode_::kIBSeekSet;
    use vst3::Steinberg::IBStreamTrait;

    #[test]
    fn class_ids_survive_a_round_trip_through_text() {
        let cid: TUID = std::array::from_fn(|i| (i as u8 * 17) as c_char);
        let text = id_to_string(&cid);
        assert_eq!(text.len(), 32);
        assert_eq!(id_from_string(&text).unwrap(), cid);
        assert!(id_from_string("not an id").is_err());
    }

    #[test]
    fn memory_streams_read_back_what_was_written() {
        let stream = MemoryStream::default();
        let mut written = 0;
        let mut data = *b"hello";
        // SAFETY: valid buffers and out-pointers.
        unsafe {
            stream.write(data.as_mut_ptr() as *mut c_void, 5, &mut written);
            stream.seek(1, kIBSeekSet as i32, std::ptr::null_mut());
        }
        let mut read_back = [0u8; 10];
        let mut read = 0;
        // SAFETY: `read_back` has room for 10 bytes.
        unsafe { stream.read(read_back.as_mut_ptr() as *mut c_void, 10, &mut read) };

        assert_eq!(written, 5);
        assert_eq!(read, 4, "reads stop at the end");
        assert_eq!(&read_back[..4], b"ello");
        assert_eq!(stream.bytes(), b"hello");
    }

    #[test]
    fn saved_settings_split_into_their_two_halves() {
        let mut state = STATE_MAGIC.to_vec();
        state.extend_from_slice(&3u32.to_le_bytes());
        state.extend_from_slice(b"abcXY");
        assert_eq!(split_state(&state).unwrap(), (&b"abc"[..], &b"XY"[..]));
    }

    #[test]
    fn damaged_settings_are_refused() {
        let mut state = STATE_MAGIC.to_vec();
        state.extend_from_slice(&3u32.to_le_bytes());
        state.extend_from_slice(b"abcXY");
        assert!(split_state(b"CLAP....").is_err(), "wrong magic");
        assert!(split_state(&state[..9]).is_err(), "cut short");
    }
}
