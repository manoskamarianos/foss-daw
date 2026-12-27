use cpal::SampleFormat;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use foss_daw_engine::{Command, Engine, Sine, Track};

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(path) = arg_value("--render") {
        return render_to_wav(&path);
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

    let (mut engine, mut handle) = Engine::new(48_000.0);

    let sample_rate = config.sample_rate as f32;
    engine.add_track(Track::new(Sine::new(220.0, sample_rate)).with_pan(-1.0));
    engine.add_track(Track::new(Sine::new(330.0, sample_rate)).with_pan(1.0));

    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _| engine.process(data, channels),
        |err| eprintln!("audio error: {err}"),
        None,
    )?;

    stream.play()?;

    for line in std::io::stdin().lines() {
        let line = line?;
        let input = line.trim();
        if input == "q" {
            break;
        }
        let command = if input == "play" {
            Command::Play
        } else if input == "stop" {
            Command::Stop
        } else if let Some(bpm) = input.strip_prefix("bpm ") {
            match bpm.parse::<f64>() {
                Ok(bpm) if bpm > 0.0 => Command::SetTempo(bpm),
                _ => {
                    eprintln!("not a valid tempo: {bpm}");
                    continue;
                }
            }
        } else {
            match input.parse::<f32>() {
                Ok(frequency) if frequency > 0.0 => Command::SetFrequency(frequency),
                _ => {
                    eprintln!("unknown command: {input}");
                    continue;
                }
            }
        };

        if let Err(err) = handle.send(command) {
            eprintln!("{err}");
        }
        handle.collect_garbage();
    }

    Ok(())
}
