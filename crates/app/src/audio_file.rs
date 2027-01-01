//! Reading audio files: WAV, FLAC, MP3 and OGG Vorbis.
//!
//! Every file comes out the same way: stereo, interleaved (left, right, left, right…), at the
//! engine's sample rate. A file recorded at another rate is converted here, once, in high
//! quality, so playback never has to.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};
use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Decoded audio, as it is in the file.
struct Decoded {
    /// Interleaved samples.
    samples: Vec<f32>,
    channels: usize,
    sample_rate: u32,
}

/// Reads an audio file, as stereo at `sample_rate`.
pub fn load(path: &str, sample_rate: u32) -> Result<Arc<[f32]>, String> {
    let decoded = decode(path).map_err(|e| format!("couldn't read {path}: {e}"))?;
    let stereo = to_stereo(decoded.samples, decoded.channels)
        .map_err(|e| format!("couldn't read {path}: {e}"))?;
    let stereo = if decoded.sample_rate == sample_rate {
        stereo
    } else {
        resample(&stereo, decoded.sample_rate, sample_rate)
            .map_err(|e| format!("couldn't convert {path} to {sample_rate} Hz: {e}"))?
    };
    Ok(stereo.into())
}

fn decode(path: &str) -> Result<Decoded, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = Path::new(path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(extension);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|_| "not an audio file this app can read (WAV, FLAC, MP3 or OGG)".to_string())?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("the file has no audio in it")?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("the file has no audio in it")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| e.to_string())?;

    let mut samples = Vec::new();
    let mut chunk = Vec::new();
    let mut shape = None; // (channels, sample rate), from the first decoded chunk
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.to_string()),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                let spec = audio.spec();
                shape.get_or_insert((spec.channels().count(), spec.rate()));
                chunk.resize(audio.samples_interleaved(), 0.0);
                audio.copy_to_slice_interleaved(&mut chunk);
                samples.extend_from_slice(&chunk);
            }
            // A damaged bit of the file: skip it, as players do.
            Err(Error::DecodeError(_)) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let (channels, sample_rate) = shape.ok_or("the file has no audio in it")?;
    Ok(Decoded {
        samples,
        channels,
        sample_rate,
    })
}

/// Mono plays on both sides; stereo stays as it is.
fn to_stereo(samples: Vec<f32>, channels: usize) -> Result<Vec<f32>, String> {
    match channels {
        1 => Ok(samples.iter().flat_map(|&s| [s, s]).collect()),
        2 => Ok(samples),
        n => Err(format!(
            "it has {n} channels; only mono and stereo are supported"
        )),
    }
}

/// Converts interleaved stereo from one sample rate to another.
fn resample(stereo: &[f32], from: u32, to: u32) -> Result<Vec<f32>, String> {
    const CHANNELS: usize = 2;
    let frames = stereo.len() / CHANNELS;
    let mut resampler =
        Fft::<f32>::new(from as usize, to as usize, 1024, CHANNELS, FixedSync::Both)
            .map_err(|e| e.to_string())?;
    let input = InterleavedSlice::new(stereo, CHANNELS, frames).map_err(|e| e.to_string())?;
    let capacity = resampler.process_all_needed_output_len(frames);
    let mut output = vec![0.0; capacity * CHANNELS];
    let mut adapter =
        InterleavedSlice::new_mut(&mut output, CHANNELS, capacity).map_err(|e| e.to_string())?;
    let (_, produced) = resampler
        .process_all_into_buffer(&input, &mut adapter, frames, None)
        .map_err(|e| e.to_string())?;
    output.truncate(produced * CHANNELS);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a sine to a WAV file in a temporary folder, and returns its path.
    fn sine_wav(name: &str, sample_rate: u32, channels: u16, seconds: f32) -> String {
        let dir = std::env::temp_dir().join("foss-daw-audio-file-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let spec = hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        let frames = (sample_rate as f32 * seconds) as usize;
        for n in 0..frames {
            let t = n as f32 / sample_rate as f32;
            let value = (0.5 * (t * 440.0 * std::f32::consts::TAU).sin() * i16::MAX as f32) as i16;
            for _ in 0..channels {
                writer.write_sample(value).unwrap();
            }
        }
        writer.finalize().unwrap();
        path.to_str().unwrap().to_string()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn mono_is_played_on_both_sides() {
        let path = sine_wav("mono.wav", 48_000, 1, 0.1);
        let samples = load(&path, 48_000).unwrap();
        assert_eq!(samples.len(), 4_800 * 2);
        assert!(samples.chunks(2).all(|f| f[0] == f[1]));
    }

    #[test]
    fn another_sample_rate_is_converted_on_load() {
        let path = sine_wav("44k.wav", 44_100, 2, 1.0);
        let samples = load(&path, 48_000).unwrap();

        let frames = samples.len() / 2;
        assert!(
            (47_900..=48_100).contains(&frames),
            "one second at 48 kHz, got {frames} frames"
        );
        // Same loudness after converting: a 0.5 sine is about 0.354 RMS. Leave the edges out.
        let middle = &samples[samples.len() / 4..samples.len() * 3 / 4];
        assert!((rms(middle) - 0.354).abs() < 0.01, "rms {}", rms(middle));
    }

    #[test]
    fn a_file_that_isnt_audio_is_refused() {
        let dir = std::env::temp_dir().join("foss-daw-audio-file-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("not-audio.wav");
        std::fs::write(&path, "hello").unwrap();

        let error = load(path.to_str().unwrap(), 48_000).unwrap_err();
        assert!(error.contains("not an audio file"), "{error}");
    }

    #[test]
    fn a_missing_file_says_so() {
        let error = load("/no/such/file.wav", 48_000).unwrap_err();
        assert!(error.contains("/no/such/file.wav"), "{error}");
    }
}
