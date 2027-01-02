mod meter;

use std::f32::consts::{FRAC_PI_4, TAU};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub use meter::{Level, Levels, MAX_METERED_TRACKS};
use meter::{Meter, Sums};

/// Represents a Sine wave
///
/// Phase represents where you are in the wave, increment
/// how far the phase moves per sample, and sample rate is
/// the samples per second
pub struct Sine {
    phase: f32,
    increment: f32,
    sample_rate: f32,
}

impl Sine {
    pub fn new(frequency: f32, sample_rate: f32) -> Self {
        Self {
            phase: 0.0,
            increment: frequency / sample_rate,
            sample_rate,
        }
    }

    /// Returns the current sample and advances the phase.
    pub fn next_sample(&mut self) -> f32 {
        let sample = (self.phase * TAU).sin();
        self.phase = (self.phase + self.increment).fract();
        sample
    }

    /// Changes the frequency.
    pub fn set_frequency(&mut self, frequency: f32) {
        self.increment = frequency / self.sample_rate;
    }
}

/// Converts a MIDI note number to a frequency in Hz. Note 69 is A4 = 440 Hz.
pub fn note_to_frequency(note: u8) -> f32 {
    440.0 * 2.0_f32.powf((note as f32 - 69.0) / 12.0)
}

/// One playing note. A synth has a fixed number of these.
struct Voice {
    note: Option<u8>, // None = free
    sine: Sine,
    level: f32,  // current volume, 0.0 to 1.0
    target: f32, // 1.0 while the key is held, 0.0 after release
    velocity: f32,
}

impl Voice {
    fn new(sample_rate: f32) -> Self {
        Self {
            note: None,
            sine: Sine::new(440.0, sample_rate),
            level: 0.0,
            target: 0.0,
            velocity: 0.0,
        }
    }
}

const VOICES: usize = 8;

/// A simple built-in instrument: sine waves with a short fade in and out.
pub struct Synth {
    voices: [Voice; VOICES],
    step: f32, // how much `level` changes per sample
}

impl Synth {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            voices: std::array::from_fn(|_| Voice::new(sample_rate)),
            step: 1.0 / (0.005 * sample_rate), // a 5 ms fade
        }
    }

    fn next_sample(&mut self) -> f32 {
        let mut output = 0.0;
        for voice in &mut self.voices {
            if voice.note.is_none() {
                continue;
            }
            // Move the level towards the target, a little each sample.
            if voice.level < voice.target {
                voice.level = (voice.level + self.step).min(voice.target);
            } else if voice.level > voice.target {
                voice.level = (voice.level - self.step).max(voice.target);
            }
            output += voice.sine.next_sample() * voice.level * voice.velocity;

            // Fully faded out after release: the voice is free again.
            if voice.level == 0.0 && voice.target == 0.0 {
                voice.note = None;
            }
        }
        output
    }
}

impl Processor for Synth {
    fn note_on(&mut self, note: u8, velocity: f32) {
        // Use a free voice. If all are busy, take the first one ("voice stealing").
        let index = self
            .voices
            .iter()
            .position(|v| v.note.is_none())
            .unwrap_or(0);
        let voice = &mut self.voices[index];
        voice.note = Some(note);
        voice.sine.set_frequency(note_to_frequency(note));
        voice.velocity = velocity;
        voice.target = 1.0;
    }

    fn note_off(&mut self, note: u8) {
        for voice in &mut self.voices {
            if voice.note == Some(note) {
                voice.target = 0.0;
            }
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let sample = self.next_sample();
            *l = sample;
            *r = sample;
        }
    }
}

/// A built-in effect that changes the volume. The simplest insert there is: handy for
/// trying effects without a plugin, and for tests.
pub struct Utility {
    gain: f32,
}

impl Utility {
    /// `gain` is linear: 0.5 is about −6 dB.
    pub fn new(gain: f32) -> Self {
        Self { gain }
    }
}

impl Processor for Utility {
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for sample in left.iter_mut().chain(right.iter_mut()) {
            *sample *= self.gain;
        }
    }
}

/// One effect in a chain: the processor in `slot`, run on the audio in place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Insert {
    pub slot: usize,
    /// Skipped: the sound passes through untouched, and the processor isn't run.
    pub bypassed: bool,
}

/// Runs a chain of effects, in order, on audio in place. Empty slots are skipped.
fn run_chain(inserts: &[Insert], slots: &mut Slots, left: &mut [f32], right: &mut [f32]) {
    for insert in inserts.iter().filter(|i| !i.bypassed) {
        if let Some(Some(processor)) = slots.get_mut(insert.slot) {
            processor.process(left, right);
        }
    }
}

/// The most frames the engine processes in one go. Bigger buffers from the
/// sound card are split into blocks of this size.
pub const MAX_BLOCK: usize = 512;

/// Anything that makes or changes sound: the built-in synth, or a plugin
/// (an instrument or, later, an effect).
///
/// All methods run on the audio thread, so they must never allocate, lock or block.
pub trait Processor: Send {
    /// Starts a note. Effects don't play notes, so by default this does nothing.
    fn note_on(&mut self, _note: u8, _velocity: f32) {}
    /// Releases a note. Does nothing by default.
    fn note_off(&mut self, _note: u8) {}

    /// Processes the next `left.len()` frames **in place**: `left` and `right` come in holding
    /// the audio so far, and must hold the result when this returns. An instrument simply
    /// overwrites them; an effect transforms them.
    /// Both slices always have the same length, at most [`MAX_BLOCK`].
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);
}

/// How many processors (instruments and effects) the engine can hold. The slots are
/// allocated once, when the engine is created, so filling them never allocates.
pub const MAX_SLOTS: usize = 256;

/// How many commands (and pieces of garbage) can wait in each queue.
const QUEUE_SIZE: usize = 4 * MAX_SLOTS;

/// The engine's processor slots. `None` means the slot is empty.
type Slots = Vec<Option<Box<dyn Processor>>>;

/// Ticks in one beat: the unit note times come in. 960 divides evenly into halves, thirds,
/// quarters, fifths and so on, so triplets and other tuplets land exactly.
pub const TICKS_PER_BEAT: i64 = 960;

/// One step of a sequence: a note starting or ending on a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteEvent {
    /// When it happens, in ticks from the start of the song.
    pub tick: i64,
    pub track: usize,
    /// The MIDI note number: 60 is middle C.
    pub pitch: u8,
    /// `Some(velocity)` starts the note, `None` ends it.
    pub velocity: Option<f32>,
}

/// Whether playback is running, where it is, and the tempo.
pub struct Transport {
    playing: bool,
    position: u64,
    tempo: f64,
    sample_rate: f64,
}

impl Transport {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            playing: false,
            position: 0,
            tempo: 120.0,
            sample_rate,
        }
    }

    /// Converts the position from frames to beats, using the current tempo.
    pub fn position_in_beats(&self) -> f64 {
        self.position as f64 / self.sample_rate * self.tempo / 60.0
    }

    /// The first frame at or after a tick, using the current tempo.
    fn frame_of(&self, tick: i64) -> u64 {
        let frames_per_tick = self.sample_rate * 60.0 / (self.tempo * TICKS_PER_BEAT as f64);
        (tick.max(0) as f64 * frames_per_tick).ceil() as u64
    }

    /// True during the first 50 ms of each beat, when the metronome sounds.
    fn is_on_beat(&self) -> bool {
        let frames_per_beat = self.sample_rate * 60.0 / self.tempo;
        let offset = self.position as f64 % frames_per_beat;
        offset < self.sample_rate * 0.05
    }
}

/// How long the fades at audio edges are, in seconds: 4 ms, too short to hear as a fade, but
/// long enough that cutting into a sound doesn't click.
const EDGE_FADE: f64 = 0.004;

/// A stretch of audio on an audio track's timeline.
///
/// It starts on a tick, so it stays on its bar when the tempo changes, and plays at the
/// audio's own speed: it isn't stretched. Each end fades over 4 ms, so a clip cut in the
/// middle of a sound doesn't click.
pub struct AudioClip {
    /// Stereo samples, interleaved: [L, R, L, R, ...]. Shared with the app, never copied.
    samples: Arc<[f32]>,
    /// Where it starts on the timeline.
    start: i64,
    /// The first frame of the audio that plays: past 0 when the clip's start was trimmed.
    offset: u64,
    /// How many frames play.
    length: u64,
}

impl AudioClip {
    pub fn new(samples: Arc<[f32]>, start: i64, offset: u64, length: u64) -> Self {
        Self {
            samples,
            start,
            offset,
            length,
        }
    }

    /// Where it starts (in ticks), and the stretch of its audio that plays: (start, offset,
    /// length).
    pub fn placement(&self) -> (i64, u64, u64) {
        (self.start, self.offset, self.length)
    }

    /// Adds this clip's sound in the frames from timeline frame `position` on.
    fn add_to(&self, left: &mut [f32], right: &mut [f32], position: u64, timeline: &Timeline) {
        let start = timeline.transport.frame_of(self.start);
        let end = start + self.length;
        let frames = left.len() as u64;
        if end <= position || start >= position + frames {
            return;
        }
        let first = start.saturating_sub(position); // in the block
        let last = (end - position).min(frames);
        for i in first..last {
            let k = position + i - start; // in the clip
            let edge = (k as f32 / timeline.fade)
                .min((self.length - k) as f32 / timeline.fade)
                .min(1.0);
            let index = (self.offset + k) as usize * 2;
            if let Some(&[l, r]) = self.samples.get(index..index + 2) {
                let i = i as usize;
                left[i] += l * edge;
                right[i] += r * edge;
            }
        }
    }
}

/// The same clip: the same placement, playing the same audio buffer.
impl PartialEq for AudioClip {
    fn eq(&self, other: &Self) -> bool {
        self.placement() == other.placement() && Arc::ptr_eq(&self.samples, &other.samples)
    }
}

/// What a track plays.
pub enum Source {
    Sine(Sine),
    /// Audio clips on the timeline, in any order. They should not overlap: the app works out
    /// which one is heard.
    Audio(Vec<AudioClip>),
    /// The processor in this engine slot, usually an instrument. The processor lives in
    /// the slot, not in the track, so it survives when the track list is rebuilt.
    Slot(usize),
}

/// A single audio track
pub struct Track {
    source: Source,
    gain: f32,
    pan: f32,
    /// Stereo width: 0 is mono, 1 leaves the sound as it is, 2 doubles the sides.
    width: f32,
    /// Silenced: it still runs (an instrument keeps its notes going), but nothing comes out.
    muted: bool,
    /// Effects run on the track's sound, in order, before the fader.
    inserts: Vec<Insert>,
    /// This track's audio for the current block. Allocated once, in `new`.
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Track {
    pub fn new(source: Source) -> Self {
        Self {
            source,
            gain: 0.2,
            pan: 0.0,
            width: 1.0,
            muted: false,
            inserts: Vec::new(),
            left: vec![0.0; MAX_BLOCK],
            right: vec![0.0; MAX_BLOCK],
        }
    }

    /// Sets the pan when building a track.
    pub fn with_pan(mut self, pan: f32) -> Self {
        self.pan = pan;
        self
    }

    /// Sets the stereo width when building a track.
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Sets whether it's muted when building a track.
    /// Sets the track's effects when building it.
    pub fn with_inserts(mut self, inserts: Vec<Insert>) -> Self {
        self.inserts = inserts;
        self
    }

    pub fn with_mute(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// Sets the gain when building a track.
    pub fn with_gain(mut self, gain: f32) -> Self {
        self.gain = gain;
        self
    }

    /// Renders the frames in `range` of the current block into this track's buffers, with gain
    /// and panning applied. `position` is where `range` starts on the timeline, or `None` when
    /// stopped.
    fn render(&mut self, range: Range<usize>, timeline: &Timeline, slots: &mut Slots) {
        let position = timeline.position;
        let declick = &timeline.declick[range.clone()];
        let left = &mut self.left[range.clone()];
        let right = &mut self.right[range];

        match (&mut self.source, position) {
            // Instruments play whether or not the transport is running.
            (Source::Slot(slot), _) => {
                // An instrument's input is silence. It overwrites the buffers with its output.
                left.fill(0.0);
                right.fill(0.0);
                if let Some(Some(processor)) = slots.get_mut(*slot) {
                    processor.process(left, right);
                }
            }
            (Source::Sine(sine), Some(_)) => {
                for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                    let sample = sine.next_sample();
                    *l = sample;
                    *r = sample;
                }
            }
            (Source::Audio(clips), Some(start)) => {
                left.fill(0.0);
                right.fill(0.0);
                for clip in clips {
                    clip.add_to(left, right, start, timeline);
                }
                // Playback starting or jumping in the middle of a clip fades too.
                for ((l, r), gain) in left.iter_mut().zip(right.iter_mut()).zip(declick) {
                    *l *= gain;
                    *r *= gain;
                }
            }
            // Timeline content is silent when stopped.
            (_, None) => {
                left.fill(0.0);
                right.fill(0.0);
            }
        }

        // Effects run even when stopped, so a reverb's tail rings out.
        run_chain(&self.inserts, slots, left, right);
        widen(left, right, self.width);

        let angle = (self.pan + 1.0) * FRAC_PI_4;
        let gain = if self.muted { 0.0 } else { self.gain };
        let (left_gain, right_gain) = (gain * angle.cos(), gain * angle.sin());
        for sample in left.iter_mut() {
            *sample *= left_gain;
        }
        for sample in right.iter_mut() {
            *sample *= right_gain;
        }
    }
}

/// Changes how wide the sound is, in place: the difference between the sides (the "side")
/// is scaled by `width`, and what they share (the "mid") stays. 0 makes it mono.
fn widen(left: &mut [f32], right: &mut [f32], width: f32) {
    if width == 1.0 {
        return;
    }
    let width = width.clamp(0.0, 2.0);
    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
        let mid = (*l + *r) * 0.5;
        let side = (*l - *r) * 0.5 * width;
        (*l, *r) = (mid + side, mid - side);
    }
}

/// Where the track renders from, and what it needs to place audio clips.
struct Timeline<'a> {
    /// The timeline frame the rendered range starts at, or `None` when stopped.
    position: Option<u64>,
    transport: &'a Transport,
    /// The length of an edge fade, in frames.
    fade: f32,
    /// For each frame of the block: how far faded in after playback started or jumped, and
    /// out before a loop's end. 1.0 is not faded.
    declick: &'a [f32],
}

/// Contains every command that the engine handles.
pub enum Command {
    SetFrequency(f32),
    Play,
    /// Stops playback where it is, releasing the notes the sequence started. Send
    /// [`Command::Locate`] as well to move somewhere else.
    Stop,
    /// Moves the playhead to a tick, playing or not. Notes that were sounding are released.
    Locate(i64),
    /// Plays this stretch, in ticks, over and over: on reaching its end, playback jumps
    /// back to its start. Playback that starts after the end just carries on. `None` stops
    /// looping.
    SetLoop(Option<(i64, i64)>),
    /// Turns the metronome on or off. It starts off.
    SetMetronome(bool),
    SetTempo(f64),
    SetTracks(Vec<Track>),
    /// Replaces the notes that play: every track's, sorted by tick. The old ones go back to
    /// the main thread to be freed, and the notes the old sequence was holding are released.
    SetSequence(Vec<NoteEvent>),
    /// Puts a processor into a slot. Whatever was there goes back to the main thread to be freed.
    SetSlot {
        slot: usize,
        processor: Box<dyn Processor>,
    },
    /// Empties a slot. Its processor goes back to the main thread to be freed.
    ClearSlot {
        slot: usize,
    },
    SetGain {
        track: usize,
        gain: f32,
    },
    SetPan {
        track: usize,
        pan: f32,
    },
    /// A track's stereo width, from 0 (mono) to 2. At 1 the sound passes unchanged.
    SetWidth {
        track: usize,
        width: f32,
    },
    /// The master fader: scales everything that goes to the speakers (1.0 is 0 dB).
    SetMasterGain(f32),
    /// The master's balance, from -1 (left) to 1 (right). At 0 both sides pass unchanged.
    SetMasterPan(f32),
    /// The master's stereo width, as [`Command::SetWidth`].
    SetMasterWidth(f32),
    /// Silences everything that goes to the speakers, the metronome included.
    SetMasterMute(bool),
    /// Replaces the master's effects, which run on the mix before the master fader.
    /// The old list goes back to the main thread to be freed.
    SetMasterInserts(Vec<Insert>),
    SetMute {
        track: usize,
        muted: bool,
    },
    NoteOn {
        track: usize,
        note: u8,
        velocity: f32,
    },
    NoteOff {
        track: usize,
        note: u8,
    },
}

/// Things the engine has finished with and sends back, so the main thread frees them.
enum Garbage {
    Tracks(Vec<Track>),
    Sequence(Vec<NoteEvent>),
    Inserts(Vec<Insert>),
    /// A processor, and the slot it came out of.
    Processor {
        slot: usize,
        processor: Box<dyn Processor>,
    },
}

/// Struct for handling communication to and from the engine
pub struct EngineHandle {
    commands: rtrb::Producer<Command>,
    garbage: rtrb::Consumer<Garbage>,
    position: Arc<AtomicU64>,
    levels: Arc<Levels>,
    load: Arc<AtomicU32>,
}

impl EngineHandle {
    /// Sends a command to the engine through the queue. Fails if the queue is full.
    pub fn send(&mut self, command: Command) -> Result<(), &'static str> {
        self.commands
            .push(command)
            .map_err(|_| "command queue is full")
    }

    /// Frees the old track lists and processors the engine sent back. Must run on the main thread.
    ///
    /// `slot_freed` is called with the slot number of every processor freed, so the caller can
    /// finish shutting it down (for a plugin: drop its main-thread half, which must come last).
    pub fn collect_garbage(&mut self, mut slot_freed: impl FnMut(usize)) {
        while let Ok(old) = self.garbage.pop() {
            match old {
                Garbage::Tracks(tracks) => drop(tracks),
                Garbage::Sequence(sequence) => drop(sequence),
                Garbage::Inserts(inserts) => drop(inserts),
                Garbage::Processor { slot, processor } => {
                    // Dropping a plugin processor here also stops it, on the main thread.
                    drop(processor);
                    slot_freed(slot);
                }
            }
        }
    }

    /// The lates playhead position the engine reported, in frames.
    pub fn position(&self) -> u64 {
        self.position.load(Ordering::Relaxed)
    }

    /// How much of the time it has the engine uses, from 0 to 1 (and over 1 when it can't
    /// keep up): the time a block takes to work out over the time it lasts, smoothed.
    pub fn load(&self) -> f32 {
        f32::from_bits(self.load.load(Ordering::Relaxed))
    }

    /// How loud each track and the master are right now, for the meters.
    pub fn levels(&self) -> &Levels {
        &self.levels
    }
}

/// The main engine struct
///
/// `click` is for now the metronome, `commands` is the consumer
/// end of the rtrb queue, `transport` stores the transport of
/// the DAW. The `tracks` vector holds all the tracks available,
/// and the `garbage` is an rtrb queue that holds the track vectors,
/// that need to be freed by the main thread
pub struct Engine {
    click: Sine,
    commands: rtrb::Consumer<Command>,
    transport: Transport,
    tracks: Vec<Track>,
    /// Instruments and effects, in fixed slots that tracks refer to by number.
    slots: Slots,
    /// The notes that play while the transport runs, sorted by tick.
    sequence: Vec<NoteEvent>,
    /// The notes the sequence has started and not yet ended: one bit per pitch, by slot.
    /// Kept so they can all be released when playback stops.
    held: [u128; MAX_SLOTS],
    garbage: rtrb::Producer<Garbage>,
    position: Arc<AtomicU64>,
    /// Where the meters report, shared with the handle.
    levels: Arc<Levels>,
    /// The meters' running averages, by track. Kept here, not in the tracks, so they
    /// carry on smoothly when the track list is rebuilt.
    meters: [Meter; MAX_METERED_TRACKS],
    master_meter: Meter,
    master_gain: f32,
    master_pan: f32,
    master_width: f32,
    master_muted: bool,
    metronome: bool,
    /// The stretch to loop, in ticks, if looping is on.
    loop_range: Option<(i64, i64)>,
    master_inserts: Vec<Insert>,
    /// The mix of all tracks for the current block. Allocated once, in `new`.
    master_left: Vec<f32>,
    master_right: Vec<f32>,
    /// Frames played since playback started or jumped, up to an edge fade's length.
    since_jump: u64,
    /// After Stop, audio clips play on for one edge fade, fading out, so stopping in the
    /// middle of a sound doesn't click. This is where that tail is, and how many frames it has
    /// left.
    stop_tail: Option<(u64, u64)>,
    /// Where this block's stop tail starts on the timeline, if it has one.
    tail_position: Option<u64>,
    /// See [`Timeline::declick`].
    declick: Vec<f32>,
    /// See [`EngineHandle::load`]: shared with the handle, and the running average.
    load: Arc<AtomicU32>,
    load_average: f32,
}

impl Engine {
    pub fn new(sample_rate: f32) -> (Self, EngineHandle) {
        // Room for a whole project load at once: a command per slot, and a few more.
        let (command_tx, command_rx) = rtrb::RingBuffer::new(QUEUE_SIZE);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(QUEUE_SIZE);
        let position = Arc::new(AtomicU64::new(0));
        let levels = Arc::new(Levels::new());
        let load = Arc::new(AtomicU32::new(0));

        let engine = Self {
            click: Sine::new(540.0, sample_rate),
            transport: Transport::new(sample_rate as f64),
            tracks: Vec::new(),
            slots: (0..MAX_SLOTS).map(|_| None).collect(),
            sequence: Vec::new(),
            held: [0; MAX_SLOTS],
            commands: command_rx,
            garbage: garbage_tx,
            position: Arc::clone(&position),
            levels: Arc::clone(&levels),
            meters: [Meter::default(); MAX_METERED_TRACKS],
            master_meter: Meter::default(),
            master_gain: 1.0,
            master_pan: 0.0,
            master_width: 1.0,
            master_muted: false,
            metronome: false,
            loop_range: None,
            master_inserts: Vec::new(),
            master_left: vec![0.0; MAX_BLOCK],
            master_right: vec![0.0; MAX_BLOCK],
            since_jump: 0,
            stop_tail: None,
            tail_position: None,
            declick: vec![1.0; MAX_BLOCK],
            load: Arc::clone(&load),
            load_average: 0.0,
        };
        let handle = EngineHandle {
            commands: command_tx,
            garbage: garbage_rx,
            position: Arc::clone(&position),
            levels,
            load,
        };
        (engine, handle)
    }

    pub fn process(&mut self, buffer: &mut [f32], channels: usize) {
        let started = std::time::Instant::now();
        self.run(buffer, channels);
        let lasts = (buffer.len() / channels.max(1)) as f64 / self.transport.sample_rate;
        if lasts > 0.0 {
            let used = (started.elapsed().as_secs_f64() / lasts) as f32;
            self.load_average += (used - self.load_average) * 0.05;
            self.load
                .store(self.load_average.to_bits(), Ordering::Relaxed);
        }
    }

    fn run(&mut self, buffer: &mut [f32], channels: usize) {
        while let Ok(command) = self.commands.pop() {
            match command {
                Command::SetFrequency(frequency) => self.click.set_frequency(frequency),
                Command::Play => {
                    if !self.transport.playing {
                        self.since_jump = 0;
                    }
                    self.stop_tail = None;
                    self.transport.playing = true;
                }
                Command::Stop => {
                    self.release_held_notes();
                    if self.transport.playing {
                        let fade = (self.transport.sample_rate * EDGE_FADE).ceil() as u64;
                        self.stop_tail = Some((self.transport.position, fade));
                    }
                    self.transport.playing = false;
                }
                Command::SetTempo(bpm) => self.transport.tempo = bpm,
                Command::Locate(tick) => {
                    self.release_held_notes();
                    self.transport.position = self.transport.frame_of(tick);
                    self.since_jump = 0;
                }
                Command::SetLoop(range) => {
                    // An empty or backwards range would loop forever on nothing.
                    self.loop_range = range.filter(|(start, end)| end > start);
                }
                Command::SetMetronome(on) => self.metronome = on,
                Command::SetTracks(tracks) => {
                    let old = std::mem::replace(&mut self.tracks, tracks);
                    // Tracks that are gone stop showing a level.
                    for index in self.tracks.len()..old.len() {
                        if let (Some(meter), Some(level)) =
                            (self.meters.get_mut(index), self.levels.track(index))
                        {
                            meter.reset(level);
                        }
                    }
                    self.throw_away(Garbage::Tracks(old));
                }
                Command::SetSequence(sequence) => {
                    let old = std::mem::replace(&mut self.sequence, sequence);
                    self.throw_away(Garbage::Sequence(old));
                    // The new sequence may never end what the old one started.
                    self.release_held_notes();
                }
                Command::SetSlot { slot, processor } => {
                    // The notes held there belong to the processor that's leaving.
                    self.forget_held_notes(slot);
                    // Whatever was in the slot comes out. A bad slot number gives the new
                    // processor straight back, so it's still freed on the main thread.
                    let old = match self.slots.get_mut(slot) {
                        Some(entry) => entry.replace(processor),
                        None => Some(processor),
                    };
                    if let Some(old) = old {
                        self.throw_away(Garbage::Processor {
                            slot,
                            processor: old,
                        });
                    }
                }
                Command::ClearSlot { slot } => {
                    self.forget_held_notes(slot);
                    if let Some(old) = self.slots.get_mut(slot).and_then(Option::take) {
                        self.throw_away(Garbage::Processor {
                            slot,
                            processor: old,
                        });
                    }
                }
                Command::SetGain { track, gain } => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.gain = gain;
                    }
                }
                Command::SetMasterGain(gain) => self.master_gain = gain,
                Command::SetMasterPan(pan) => self.master_pan = pan,
                Command::SetMasterWidth(width) => self.master_width = width,
                Command::SetMasterMute(muted) => self.master_muted = muted,
                Command::SetMasterInserts(inserts) => {
                    let old = std::mem::replace(&mut self.master_inserts, inserts);
                    self.throw_away(Garbage::Inserts(old));
                }
                Command::SetMute { track, muted } => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.muted = muted;
                    }
                }
                Command::SetPan { track, pan } => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.pan = pan;
                    }
                }
                Command::SetWidth { track, width } => {
                    if let Some(t) = self.tracks.get_mut(track) {
                        t.width = width;
                    }
                }
                Command::NoteOn {
                    track,
                    note,
                    velocity,
                } => {
                    if let Some(processor) = self.track_processor(track) {
                        processor.note_on(note, velocity);
                    }
                }
                Command::NoteOff { track, note } => {
                    if let Some(processor) = self.track_processor(track) {
                        processor.note_off(note);
                    }
                }
            }
        }

        // The sound card's buffer can be any size, so split it into blocks we can handle.
        // A loop's end splits a block too: up to the end, then on from the start.
        for mut block in buffer.chunks_mut(MAX_BLOCK * channels) {
            while !block.is_empty() {
                let frames = block.len() / channels;
                let loop_end = self.frames_until_loop_end().filter(|&n| n <= frames);
                let (now, rest) = block.split_at_mut(loop_end.unwrap_or(frames) * channels);
                self.process_block(now, channels);
                if loop_end.is_some() {
                    self.jump_to_loop_start();
                }
                block = rest;
            }
        }

        self.position
            .store(self.transport.position, Ordering::Relaxed);
    }

    /// The processor a track plays, if it plays one.
    fn track_processor(&mut self, track: usize) -> Option<&mut Box<dyn Processor>> {
        match self.tracks.get(track)?.source {
            Source::Slot(slot) => self.slots.get_mut(slot)?.as_mut(),
            _ => None,
        }
    }

    /// Sends something back to the main thread to be freed.
    fn throw_away(&mut self, garbage: Garbage) {
        if let Err(rtrb::PushError::Full(garbage)) = self.garbage.push(garbage) {
            // Never free on the audio thread. Leaking is the lesser evil.
            std::mem::forget(garbage);
        }
    }

    /// Renders one block of at most `MAX_BLOCK` frames.
    fn process_block(&mut self, block: &mut [f32], channels: usize) {
        let frames = block.len() / channels;
        let start = self.transport.position;
        self.fill_declick(frames);

        // 1. Every track renders the whole block into its own buffers. Notes due inside the
        //    block split it: everything up to a note is rendered first, so it starts on the
        //    exact frame.
        let mut done = 0;
        if self.transport.playing {
            let end = start + frames as u64;
            let first = self
                .sequence
                .partition_point(|e| self.transport.frame_of(e.tick) < start);
            for index in first..self.sequence.len() {
                let event = self.sequence[index];
                let at = self.transport.frame_of(event.tick);
                if at >= end {
                    break;
                }
                let at = (at - start) as usize;
                if at > done {
                    self.render_tracks(done..at, start);
                    done = at;
                }
                self.play(event);
            }
        }
        self.render_tracks(done..frames, start);
        let sample_rate = self.transport.sample_rate as f32;
        for (index, track) in self.tracks.iter().enumerate() {
            if let (Some(meter), Some(level)) =
                (self.meters.get_mut(index), self.levels.track(index))
            {
                meter.measure(
                    &track.left[..frames],
                    &track.right[..frames],
                    sample_rate,
                    level,
                );
            }
        }

        // 2. Mix the tracks into the master bus, and run the master's effects on it.
        let (master_left, master_right) = (
            &mut self.master_left[..frames],
            &mut self.master_right[..frames],
        );
        master_left.fill(0.0);
        master_right.fill(0.0);
        for track in &self.tracks {
            for i in 0..frames {
                master_left[i] += track.left[i];
                master_right[i] += track.right[i];
            }
        }
        run_chain(
            &self.master_inserts,
            &mut self.slots,
            master_left,
            master_right,
        );
        widen(master_left, master_right, self.master_width);

        // 3. The master fader, then the metronome (which stays out of the effects), frame by
        //    frame into the sound card's buffer.
        let (left_gain, right_gain) = self.master_gains();
        let mut master = Sums::default();
        for (i, frame) in block.chunks_mut(channels).enumerate() {
            let mut left = self.master_left[i] * left_gain;
            let mut right = self.master_right[i] * right_gain;

            if self.transport.playing {
                if self.metronome && self.transport.is_on_beat() {
                    let click = self.click.next_sample() * 0.2;
                    left += click;
                    right += click;
                }
                self.transport.position += 1;
            }
            if self.master_muted {
                (left, right) = (0.0, 0.0);
            }
            master.add(left, right);
            write_frame(frame, left, right);
        }
        self.master_meter
            .report(&master, sample_rate, self.levels.master());
    }

    /// The master fader and balance, for the left and right sides. Balance, not the
    /// tracks' pan: the mix is already stereo, so the centre leaves both sides as they are,
    /// and turning right only turns the left side down.
    fn master_gains(&self) -> (f32, f32) {
        let pan = self.master_pan.clamp(-1.0, 1.0);
        let left = if pan > 0.0 { 1.0 - pan } else { 1.0 };
        let right = if pan < 0.0 { 1.0 + pan } else { 1.0 };
        (self.master_gain * left, self.master_gain * right)
    }

    /// How many frames until the loop's end, if it's looping and playback hasn't passed the
    /// end. Never 0: at the end, it has already jumped.
    fn frames_until_loop_end(&self) -> Option<usize> {
        let (start, end) = self.loop_range?;
        let end = self.transport.frame_of(end);
        // A loop too short to hold a single frame would jump forever.
        if !self.transport.playing || self.transport.frame_of(start) >= end {
            return None;
        }
        let position = self.transport.position;
        // Starting after the end plays straight on.
        (position < end).then(|| (end - position) as usize)
    }

    /// Back to the loop's start, releasing the notes that were sounding.
    fn jump_to_loop_start(&mut self) {
        if let Some((start, _)) = self.loop_range {
            self.release_held_notes();
            self.transport.position = self.transport.frame_of(start);
            self.since_jump = 0;
        }
    }

    /// Works out the safety fades for a block: in, just after playback started or jumped, and
    /// out, just before the loop's end. Without them, audio cut off there would click.
    fn fill_declick(&mut self, frames: usize) {
        let fade = self.transport.sample_rate * EDGE_FADE;
        let until_loop_end = self.frames_until_loop_end();
        for (i, gain) in self.declick[..frames].iter_mut().enumerate() {
            let fade_in = (self.since_jump + i as u64) as f64 / fade;
            let fade_out = until_loop_end.map_or(1.0, |end| end.saturating_sub(i) as f64 / fade);
            *gain = fade_in.min(fade_out).min(1.0) as f32;
        }
        if self.transport.playing {
            self.since_jump = (self.since_jump + frames as u64).min(fade.ceil() as u64);
        }
        // Stopped: just the fade out after Stop, if it's still going.
        self.tail_position = None;
        if !self.transport.playing
            && let Some((position, left)) = self.stop_tail
        {
            for (i, gain) in self.declick[..frames].iter_mut().enumerate() {
                *gain = (left.saturating_sub(i as u64) as f64 / fade).min(1.0) as f32;
            }
            self.tail_position = Some(position);
            let played = (frames as u64).min(left);
            self.stop_tail = (left > played).then_some((position + played, left - played));
        }
    }

    /// Renders the frames in `range` of the block starting at timeline frame `start`, on
    /// every track.
    fn render_tracks(&mut self, range: Range<usize>, start: u64) {
        let timeline = Timeline {
            position: if self.transport.playing {
                Some(start + range.start as u64)
            } else {
                self.tail_position.map(|p| p + range.start as u64)
            },
            transport: &self.transport,
            fade: (self.transport.sample_rate * EDGE_FADE) as f32,
            declick: &self.declick,
        };
        for track in &mut self.tracks {
            track.render(range.clone(), &timeline, &mut self.slots);
        }
    }

    /// Starts or ends a note from the sequence.
    fn play(&mut self, event: NoteEvent) {
        let Some(Source::Slot(slot)) = self.tracks.get(event.track).map(|t| &t.source) else {
            return;
        };
        let slot = *slot;
        let (Some(held), Some(Some(processor))) =
            (self.held.get_mut(slot), self.slots.get_mut(slot))
        else {
            return;
        };
        let Some(bit) = 1_u128.checked_shl(event.pitch.into()) else {
            return; // not a MIDI note number
        };
        match event.velocity {
            Some(velocity) => {
                // Already sounding (overlapping notes of one pitch): restart it.
                if *held & bit != 0 {
                    processor.note_off(event.pitch);
                }
                processor.note_on(event.pitch, velocity);
                *held |= bit;
            }
            None if *held & bit != 0 => {
                processor.note_off(event.pitch);
                *held &= !bit;
            }
            None => {}
        }
    }

    /// Ends every note the sequence started.
    fn release_held_notes(&mut self) {
        for (slot, held) in self.held.iter_mut().enumerate() {
            if let Some(Some(processor)) = self.slots.get_mut(slot) {
                while *held != 0 {
                    processor.note_off(held.trailing_zeros() as u8);
                    *held &= *held - 1; // clear the lowest bit
                }
            }
            *held = 0;
        }
    }

    /// Drops the record of a slot's held notes, without releasing them: for a processor
    /// that is leaving anyway.
    fn forget_held_notes(&mut self, slot: usize) {
        if let Some(held) = self.held.get_mut(slot) {
            *held = 0;
        }
    }

    pub fn render(&mut self, frames: usize, channels: usize) -> Vec<f32> {
        let mut buffer = vec![0.0; frames * channels];
        for block in buffer.chunks_mut(512 * channels) {
            self.process(block, channels);
        }
        buffer
    }
}

fn write_frame(frame: &mut [f32], left: f32, right: f32) {
    match frame {
        [mono] => *mono = (left + right) * 0.5,
        [l, r, rest @ ..] => {
            *l = left;
            *r = right;
            rest.fill(0.0);
        }
        [] => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[global_allocator]
    static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

    #[test]
    fn starts_at_zero_and_stays_in_range() {
        let mut sine = Sine::new(440.0, 48_000.0);
        assert_eq!(sine.next_sample(), 0.0);
        for _ in 0..48_000 {
            let s = sine.next_sample();
            assert!((-1.0..=1.0).contains(&s));
        }
    }

    #[test]
    fn produces_the_right_pitch() {
        let mut sine = Sine::new(440.0, 48_000.0);
        let mut previous = sine.next_sample();
        let mut cycles = 0;

        for _ in 1..48_000 {
            let current = sine.next_sample();
            if previous < 0.0 && current >= 0.0 {
                cycles += 1;
            }
            previous = current;
        }

        assert!(
            (439..=441).contains(&cycles),
            "expected about 440 cycles, got {cycles}"
        );
    }

    #[test]
    fn render_fills_both_channels_equally() {
        let (mut engine, mut handle) = Engine::new(48_000.0);

        handle.send(Command::SetMetronome(true)).unwrap();
        handle.send(Command::Play).unwrap();

        let audio = engine.render(48_000, 2);

        assert_eq!(audio.len(), 96_000);
        assert!(audio.iter().any(|&s| s != 0.0), "output is silent");
        for frame in audio.chunks(2) {
            assert_eq!(frame[0], frame[1]);
        }
    }

    #[test]
    fn metronome_beeps_once_per_beat() {
        let (mut engine, mut handle) = Engine::new(48_000.0);

        handle.send(Command::SetMetronome(true)).unwrap();
        handle.send(Command::Play).unwrap();

        let audio = engine.render(96_000, 1);

        let mut beeps = 0;
        let mut was_silent = true;
        for &sample in &audio {
            let silent = sample == 0.0;
            if was_silent && !silent {
                beeps += 1;
            }
            was_silent = silent;
        }
        assert_eq!(beeps, 4);
    }

    #[test]
    fn swapped_out_tracks_come_back_to_be_freed() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let new_tracks = vec![Track::new(Source::Sine(Sine::new(220.0, 48_000.0)))];
        handle.send(Command::SetTracks(new_tracks)).unwrap();

        engine.render(512, 2);

        assert_eq!(engine.tracks.len(), 1);
        assert!(
            handle.garbage.pop().is_ok(),
            "old tracks were not sent back"
        );
    }

    #[test]
    fn process_never_allocates() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let mut buffer = vec![0.0; 512 * 2];
        let tracks = |n: usize| {
            (0..n)
                .map(|_| Track::new(Source::Sine(Sine::new(220.0, 48_000.0))))
                .collect::<Vec<_>>()
        };

        handle.send(Command::Play).unwrap();
        handle.send(Command::SetTracks(tracks(2))).unwrap();
        handle
            .send(Command::SetGain {
                track: 0,
                gain: 0.5,
            })
            .unwrap();
        handle
            .send(Command::SetMute {
                track: 1,
                muted: true,
            })
            .unwrap();
        assert_no_alloc::assert_no_alloc(|| engine.process(&mut buffer, 2));

        handle.send(Command::SetTracks(tracks(3))).unwrap();
        assert_no_alloc::assert_no_alloc(|| engine.process(&mut buffer, 2));

        // Swapping sequences, and playing their notes, doesn't allocate either.
        let synth = synth_track(&mut handle, 0);
        // With effects on the track and on the master, one of them bypassed.
        put(&mut handle, 1, Utility::new(0.5));
        put(&mut handle, 2, Utility::new(0.5));
        let bypassed = Insert {
            slot: 1,
            bypassed: true,
        };
        let synth = synth.with_inserts(vec![insert(1), bypassed]);
        handle.send(Command::SetTracks(vec![synth])).unwrap();
        handle
            .send(Command::SetMasterInserts(vec![insert(2)]))
            .unwrap();
        let note = |tick, velocity| NoteEvent {
            tick,
            track: 0,
            pitch: 60,
            velocity,
        };
        let sequence = vec![note(1_000, Some(1.0)), note(1_100, None)];
        handle.send(Command::SetSequence(sequence)).unwrap();
        for _ in 0..200 {
            assert_no_alloc::assert_no_alloc(|| engine.process(&mut buffer, 2));
        }

        // Audio clips, with their fades and a loop's, don't either.
        let clip = AudioClip::new(vec![1.0; 48_000 * 2].into(), 0, 100, 40_000);
        let audio = Track::new(Source::Audio(vec![clip]));
        handle.send(Command::SetTracks(vec![audio])).unwrap();
        handle.send(Command::SetLoop(Some((0, 960)))).unwrap();
        handle.send(Command::Locate(480)).unwrap();
        for _ in 0..200 {
            assert_no_alloc::assert_no_alloc(|| engine.process(&mut buffer, 2));
        }
        handle.send(Command::Stop).unwrap();
        for _ in 0..3 {
            assert_no_alloc::assert_no_alloc(|| engine.process(&mut buffer, 2));
        }

        handle.collect_garbage(|_| {});
    }

    /// At 120 BPM and 48 kHz a beat is 24,000 frames, and 4 ms is 192.
    const BEAT: usize = 24_000;
    const FADE: usize = 192;
    /// What a full-scale sample becomes with the pan in the centre.
    const CENTRE: f32 = std::f32::consts::FRAC_1_SQRT_2;

    /// An engine playing one audio track with these clips, at full volume.
    fn audio_engine(clips: Vec<AudioClip>) -> (Engine, EngineHandle) {
        let (engine, mut handle) = Engine::new(48_000.0);
        let track = Track::new(Source::Audio(clips)).with_gain(1.0);
        handle.send(Command::SetTracks(vec![track])).unwrap();
        (engine, handle)
    }

    /// `frames` frames of full-scale audio.
    fn full(frames: usize) -> Arc<[f32]> {
        vec![1.0; frames * 2].into()
    }

    #[test]
    fn an_audio_clip_starts_on_its_tick_and_fades_at_its_edges() {
        let clip = AudioClip::new(full(48_000), TICKS_PER_BEAT, 0, 10_000);
        let (mut engine, mut handle) = audio_engine(vec![clip]);
        handle.send(Command::Play).unwrap();

        let audio = engine.render(BEAT + 12_000, 2);
        let left = |frame: usize| audio[frame * 2];

        assert_eq!(left(BEAT - 1), 0.0, "sound before the clip");
        assert_eq!(left(BEAT), 0.0, "the fade in starts from silence");
        assert!(
            (left(BEAT + FADE / 2) - CENTRE / 2.0).abs() < 0.01,
            "half way in"
        );
        assert!((left(BEAT + FADE) - CENTRE).abs() < 1e-6, "full after 4 ms");
        assert!(left(BEAT + 10_000 - 1) < 0.01, "faded out at the end");
        assert_eq!(left(BEAT + 10_000), 0.0, "sound after the clip");
    }

    #[test]
    fn a_trimmed_clip_plays_from_its_offset() {
        // Each frame's value is its place in the audio, so we can see which one plays.
        let samples: Arc<[f32]> = (0..20_000).flat_map(|n| [n as f32; 2]).collect();
        let clip = AudioClip::new(samples, 0, 1_000, 5_000);
        let (mut engine, mut handle) = audio_engine(vec![clip]);
        handle.send(Command::Play).unwrap();

        let audio = engine.render(6_000, 2);

        assert!((audio[500 * 2] - 1_500.0 * CENTRE).abs() < 0.1);
    }

    #[test]
    fn a_clip_stays_on_its_bar_when_the_tempo_changes() {
        let clip = AudioClip::new(full(48_000), TICKS_PER_BEAT, 0, 10_000);
        let (mut engine, mut handle) = audio_engine(vec![clip]);
        handle.send(Command::SetTempo(60.0)).unwrap(); // a beat is now a second
        handle.send(Command::Play).unwrap();

        let audio = engine.render(48_000 + 1_000, 2);

        assert_eq!(audio[(48_000 - 1) * 2], 0.0);
        assert!(audio[(48_000 + FADE) * 2] > 0.7);
    }

    #[test]
    fn playing_from_the_middle_of_a_clip_fades_in() {
        let (mut engine, mut handle) =
            audio_engine(vec![AudioClip::new(full(96_000), 0, 0, 96_000)]);
        handle.send(Command::Locate(TICKS_PER_BEAT)).unwrap();
        handle.send(Command::Play).unwrap();

        let audio = engine.render(1_000, 2);

        assert_eq!(audio[0], 0.0, "no jump straight to full volume");
        assert!((audio[FADE * 2] - CENTRE).abs() < 1e-6);
    }

    #[test]
    fn a_loop_fades_out_before_its_end_and_in_after_the_jump() {
        let (mut engine, mut handle) =
            audio_engine(vec![AudioClip::new(full(96_000), 0, 0, 96_000)]);
        handle
            .send(Command::SetLoop(Some((TICKS_PER_BEAT, TICKS_PER_BEAT * 2))))
            .unwrap();
        handle.send(Command::Locate(TICKS_PER_BEAT)).unwrap();
        handle.send(Command::Play).unwrap();

        let audio = engine.render(BEAT + 1_000, 2);
        let left = |frame: usize| audio[frame * 2];

        assert!(
            (left(BEAT - FADE - 10) - CENTRE).abs() < 1e-6,
            "full before the fade"
        );
        assert!(left(BEAT - 1) < 0.01, "faded out by the loop's end");
        assert_eq!(left(BEAT), 0.0, "and in again from the start");
        assert!((left(BEAT + FADE) - CENTRE).abs() < 1e-6);
    }

    #[test]
    fn stopping_fades_the_audio_out_instead_of_cutting_it() {
        let (mut engine, mut handle) =
            audio_engine(vec![AudioClip::new(full(96_000), 0, 0, 96_000)]);
        handle.send(Command::Play).unwrap();
        engine.render(1_000, 2);
        handle.send(Command::Stop).unwrap();
        handle.send(Command::Locate(0)).unwrap(); // the app sends this with Stop

        let audio = engine.render(1_000, 2);
        let left = |frame: usize| audio[frame * 2];

        assert!((left(0) - CENTRE).abs() < 1e-6, "no sudden drop to silence");
        assert!((left(FADE / 2) - CENTRE / 2.0).abs() < 0.01, "half way out");
        assert!(left(FADE - 1) < 0.01);
        assert!(
            audio[FADE * 2..].iter().all(|&s| s == 0.0),
            "silent after 4 ms"
        );
    }

    #[test]
    fn nothing_plays_from_audio_clips_while_stopped() {
        let (mut engine, _handle) = audio_engine(vec![AudioClip::new(full(48_000), 0, 0, 48_000)]);
        assert!(engine.render(2_000, 2).iter().all(|&s| s == 0.0));
    }

    #[test]
    fn gain_scales_the_output() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let samples: Arc<[f32]> = vec![1.0; 10_000 * 2].into();
        let clip =
            Track::new(Source::Audio(vec![AudioClip::new(samples, 0, 0, 10_000)])).with_gain(0.5);
        handle.send(Command::SetTracks(vec![clip])).unwrap();
        handle.send(Command::Play).unwrap();

        let audio = engine.render(5_000, 2);

        // Check after the metronome beep (frames 0–2,400).
        // A center pan gives each side cos(45°) ≈ 0.707, times the 0.5 gain.
        let expected = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((audio[4_000 * 2] - expected).abs() < 1e-6);
    }

    /// A track of constant 1.0 samples, long enough for any test.
    fn loud_clip() -> Track {
        let samples: Arc<[f32]> = vec![1.0; 200_000 * 2].into();
        Track::new(Source::Audio(vec![AudioClip::new(samples, 0, 0, 200_000)]))
    }

    #[test]
    fn a_muted_track_is_silent_and_can_be_unmuted() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle.send(Command::SetTracks(vec![loud_clip()])).unwrap();
        handle.send(Command::Play).unwrap();
        handle
            .send(Command::SetMute {
                track: 0,
                muted: true,
            })
            .unwrap();

        // Check after the metronome beep (frames 0–2,400).
        let audio = engine.render(4_096, 2);
        assert_eq!(audio[4_000 * 2], 0.0, "muted, yet it plays");

        handle
            .send(Command::SetMute {
                track: 0,
                muted: false,
            })
            .unwrap();
        let audio = engine.render(512, 2);
        assert!(audio[0] > 0.0, "unmuted, yet it's silent");
    }

    #[test]
    fn meters_report_each_track_and_the_master() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let quiet = loud_clip().with_gain(0.5);
        handle
            .send(Command::SetTracks(vec![quiet, loud_clip().with_gain(1.0)]))
            .unwrap();
        handle.send(Command::Play).unwrap();

        engine.render(144_000, 2); // 3 seconds: the averages settle
        let levels = handle.levels();

        // A centre pan gives each side cos(45°) ≈ 0.707 of the gain.
        let side = std::f32::consts::FRAC_1_SQRT_2;
        let rms = |level: &Level| level.rms();
        assert!((rms(levels.track(0).unwrap()) - 0.5 * side).abs() < 1e-3);
        assert!((rms(levels.track(1).unwrap()) - side).abs() < 1e-3);
        assert!((rms(levels.master()) - 1.5 * side).abs() < 1e-2);
        assert!(levels.track(0).unwrap().take_peak() > 0.0);
        assert_eq!(rms(levels.track(2).unwrap()), 0.0, "no such track");
    }

    #[test]
    fn the_master_gain_scales_the_output_and_its_meter() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let clip = loud_clip().with_gain(1.0);
        handle.send(Command::SetTracks(vec![clip])).unwrap();
        handle.send(Command::SetMasterGain(0.5)).unwrap();
        handle.send(Command::Play).unwrap();

        let audio = engine.render(144_000, 2);

        let side = std::f32::consts::FRAC_1_SQRT_2;
        // Long after the first beep, between two beeps.
        assert!((audio[30_000 * 2] - 0.5 * side).abs() < 1e-6);
        assert!(
            (handle.levels().track(0).unwrap().rms() - side).abs() < 1e-3,
            "the track meter is before the master fader"
        );
    }

    #[test]
    fn the_master_balance_and_mute() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle
            .send(Command::SetTracks(vec![loud_clip().with_gain(1.0)]))
            .unwrap();
        handle.send(Command::SetMasterPan(0.5)).unwrap();
        handle.send(Command::Play).unwrap();
        let audio = engine.render(48_000, 2);
        let side = std::f32::consts::FRAC_1_SQRT_2;
        let (left, right) = (audio[30_000 * 2], audio[30_000 * 2 + 1]);
        assert!(
            (left - 0.5 * side).abs() < 1e-6,
            "turning right halves the left"
        );
        assert!((right - side).abs() < 1e-6, "and leaves the right as it is");

        handle.send(Command::SetMasterMute(true)).unwrap();
        let audio = engine.render(48_000, 2);
        assert!(audio.iter().all(|s| *s == 0.0), "muted, nothing comes out");
    }

    #[test]
    fn width_scales_the_difference_between_the_sides() {
        let (mut left, mut right) = ([1.0, 0.5], [0.0, 0.5]);
        widen(&mut left, &mut right, 0.0);
        assert_eq!((left, right), ([0.5, 0.5], [0.5, 0.5]), "0 is mono");

        let (mut left, mut right) = ([1.0], [0.0]);
        widen(&mut left, &mut right, 2.0);
        assert_eq!((left, right), ([1.5], [-0.5]), "2 doubles the sides");
    }

    #[test]
    fn the_master_width_runs_on_the_mix() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let hard_left = loud_clip().with_gain(1.0).with_pan(-1.0);
        handle.send(Command::SetTracks(vec![hard_left])).unwrap();
        handle.send(Command::SetMasterWidth(0.0)).unwrap();
        handle.send(Command::Play).unwrap();
        let audio = engine.render(48_000, 2);
        let (left, right) = (audio[30_000 * 2], audio[30_000 * 2 + 1]);
        assert!((left - 0.5).abs() < 1e-6 && (right - 0.5).abs() < 1e-6);
    }

    /// An effect that adds a fixed amount to every sample, so the order of a chain shows.
    struct Offset(f32);

    impl Processor for Offset {
        fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
            for sample in left.iter_mut().chain(right.iter_mut()) {
                *sample += self.0;
            }
        }
    }

    fn put(handle: &mut EngineHandle, slot: usize, processor: impl Processor + 'static) {
        handle
            .send(Command::SetSlot {
                slot,
                processor: Box::new(processor),
            })
            .unwrap();
    }

    fn insert(slot: usize) -> Insert {
        Insert {
            slot,
            bypassed: false,
        }
    }

    /// The left channel at frame 30,000: well after the first beep, before the next.
    fn left_after_the_beep(engine: &mut Engine) -> f32 {
        engine.render(30_001, 2)[30_000 * 2]
    }

    #[test]
    fn inserts_run_in_order_before_the_fader() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        put(&mut handle, 0, Offset(1.0));
        put(&mut handle, 1, Utility::new(0.5));
        let clip = loud_clip()
            .with_gain(1.0)
            .with_inserts(vec![insert(0), insert(1)]);
        handle.send(Command::SetTracks(vec![clip])).unwrap();
        handle.send(Command::Play).unwrap();

        // (1 + 1) × 0.5, then the centre pan's cos(45°). The other order would give 1.5.
        let expected = std::f32::consts::FRAC_1_SQRT_2;
        assert!((left_after_the_beep(&mut engine) - expected).abs() < 1e-6);
    }

    #[test]
    fn a_bypassed_insert_lets_the_sound_through() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        put(&mut handle, 0, Utility::new(0.0));
        let bypassed = Insert {
            slot: 0,
            bypassed: true,
        };
        let clip = loud_clip().with_gain(1.0).with_inserts(vec![bypassed]);
        handle.send(Command::SetTracks(vec![clip])).unwrap();
        handle.send(Command::Play).unwrap();

        let expected = std::f32::consts::FRAC_1_SQRT_2;
        assert!((left_after_the_beep(&mut engine) - expected).abs() < 1e-6);
    }

    #[test]
    fn master_inserts_run_on_the_whole_mix() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        put(&mut handle, 0, Utility::new(0.5));
        let tracks = vec![loud_clip().with_gain(1.0), loud_clip().with_gain(1.0)];
        handle.send(Command::SetTracks(tracks)).unwrap();
        handle
            .send(Command::SetMasterInserts(vec![insert(0)]))
            .unwrap();
        handle.send(Command::Play).unwrap();

        // Two tracks of cos(45°) each, halved.
        let expected = std::f32::consts::FRAC_1_SQRT_2;
        assert!((left_after_the_beep(&mut engine) - expected).abs() < 1e-6);
    }

    #[test]
    fn an_insert_in_an_empty_slot_is_skipped() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let clip = loud_clip().with_gain(1.0).with_inserts(vec![insert(5)]);
        handle.send(Command::SetTracks(vec![clip])).unwrap();
        handle.send(Command::Play).unwrap();

        let expected = std::f32::consts::FRAC_1_SQRT_2;
        assert!((left_after_the_beep(&mut engine) - expected).abs() < 1e-6);
    }

    #[test]
    fn a_muted_track_reads_silent() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let muted = loud_clip().with_mute(true);
        handle.send(Command::SetTracks(vec![muted])).unwrap();
        handle.send(Command::Play).unwrap();

        engine.render(4_800, 2);

        assert_eq!(handle.levels().track(0).unwrap().rms(), 0.0);
    }

    #[test]
    fn a_removed_tracks_meter_goes_back_to_zero() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle
            .send(Command::SetTracks(vec![loud_clip(), loud_clip()]))
            .unwrap();
        handle.send(Command::Play).unwrap();
        engine.render(4_800, 2);

        handle.send(Command::SetTracks(vec![loud_clip()])).unwrap();
        engine.render(512, 2);

        let gone = handle.levels().track(1).unwrap();
        assert_eq!((gone.rms(), gone.take_peak()), (0.0, 0.0));
        assert!(handle.levels().track(0).unwrap().rms() > 0.0);
    }

    #[test]
    fn position_is_reported_to_the_handle() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle.send(Command::Play).unwrap();

        engine.render(1_000, 2);

        assert_eq!(handle.position(), 1_000);
    }

    #[test]
    fn note_numbers_map_to_frequencies() {
        assert_eq!(note_to_frequency(69), 440.0);
        assert!((note_to_frequency(81) - 880.0).abs() < 1e-3); // one octave up
    }

    #[test]
    fn synth_goes_silent_after_note_off() {
        let mut synth = Synth::new(48_000.0);
        synth.note_on(60, 1.0);
        let sound: Vec<f32> = (0..1_000).map(|_| synth.next_sample()).collect();
        assert!(sound.iter().any(|&s| s != 0.0), "note didn't play");

        synth.note_off(60);
        for _ in 0..1_000 {
            synth.next_sample(); // longer than the 5 ms fade (240 samples)
        }
        assert_eq!(synth.next_sample(), 0.0);
        assert!(
            synth.voices.iter().all(|v| v.note.is_none()),
            "voice not freed"
        );
    }

    #[test]
    fn synth_track_plays_notes_even_when_stopped() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let synth = synth_track(&mut handle, 0);
        handle.send(Command::SetTracks(vec![synth])).unwrap();
        handle
            .send(Command::NoteOn {
                track: 0,
                note: 60,
                velocity: 1.0,
            })
            .unwrap();

        let audio = engine.render(1_000, 2); // no Play command

        assert!(audio.iter().any(|&s| s != 0.0), "synth was silent");
    }

    #[test]
    fn big_buffers_are_split_into_blocks_without_allocating() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let synth = synth_track(&mut handle, 0);
        handle.send(Command::SetTracks(vec![synth])).unwrap();
        handle.send(Command::Play).unwrap();
        handle
            .send(Command::NoteOn {
                track: 0,
                note: 60,
                velocity: 1.0,
            })
            .unwrap();

        // 4.5 blocks' worth of stereo frames, as a sound card might ask for.
        let frames = MAX_BLOCK * 4 + MAX_BLOCK / 2;
        let mut buffer = vec![0.0; frames * 2];
        assert_no_alloc::assert_no_alloc(|| engine.process(&mut buffer, 2));

        assert_eq!(handle.position(), frames as u64);
        let last_block = &buffer[MAX_BLOCK * 4 * 2..];
        assert!(
            last_block.iter().any(|&s| s != 0.0),
            "last partial block is silent"
        );
        handle.collect_garbage(|_| {});
    }

    /// Puts a synth into `slot` and returns a track that plays it.
    fn synth_track(handle: &mut EngineHandle, slot: usize) -> Track {
        let synth = Box::new(Synth::new(48_000.0));
        handle
            .send(Command::SetSlot {
                slot,
                processor: synth,
            })
            .unwrap();
        Track::new(Source::Slot(slot))
    }

    /// What a [`Recorder`] heard: (frame, pitch, true for note on).
    type Heard = std::sync::Arc<std::sync::Mutex<Vec<(u64, u8, bool)>>>;

    /// A processor that writes down every note it gets, and on which frame.
    struct Recorder {
        frames: u64,
        heard: Heard,
    }

    impl Processor for Recorder {
        fn note_on(&mut self, note: u8, _velocity: f32) {
            self.heard.lock().unwrap().push((self.frames, note, true));
        }
        fn note_off(&mut self, note: u8) {
            self.heard.lock().unwrap().push((self.frames, note, false));
        }
        fn process(&mut self, left: &mut [f32], _right: &mut [f32]) {
            self.frames += left.len() as u64;
        }
    }

    /// An engine with one track, playing a [`Recorder`] in slot 0.
    fn recording_engine() -> (Engine, EngineHandle, Heard) {
        let (engine, mut handle) = Engine::new(48_000.0);
        let heard = Heard::default();
        let recorder = Recorder {
            frames: 0,
            heard: Heard::clone(&heard),
        };
        handle
            .send(Command::SetSlot {
                slot: 0,
                processor: Box::new(recorder),
            })
            .unwrap();
        handle
            .send(Command::SetTracks(vec![Track::new(Source::Slot(0))]))
            .unwrap();
        (engine, handle, heard)
    }

    fn on(tick: i64, pitch: u8) -> NoteEvent {
        NoteEvent {
            tick,
            track: 0,
            pitch,
            velocity: Some(1.0),
        }
    }

    fn off(tick: i64, pitch: u8) -> NoteEvent {
        NoteEvent {
            tick,
            track: 0,
            pitch,
            velocity: None,
        }
    }

    #[test]
    fn sequenced_notes_start_and_end_on_the_exact_frame() {
        let (mut engine, mut handle, heard) = recording_engine();
        // At 120 BPM and 48 kHz a beat is 24,000 frames. Neither time is on a block edge.
        let sequence = vec![on(TICKS_PER_BEAT, 60), off(TICKS_PER_BEAT * 3 / 2, 60)];
        handle.send(Command::SetSequence(sequence)).unwrap();
        handle.send(Command::Play).unwrap();

        engine.render(48_000, 2);

        assert_eq!(
            *heard.lock().unwrap(),
            [(24_000, 60, true), (36_000, 60, false)]
        );
    }

    #[test]
    fn nothing_plays_while_stopped() {
        let (mut engine, mut handle, heard) = recording_engine();
        handle.send(Command::SetSequence(vec![on(0, 60)])).unwrap();

        engine.render(4_800, 2);

        assert!(heard.lock().unwrap().is_empty());
    }

    #[test]
    fn stopping_releases_the_notes_that_are_sounding() {
        let (mut engine, mut handle, heard) = recording_engine();
        let sequence = vec![on(0, 60), on(0, 64), off(TICKS_PER_BEAT * 8, 60)];
        handle.send(Command::SetSequence(sequence)).unwrap();
        handle.send(Command::Play).unwrap();
        engine.render(1_024, 2);

        handle.send(Command::Stop).unwrap();
        engine.render(512, 2);

        let heard = heard.lock().unwrap();
        assert!(heard.contains(&(1_024, 60, false)), "{heard:?}");
        assert!(heard.contains(&(1_024, 64, false)), "{heard:?}");
    }

    #[test]
    fn a_new_sequence_releases_the_old_ones_notes() {
        let (mut engine, mut handle, heard) = recording_engine();
        let sequence = vec![on(0, 60), off(TICKS_PER_BEAT * 8, 60)];
        handle.send(Command::SetSequence(sequence)).unwrap();
        handle.send(Command::Play).unwrap();
        engine.render(1_024, 2);

        handle.send(Command::SetSequence(Vec::new())).unwrap();
        engine.render(512, 2);

        assert_eq!(*heard.lock().unwrap(), [(0, 60, true), (1_024, 60, false)]);
    }

    #[test]
    fn a_repeated_note_ends_before_it_starts_again() {
        let (mut engine, mut handle, heard) = recording_engine();
        let beat = TICKS_PER_BEAT;
        let sequence = vec![on(0, 60), off(beat, 60), on(beat, 60), off(2 * beat, 60)];
        handle.send(Command::SetSequence(sequence)).unwrap();
        handle.send(Command::Play).unwrap();

        engine.render(60_000, 2);

        let heard = heard.lock().unwrap();
        let ons = heard.iter().filter(|(_, _, on)| *on).count();
        assert_eq!(ons, 2);
        assert_eq!(heard[1..3], [(24_000, 60, false), (24_000, 60, true)]);
    }

    #[test]
    fn the_metronome_starts_off() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle.send(Command::Play).unwrap();

        let audio = engine.render(4_800, 2);

        assert!(audio.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn stop_stays_where_it_stopped_and_locate_moves() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle.send(Command::Play).unwrap();
        engine.render(1_000, 2);
        handle.send(Command::Stop).unwrap();
        engine.render(512, 2);
        assert_eq!(handle.position(), 1_000);

        handle.send(Command::Locate(TICKS_PER_BEAT)).unwrap();
        engine.render(512, 2);
        assert_eq!(handle.position(), 24_000, "one beat at 120 BPM");
    }

    #[test]
    fn locating_releases_the_notes_that_are_sounding() {
        let (mut engine, mut handle, heard) = recording_engine();
        let sequence = vec![on(0, 60), off(TICKS_PER_BEAT * 8, 60)];
        handle.send(Command::SetSequence(sequence)).unwrap();
        handle.send(Command::Play).unwrap();
        engine.render(1_024, 2);

        handle.send(Command::Locate(TICKS_PER_BEAT * 4)).unwrap();
        engine.render(512, 2);

        assert_eq!(heard.lock().unwrap()[1], (1_024, 60, false));
    }

    #[test]
    fn a_loop_plays_its_notes_again_and_releases_them_at_the_end() {
        let (mut engine, mut handle, heard) = recording_engine();
        // A note held past the loop's end.
        let sequence = vec![on(0, 60), off(TICKS_PER_BEAT * 2, 60)];
        handle.send(Command::SetSequence(sequence)).unwrap();
        handle
            .send(Command::SetLoop(Some((0, TICKS_PER_BEAT))))
            .unwrap();
        handle.send(Command::Play).unwrap();

        engine.render(60_000, 2); // two and a half times round

        assert_eq!(
            *heard.lock().unwrap(),
            [
                (0, 60, true),
                (24_000, 60, false),
                (24_000, 60, true),
                (48_000, 60, false),
                (48_000, 60, true),
            ]
        );
        assert_eq!(handle.position(), 12_000, "halfway round the third time");
    }

    #[test]
    fn playback_after_the_loop_end_carries_on() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle
            .send(Command::SetLoop(Some((0, TICKS_PER_BEAT))))
            .unwrap();
        handle.send(Command::Locate(TICKS_PER_BEAT * 2)).unwrap();
        handle.send(Command::Play).unwrap();

        engine.render(24_000, 2);

        assert_eq!(handle.position(), 72_000);
    }

    #[test]
    fn processors_survive_a_track_rebuild() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let track = synth_track(&mut handle, 0);
        handle.send(Command::SetTracks(vec![track])).unwrap();
        handle
            .send(Command::NoteOn {
                track: 0,
                note: 60,
                velocity: 1.0,
            })
            .unwrap();
        engine.render(1_000, 2);

        // Rebuild the track list, pointing at the same slot. No new synth is sent.
        let rebuilt = vec![Track::new(Source::Slot(0))];
        handle.send(Command::SetTracks(rebuilt)).unwrap();
        let audio = engine.render(1_000, 2);

        // The note is still held, so the same synth keeps sounding.
        assert!(
            audio.iter().any(|&s| s != 0.0),
            "the synth was lost in the rebuild"
        );
    }

    #[test]
    fn a_replaced_processor_comes_back_to_be_freed() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        synth_track(&mut handle, 0);
        synth_track(&mut handle, 0); // replaces the first synth
        engine.render(512, 2);

        assert!(
            matches!(handle.garbage.pop(), Ok(Garbage::Processor { .. })),
            "the old synth was not sent back"
        );
    }

    #[test]
    fn a_bad_slot_number_sends_the_processor_straight_back() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        synth_track(&mut handle, MAX_SLOTS + 1);
        engine.render(512, 2);

        assert!(matches!(
            handle.garbage.pop(),
            Ok(Garbage::Processor { .. })
        ));
    }

    #[test]
    fn clearing_a_slot_returns_its_processor_and_reports_the_slot() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        synth_track(&mut handle, 3);
        engine.render(512, 2);

        handle.send(Command::ClearSlot { slot: 3 }).unwrap();
        engine.render(512, 2);

        let mut freed = Vec::new();
        handle.collect_garbage(|slot| freed.push(slot));
        assert_eq!(freed, vec![3]);
        assert!(engine.slots[3].is_none(), "the slot was not emptied");
    }
}
