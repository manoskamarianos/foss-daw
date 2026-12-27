use cpal::SampleFormat;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use foss_daw_engine::{Command, Sine, command_queue};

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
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
    let mut sine = Sine::new(440.0, config.sample_rate as f32);

    let (mut commands, mut receiver) = command_queue(64);

    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _| {
            while let Ok(command) = receiver.pop() {
                match command {
                    Command::SetFrequency(frequency) => sine.set_frequency(frequency),
                }
            }
            for frame in data.chunks_mut(channels) {
                let sample = sine.next_sample() * 0.2;
                frame.fill(sample);
            }
        },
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

        match input.parse::<f32>() {
            Ok(frequency) if frequency > 0.0 => {
                if commands.push(Command::SetFrequency(frequency)).is_err() {
                    eprintln!("command queue is full");
                }
            }
            _ => eprintln!("not a valid frequency: {input}"),
        }
    }
    Ok(())
}
