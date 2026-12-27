use cpal::SampleFormat;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use foss_daw_engine::Sine;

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

    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _| {
            for frame in data.chunks_mut(channels) {
                let sample = sine.next_sample() * 0.2;
                frame.fill(sample);
            }
        },
        |err| eprintln!("audio error: {err}"),
        None,
    )?;

    stream.play()?;
    println!("Playing 440 Hz for 2 seconds...");
    std::thread::sleep(std::time::Duration::from_secs(2));
    Ok(())
}
