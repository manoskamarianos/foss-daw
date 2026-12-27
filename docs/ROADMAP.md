# Roadmap

An open-source DAW with a pattern-based workflow, built in Rust. Goals: robust, extendable, compatible with every major OS and plugin format, with a great UI. Built-in plugins are not a goal at first.

## 1. The core principle

A DAW is two programs that talk to each other:

- **The audio engine** runs on a real-time thread. It must never block, allocate memory or take locks, because any of those can cause audio dropouts.
- **The UI and app** hold the project data, undo history, file loading and editing.

They talk only through lock-free message queues. Keeping them strictly separate from day one is what makes the result robust (UI hangs can't cause dropouts) and extendable (the UI could even be swapped later).

## 2. Key technology choices

| Area | Recommendation | Why |
|---|---|---|
| Audio I/O | **cpal** | Covers ALSA, JACK, CoreAudio, WASAPI and ASIO. PipeWire works through its JACK/ALSA compatibility. |
| Real-time safety | **rtrb** (lock-free ring buffer), **assert_no_alloc** in debug builds | Catches memory allocation on the audio thread early |
| Plugin hosting, first | **CLAP** via **clack-host** | An open standard, Rust-friendly, modern |
| Plugin hosting, second | **VST3** via the `vst3` bindings crate | Most plugins on the market. The SDK has been MIT-licensed since late 2025. |
| Later | LV2 (Linux), AU (macOS) | For full OS compatibility |
| MIDI | **midir** | Works on every OS |
| Project files | **serde** with a version number in the format | Old projects must keep loading forever |
| UI | See section 3 | The biggest decision |

**Plugin window constraint:** plugins draw their own editor windows inside a window the host gives them (HWND, NSView or X11). The UI toolkit must provide native window handles (`raw-window-handle`). On Linux, most plugin GUIs need X11, so plan to run under XWayland at first.

## 3. The UI decision

A great DAW UI is mostly custom widgets: piano roll, playlist, mixer, knobs and waveforms. Standard toolkit widgets cover only menus, dialogs and the browser. Options:

- **vizia:** built for audio apps, styled with CSS, reasonably fast. A good balance.
- **egui:** the fastest way to get going, but hard to make look truly polished.
- **Custom rendering on wgpu, with vello for vector graphics:** the most control and the best possible result, but a lot more work.

Recommendation: prototype in **egui** or **vizia** to get the engine working, and keep the UI code in its own crate. Once the engine is solid, decide whether to invest in a custom renderer. The project should have its own visual identity: borrowing workflow ideas (pattern-based sequencing) is fine, copying another DAW's look is not.

## 4. Project layout (Cargo workspace)

```
crates/
  engine/        audio graph, transport, real-time processing (no UI deps)
  plugin-host/   CLAP/VST3 hosting behind one common trait
  project/       data model, serialization, undo/redo (command pattern)
  audio-io/      cpal/midir wrappers
  ui/            all the UI code
  app/           the binary that wires everything together
```

The `plugin-host` trait is the extension point. Every plugin format becomes one implementation of it.

## 5. Phased roadmap

### Phase 0: foundations (weeks)

- Repo setup: `main`, CI, workspace layout
- Play a sine wave through cpal, with settings for audio device, buffer size and sample rate
- Lock-free UI↔engine messaging

### Phase 1: minimal engine

- Transport: play, stop, tempo, position
- Audio graph with tracks, gain, pan and a master bus
- Load and play audio clips
- Offline render to WAV (this also becomes the testing tool)

### Phase 2: plugin hosting

- CLAP instruments and effects, including their editor windows
- MIDI input feeding instruments
- Save and restore plugin state in projects
- Then VST3

### Phase 3: the pattern-based workflow

- Channel rack and step sequencer
- Piano roll
- Patterns, and a playlist that arranges them
- Mixer with inserts and sends
- Undo/redo for everything

### Phase 4: robustness

- Automation
- Plugin delay compensation
- **Run plugins in a separate process**, so a crashing plugin can't take down the DAW. Not needed on day one, but design the plugin-host trait so it can be added later.
- Crash recovery and autosave

### Phase 5: polish and compatibility

- The final UI, themes, HiDPI support, accessibility
- LV2 and AU, and packaging for all three operating systems
- Contributor docs, once a community forms

## 6. Things to decide early

- **License:** GPLv3 keeps all forks open (LMMS, Ardour and Zrythm use it). MIT or Apache-2.0 is more permissive. Decide before anyone else contributes, because changing it later requires every contributor's agreement.
- **Testing:** use offline renders compared against reference files ("null tests"). They catch audio regressions automatically in CI.

## 7. Projects worth studying

- **Meadowlark:** a Rust DAW whose author wrote openly about the hard parts. Its spin-off crates are worth a look.
- **LMMS:** an open-source DAW with a pattern-based workflow, useful for features and their pitfalls.
- **Ardour and Zrythm:** mature examples of open-source engine design.

This is a multi-year project. The most common way DAW projects fail is building UI before the engine is solid. Phases 0 to 2 are where the project lives or dies.
