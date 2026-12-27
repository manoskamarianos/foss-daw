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

struct TrackSettings {
    frequency: f32,
    gain: f32,
    pan: f32,
}

fn build_tracks(tracks: &[TrackSettings], sample_rate: f32) -> Vec<Track> {
    tracks
        .iter()
        .map(|s| {
            Track::new(Sine::new(s.frequency, sample_rate))
                .with_gain(s.gain)
                .with_pan(s.pan)
        })
        .collect()
}

fn parse<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("not a number: {text}"))
}

fn track_index(text: &str, tracks: &[TrackSettings]) -> Result<usize, String> {
    let number: usize = parse(text)?;
    if number == 0 || number > tracks.len() {
        return Err(format!("no track {number}"));
    }
    Ok(number - 1)
}

fn parse_command(
    input: &str,
    tracks: &mut Vec<TrackSettings>,
    sample_rate: f32,
) -> Result<Command, String> {
    let words: Vec<&str> = input.split_whitespace().collect();
    match words.as_slice() {
        ["play"] => Ok(Command::Play),
        ["stop"] => Ok(Command::Stop),
        ["bpm", bpm] => Ok(Command::SetTempo(parse(bpm)?)),
        ["add", frequency] => {
            tracks.push(TrackSettings {
                frequency: parse(frequency)?,
                gain: 0.2,
                pan: 0.0,
            });
            Ok(Command::SetTracks(build_tracks(tracks, sample_rate)))
        }
        ["gain", track, gain] => {
            let track = track_index(track, tracks)?;
            let gain = parse(gain)?;
            tracks[track].gain = gain;
            Ok(Command::SetGain { track, gain })
        }
        ["pan", track, pan] => {
            let track = track_index(track, tracks)?;
            let pan = parse(pan)?;
            tracks[track].pan = pan;
            Ok(Command::SetPan { track, pan })
        }
        _ => Err(format!("unknown command: {input}")),
    }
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

    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _| engine.process(data, channels),
        |err| eprintln!("audio error: {err}"),
        None,
    )?;

    stream.play()?;

    let sample_rate = config.sample_rate as f32;
    let mut tracks = Vec::new();

    println!(
        "Commands: play, stop, bpm <n>, add <frequency>, gain <track> <0-1>, pan <track> <-1..1>, q"
    );

    for line in std::io::stdin().lines() {
        let line = line?;
        let input = line.trim();
        if input == "q" {
            break;
        }

        match parse_command(input, &mut tracks, sample_rate) {
            Ok(command) => {
                if let Err(err) = handle.send(command) {
                    eprintln!("{err}");
                }
            }
            Err(err) => eprintln!("{err}"),
        }
        handle.collect_garbage();
    }

    Ok(())
}
