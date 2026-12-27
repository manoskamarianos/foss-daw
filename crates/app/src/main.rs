use cpal::SampleFormat;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use foss_daw_engine::{Command, Sine, command_queue};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("no output device found")?;
    let supported = device.default_output_config()?;

    if supported.sample_format() != SampleFormat::F32 {
        return Err(format!("unsupported sample format {}", supported.sample_format()).into());
    }

    let config: cpal::StreamConfig = supported.into();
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
