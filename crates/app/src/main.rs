use cpal::SampleFormat;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use foss_daw_engine::{Command, Engine, EngineHandle};
use foss_daw_ui_kit::Theme;
mod audio_file;
mod project;
mod ui;
use project::Project;

fn list_output_devices(host: &cpal::Host) -> Result<(), Box<dyn std::error::Error>> {
    for device in host.output_devices()? {
        let id = device
            .id()
            .map_or("unkown id".to_string(), |id| id.to_string());
        let name = device
            .description()
            .map_or("no description".to_string(), |d| d.to_string());
        println!("{id} {name}");
    }
    Ok(())
}

fn arg_value(name: &str) -> Option<String> {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if arg == name {
            return args.next();
        }
    }
    None
}

fn render_to_wav(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let sample_rate = 48_000;
    let channels = 2;

    let (mut engine, mut handle) = Engine::new(48_000.0);
    handle.send(Command::SetMetronome(true))?; // the click is all it renders
    handle.send(Command::Play)?;

    let audio = engine.render(sample_rate as usize * 2, channels);

    let spec = hound::WavSpec {
        channels: channels as u16,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for sample in audio {
        writer.write_sample(sample)?;
    }
    writer.finalize()?;

    println!("Rendered 2 seconds to {path}");
    Ok(())
}

fn parse<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("not a number: {text}"))
}

fn track_index(text: &str, project: &Project) -> Result<usize, String> {
    let number: usize = parse(text)?;
    if number == 0 || number > project.tracks().len() {
        return Err(format!("no track {number}"));
    }
    Ok(number - 1)
}

fn parse_command(input: &str, project: &mut Project) -> Result<Command, String> {
    let words: Vec<&str> = input.split_whitespace().collect();
    match words.as_slice() {
        ["play"] => Ok(Command::Play),
        ["stop"] => Ok(Command::Stop),
        ["bpm", bpm] => Ok(project.set_tempo(parse(bpm)?)),
        ["add", frequency] => Ok(project.add_sine(parse(frequency)?)),
        ["clip", path, beat] => {
            let beat: f64 = parse(beat)?;
            let start = (beat * foss_daw_engine::TICKS_PER_BEAT as f64).round() as i64;
            project.add_audio_file(path, start)
        }
        ["gain", track, gain] => {
            let track = track_index(track, project)?;
            Ok(project.set_gain(track, parse(gain)?))
        }
        ["pan", track, pan] => {
            let track = track_index(track, project)?;
            Ok(project.set_pan(track, parse(pan)?))
        }
        _ => Err(format!("unknown command: {input}")),
    }
}

/// Plays a note through the first plugin in a `.clap` or `.vst3` file and saves it to
/// `plugin-test.wav`, then checks saving, loading and removing it.
fn plugin_test(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let sample_rate = 48_000;
    let plugins = foss_daw_plugin_host::list_plugins(path)?;
    let plugin = plugins.first().ok_or("no plugins in this file")?;
    println!("Playing middle C through {} ...", plugin.name);

    // Load it the same way the UI's "Add plugin track" button does.
    // The project keeps the plugin's main-thread half alive while the engine plays it.
    let (mut engine, mut handle) = Engine::new(sample_rate as f32);
    let mut project = Project::new(sample_rate as f32);
    for command in project.add_plugin(path)? {
        handle.send(command)?;
    }
    handle.send(Command::NoteOn {
        track: 0,
        note: 60,
        velocity: 0.8,
    })?;
    // 1.5 seconds of the held note, then release it and let it ring out for half a second.
    let mut audio = engine.render(sample_rate as usize * 3 / 2, 2);
    handle.send(Command::NoteOff { track: 0, note: 60 })?;
    audio.extend(engine.render(sample_rate as usize / 2, 2));

    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create("plugin-test.wav", spec)?;
    for sample in &audio {
        writer.write_sample(*sample)?;
    }
    writer.finalize()?;

    let peak = audio.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
    println!("Wrote plugin-test.wav (peak level {peak:.3})");

    // Save the project and load it back over itself, like the UI's Save and Load buttons.
    let project_file = std::env::temp_dir().join("foss-daw-plugin-test.fdaw");
    let project_file = project_file.to_string_lossy();
    let state_before = project
        .plugin_state(0)?
        .ok_or("the plugin has no settings to save")?;
    let warnings = project.save(&project_file)?;
    let loaded = project.load(&project_file)?;
    for command in loaded.commands {
        handle.send(command)?;
    }
    engine.render(512, 2);
    handle.collect_garbage(|slot| project.slot_freed(slot));
    if let Some(warning) = warnings.iter().chain(&loaded.warnings).next() {
        return Err(warning.clone().into());
    }
    // The reloaded plugin is a fresh copy. Its settings must match the old one's exactly.
    let state_after = project
        .plugin_state(0)?
        .ok_or("the reloaded plugin has no settings")?;
    if state_after != state_before {
        return Err("the plugin's settings changed in the save/load round trip".into());
    }
    println!(
        "Saved and loaded the project: {} track(s), {}, settings identical ({} bytes)",
        project.tracks().len(),
        project.tracks()[0].name,
        state_before.len()
    );

    // Remove the track, the same way the UI's "Remove" button does, and check the
    // plugin is shut down: processor handed back first, then its main-thread half dropped.
    for command in project.remove_track(0) {
        handle.send(command)?;
    }
    engine.render(512, 2);
    handle.collect_garbage(|slot| project.slot_freed(slot));
    if project.has_plugins() {
        return Err("the plugin was not shut down after removing its track".into());
    }
    println!("Removed the plugin track; the plugin shut down cleanly.");
    Ok(())
}

/// Opens a plugin's editor for a few seconds, keeping it running, then closes it.
fn editor_test(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let sample_rate = 48_000.0;
    let (mut engine, mut handle) = Engine::new(sample_rate);
    let mut project = Project::new(sample_rate);
    for command in project.add_plugin(path)? {
        handle.send(command)?;
    }
    engine.render(512, 2);

    project.toggle_editor(0)?;
    println!(
        "Editor open for {}. It closes in 3 seconds.",
        project.tracks()[0].name
    );
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(3) && project.is_editor_open(0) {
        project.poll_plugins();
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    if !project.is_editor_open(0) {
        return Err("the editor closed by itself".into());
    }
    project.toggle_editor(0)?;
    if project.is_editor_open(0) {
        return Err("the editor didn't close".into());
    }
    println!("Editor closed cleanly.");
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(path) = arg_value("--render") {
        return render_to_wav(&path);
    }
    if let Some(path) = arg_value("--plugin-test") {
        return plugin_test(&path);
    }
    if let Some(path) = arg_value("--editor-test") {
        return editor_test(&path);
    }
    if let Some(path) = arg_value("--write-theme") {
        // A starting point for your own theme: edit the file, then run with --theme.
        std::fs::write(&path, Theme::default().to_json())?;
        println!("Wrote the default theme to {path}");
        return Ok(());
    }
    let theme = match arg_value("--theme") {
        Some(name) if name == "dark" => Theme::dark(),
        Some(path) => Theme::from_json(&std::fs::read_to_string(&path)?)?,
        None => Theme::default(),
    };
    if let Some(path) = arg_value("--list-plugins") {
        for plugin in foss_daw_plugin_host::list_plugins(&path)? {
            println!("{}  ({})", plugin.name, plugin.id);
        }
        return Ok(());
    }

    let host = cpal::default_host();
    if std::env::args().any(|arg| arg == "--list-devices") {
        return list_output_devices(&host);
    }

    let device = match arg_value("--device") {
        Some(id) => host.device_by_id(&id.parse()?).ok_or("device not found")?,
        None => host
            .default_output_device()
            .ok_or("no output device found")?,
    };
    let supported = device.default_output_config()?;

    if supported.sample_format() != SampleFormat::F32 {
        return Err(format!("unsupported sample format {}", supported.sample_format()).into());
    }

    let mut config: cpal::StreamConfig = supported.into();
    if let Some(rate) = arg_value("--sample-rate") {
        config.sample_rate = rate.parse()?;
    }
    if let Some(size) = arg_value("--buffer-size") {
        config.buffer_size = cpal::BufferSize::Fixed(size.parse()?);
    }
    println!(
        "Using {} Hz, {} channels, buffer {:?}",
        config.sample_rate, config.channels, config.buffer_size
    );

    let channels = config.channels as usize;

    let (mut engine, handle) = Engine::new(config.sample_rate as f32);

    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _| engine.process(data, channels),
        |err| eprintln!("audio error: {err}"),
        None,
    )?;

    stream.play()?;

    let project = Project::new(config.sample_rate as f32);

    if std::env::args().any(|arg| arg == "--terminal") {
        run_terminal(project, handle)
    } else {
        ui::run(project, handle, theme)
    }
}

fn run_terminal(
    mut project: Project,
    mut handle: EngineHandle,
) -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "Commands: play, stop, bpm <n>, add <frequency>, gain <track> <0-1>, pan <track> <-1..1>, q"
    );

    for line in std::io::stdin().lines() {
        let line = line?;
        let input = line.trim();
        if input == "q" {
            break;
        }

        match parse_command(input, &mut project) {
            Ok(command) => {
                if let Err(err) = handle.send(command) {
                    eprintln!("{err}");
                }
            }
            Err(err) => eprintln!("{err}"),
        }
        handle.collect_garbage(|slot| project.slot_freed(slot));
        project.poll_plugins();
    }

    Ok(())
}
