//! The audio-thread half of a VST3 plugin, and the COM objects `process` needs:
//! the list of notes for this block, and the parameter changes for this block.
//!
//! Everything here is allocated when the plugin loads. Processing never allocates.

use super::Instance;
use foss_daw_engine::{MAX_BLOCK, Processor};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use vst3::Steinberg::Vst::Event_::EventTypes_::{kNoteOffEvent, kNoteOnEvent};
use vst3::Steinberg::Vst::ProcessModes_::kRealtime;
use vst3::Steinberg::Vst::SymbolicSampleSizes_::kSample32;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, Event, Event__type0, IAudioProcessor,
    IAudioProcessorTrait, IEventList, IEventListTrait, IParamValueQueue, IParamValueQueueTrait,
    IParameterChanges, IParameterChangesTrait, NoteOffEvent, NoteOnEvent, ParamID, ParamValue,
    ProcessData,
};
use vst3::Steinberg::{int32, kInvalidArgument, kResultFalse, kResultOk, tresult};
use vst3::{Class, ComPtr, ComWrapper};

/// The most note events kept between two `process` calls.
const MAX_EVENTS: usize = 256;
/// The most different parameters that can change in one block.
const MAX_PARAMETER_CHANGES: usize = 64;

/// The audio-thread half of a loaded VST3 plugin.
pub(crate) struct Vst3Plugin {
    processor: ComPtr<IAudioProcessor>,
    /// Whether `setProcessing(true)` was called yet. Done lazily, on the audio thread.
    started: bool,
    /// Our audio buffers: one Vec per channel, one group of channels per bus.
    inputs: Vec<Vec<Vec<f32>>>,
    outputs: Vec<Vec<Vec<f32>>>,
    /// Pointers to each channel, as VST3 wants them. They point into the Vecs above, whose
    /// heap memory never moves, so they stay valid.
    _input_channels: Vec<Vec<*mut f32>>,
    _output_channels: Vec<Vec<*mut f32>>,
    input_buses: Vec<AudioBusBuffers>,
    output_buses: Vec<AudioBusBuffers>,
    events: ComWrapper<EventList>,
    parameter_changes: ComWrapper<ParameterChanges>,
    /// Edits from the plugin's editor, sent by the main thread's component handler.
    edits: rtrb::Consumer<(ParamID, ParamValue)>,
    /// Keeps the plugin alive. Declared last, so it's released last.
    _instance: Arc<Instance>,
}

// SAFETY: the engine uses a processor from one thread at a time, which is all VST3 asks
// for the audio side. The raw pointers only point into this struct's own buffers.
unsafe impl Send for Vst3Plugin {}

impl Vst3Plugin {
    pub(crate) fn new(
        instance: Arc<Instance>,
        processor: ComPtr<IAudioProcessor>,
        input_channels: &[usize],
        output_channels: &[usize],
        edits: rtrb::Consumer<(ParamID, ParamValue)>,
    ) -> Self {
        let buffers = |channels: &[usize]| -> Vec<Vec<Vec<f32>>> {
            channels
                .iter()
                .map(|&count| vec![vec![0.0; MAX_BLOCK]; count])
                .collect()
        };
        let mut inputs = buffers(input_channels);
        let mut outputs = buffers(output_channels);
        let pointers = |buses: &mut Vec<Vec<Vec<f32>>>| -> Vec<Vec<*mut f32>> {
            buses
                .iter_mut()
                .map(|bus| bus.iter_mut().map(|channel| channel.as_mut_ptr()).collect())
                .collect()
        };
        let mut input_pointers = pointers(&mut inputs);
        let mut output_pointers = pointers(&mut outputs);
        let bus_buffers = |pointers: &mut Vec<Vec<*mut f32>>| -> Vec<AudioBusBuffers> {
            pointers
                .iter_mut()
                .map(|channels| AudioBusBuffers {
                    numChannels: channels.len() as i32,
                    silenceFlags: 0,
                    __field0: AudioBusBuffers__type0 {
                        channelBuffers32: channels.as_mut_ptr(),
                    },
                })
                .collect()
        };
        let input_buses = bus_buffers(&mut input_pointers);
        let output_buses = bus_buffers(&mut output_pointers);

        Self {
            processor,
            started: false,
            inputs,
            outputs,
            _input_channels: input_pointers,
            _output_channels: output_pointers,
            input_buses,
            output_buses,
            events: ComWrapper::new(EventList::default()),
            parameter_changes: ComWrapper::new(ParameterChanges::default()),
            edits,
            _instance: instance,
        }
    }

    fn push_event(&self, event_type: u16, body: Event__type0) {
        let event = Event {
            busIndex: 0,
            sampleOffset: 0,
            ppqPosition: 0.0,
            flags: 0,
            r#type: event_type,
            __field0: body,
        };
        let mut events = self.events.events.borrow_mut();
        if events.len() < MAX_EVENTS {
            events.push(event);
        }
    }
}

impl Processor for Vst3Plugin {
    fn note_on(&mut self, note: u8, velocity: f32) {
        let body = Event__type0 {
            noteOn: NoteOnEvent {
                channel: 0,
                pitch: note as i16,
                tuning: 0.0,
                velocity,
                length: 0,
                noteId: -1,
            },
        };
        self.push_event(kNoteOnEvent as u16, body);
    }

    fn note_off(&mut self, note: u8) {
        let body = Event__type0 {
            noteOff: NoteOffEvent {
                channel: 0,
                pitch: note as i16,
                velocity: 0.0,
                noteId: -1,
                tuning: 0.0,
            },
        };
        self.push_event(kNoteOffEvent as u16, body);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len();
        if !self.started {
            // SAFETY: the processor is active; this is the first call from the audio thread.
            // Some plugins don't implement this and return an error, which is fine.
            unsafe { self.processor.setProcessing(1) };
            self.started = true;
        }

        // In place: the audio so far goes in as the plugin's main input (silence for an
        // instrument). Any other inputs stay silent.
        if let Some(main_input) = self.inputs.first_mut() {
            if let Some(channel) = main_input.get_mut(0) {
                channel[..frames].copy_from_slice(left);
            }
            if let Some(channel) = main_input.get_mut(1) {
                channel[..frames].copy_from_slice(right);
            }
        }

        // Parameter edits from the editor since the last block.
        self.parameter_changes.clear();
        while let Ok((id, value)) = self.edits.pop() {
            self.parameter_changes.set(id, value);
        }

        let mut data = ProcessData {
            processMode: kRealtime as i32,
            symbolicSampleSize: kSample32 as i32,
            numSamples: frames as i32,
            numInputs: self.input_buses.len() as i32,
            numOutputs: self.output_buses.len() as i32,
            inputs: self.input_buses.as_mut_ptr(),
            outputs: self.output_buses.as_mut_ptr(),
            inputParameterChanges: self
                .parameter_changes
                .as_com_ref::<IParameterChanges>()
                .map_or(std::ptr::null_mut(), |r| r.as_ptr()),
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: self
                .events
                .as_com_ref::<IEventList>()
                .map_or(std::ptr::null_mut(), |r| r.as_ptr()),
            outputEvents: std::ptr::null_mut(),
            processContext: std::ptr::null_mut(),
        };
        // SAFETY: every pointer in `data` points into buffers and objects this struct owns,
        // sized for `MAX_BLOCK` frames, and `frames` is at most that.
        let result = unsafe { self.processor.process(&mut data) };
        self.events.events.borrow_mut().clear();

        if result != kResultOk {
            return; // leave the audio as it came in
        }
        // Copy the main output bus (the first one) into the engine's buffers.
        let Some(main) = self.outputs.first() else {
            return;
        };
        let Some(plugin_left) = main.first() else {
            return;
        };
        let plugin_right = main.get(1).unwrap_or(plugin_left);
        left.copy_from_slice(&plugin_left[..frames]);
        right.copy_from_slice(&plugin_right[..frames]);
    }
}

impl Drop for Vst3Plugin {
    fn drop(&mut self) {
        if self.started {
            // SAFETY: the processor was started, and this runs once, on the main thread.
            unsafe { self.processor.setProcessing(0) };
        }
    }
}

/// The notes for one `process` call.
struct EventList {
    events: RefCell<Vec<Event>>,
}

impl Default for EventList {
    fn default() -> Self {
        Self {
            events: RefCell::new(Vec::with_capacity(MAX_EVENTS)),
        }
    }
}

impl Class for EventList {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for EventList {
    unsafe fn getEventCount(&self) -> int32 {
        self.events.borrow().len() as int32
    }

    unsafe fn getEvent(&self, index: int32, event: *mut Event) -> tresult {
        if event.is_null() {
            return kInvalidArgument;
        }
        match self.events.borrow().get(index as usize) {
            Some(found) => {
                // SAFETY: checked for null; the plugin passes somewhere to write.
                unsafe { *event = *found };
                kResultOk
            }
            None => kInvalidArgument,
        }
    }

    unsafe fn addEvent(&self, _event: *mut Event) -> tresult {
        kResultFalse // this list is for input only
    }
}

/// The parameter changes for one `process` call: one queue per changed parameter.
struct ParameterChanges {
    queues: Vec<ComWrapper<ParamValueQueue>>,
    /// How many of `queues` are in use this block.
    used: Cell<usize>,
}

impl Default for ParameterChanges {
    fn default() -> Self {
        Self {
            queues: (0..MAX_PARAMETER_CHANGES)
                .map(|_| ComWrapper::new(ParamValueQueue::default()))
                .collect(),
            used: Cell::new(0),
        }
    }
}

impl ParameterChanges {
    fn clear(&self) {
        self.used.set(0);
    }

    /// Records a new value for a parameter, at the start of the block. A later value for
    /// the same parameter replaces the earlier one.
    fn set(&self, id: ParamID, value: ParamValue) {
        let used = self.used.get();
        let existing = self.queues[..used].iter().find(|q| q.id.get() == id);
        let queue = match existing {
            Some(queue) => queue,
            None if used < self.queues.len() => {
                self.used.set(used + 1);
                &self.queues[used]
            }
            None => return, // too many changes in one block; drop it
        };
        queue.id.set(id);
        queue.value.set(Some(value));
    }
}

impl Class for ParameterChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for ParameterChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        self.used.get() as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        if index < 0 || index as usize >= self.used.get() {
            return std::ptr::null_mut();
        }
        self.queues[index as usize]
            .as_com_ref::<IParamValueQueue>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }

    unsafe fn addParameterData(
        &self,
        _id: *const ParamID,
        _index: *mut int32,
    ) -> *mut IParamValueQueue {
        std::ptr::null_mut() // input only
    }
}

/// One parameter's change in a block. We only ever send one value, at the block's start.
#[derive(Default)]
struct ParamValueQueue {
    id: Cell<ParamID>,
    value: Cell<Option<ParamValue>>,
}

impl Class for ParamValueQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamValueQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }

    unsafe fn getPointCount(&self) -> int32 {
        self.value.get().is_some() as int32
    }

    unsafe fn getPoint(
        &self,
        index: int32,
        sample_offset: *mut int32,
        value: *mut ParamValue,
    ) -> tresult {
        match self.value.get() {
            Some(v) if index == 0 && !sample_offset.is_null() && !value.is_null() => {
                // SAFETY: both pointers were checked for null.
                unsafe {
                    *sample_offset = 0;
                    *value = v;
                }
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn addPoint(&self, _offset: int32, _value: ParamValue, _index: *mut int32) -> tresult {
        kResultFalse // input only
    }
}
