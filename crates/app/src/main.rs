use cpal::SampleFormat;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use foss_daw_engine::{Clip, Command, Engine, Sine, Source, Track};
use std::sync::Arc;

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

enum SourceSettings {
    Sine { frequency: f32 },
    Clip { samples: Arc<[f32]>, start: u64 },
}

struct TrackSettings {
    source: SourceSettings,
    gain: f32,
    pan: f32,
}

struct Project {
    sample_rate: f32,
    tempo: f64,
    tracks: Vec<TrackSettings>,
}

fn build_tracks(tracks: &[TrackSettings], sample_rate: f32) -> Vec<Track> {
    tracks
        .iter()
        .map(|s| {
            let source = match &s.source {
                SourceSettings::Sine { frequency } => {
                    Source::Sine(Sine::new(*frequency, sample_rate))
                }
                SourceSettings::Clip { samples, start } => {
                    Source::Clip(Clip::new(Arc::clone(samples), *start))
                }
            };
            Track::new(source).with_gain(s.gain).with_pan(s.pan)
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

fn parse_command(input: &str, project: &mut Project) -> Result<Command, String> {
    let words: Vec<&str> = input.split_whitespace().collect();
    match words.as_slice() {
        ["play"] => Ok(Command::Play),
        ["stop"] => Ok(Command::Stop),
        ["bpm", bpm] => Ok(Command::SetTempo(parse(bpm)?)),
        ["add", frequency] => {
            project.tracks.push(TrackSettings {
                source: SourceSettings::Sine {
                    frequency: parse(frequency)?,
                },
                gain: 0.2,
                pan: 0.0,
            });
            Ok(Command::SetTracks(build_tracks(
                &project.tracks,
                project.sample_rate,
            )))
        }
        ["gain", track, gain] => {
            let track = track_index(track, &project.tracks)?;
            let gain = parse(gain)?;
            project.tracks[track].gain = gain;
            Ok(Command::SetGain { track, gain })
        }
        ["pan", track, pan] => {
            let track = track_index(track, &project.tracks)?;
            let pan = parse(pan)?;
            project.tracks[track].pan = pan;
            Ok(Command::SetPan { track, pan })
        }
        ["clip", path, beat] => {
            let beat: f64 = parse(beat)?;
            let samples = load_wav(path, project.sample_rate as u32).map_err(|e| e.to_string())?;
            let start = (beat * 60.0 / project.tempo * project.sample_rate as f64) as u64;
            project.tracks.push(TrackSettings {
                source: SourceSettings::Clip { samples, start },
                gain: 1.0,
                pan: 0.0,
            });
            Ok(Command::SetTracks(build_tracks(
                &project.tracks,
                project.sample_rate,
            )))
        }
        _ => Err(format!("unknown command: {input}")),
    }
}

fn load_wav(path: &str, sample_rate: u32) -> Result<Arc<[f32]>, Box<dyn std::error::Error>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();

    if spec.sample_rate != sample_rate {
        return Err(format!(
            "{path} is {} Hz, but the engine runs at {sample_rate} Hz",
            spec.sample_rate
        )
        .into());
    }

    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let max = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max))
                .collect::<Result<_, _>>()?
        }
    };

    let stereo: Vec<f32> = match spec.channels {
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        2 => samples,
        n => {
            return Err(
                format!("{path} has {n} channels; only mono and stereo are supported").into(),
            );
        }
    };
    Ok(stereo.into())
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

    let mut project = Project {
        sample_rate: config.sample_rate as f32,
        tempo: 120.0,
        tracks: Vec::new(),
    };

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
        handle.collect_garbage();
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_a_mono_wav_as_stereo() {
        let path = std::env::temp_dir().join("foss-daw-mono-test.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for sample in [0_i16, 16_384, -16_384] {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();

        let samples = load_wav(path.to_str().unwrap(), 48_000).unwrap();
        assert_eq!(&samples[..], &[0.0, 0.0, 0.5, 0.5, -0.5, -0.5]);
    }
}
