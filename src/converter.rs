use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use hound::{SampleFormat, WavSpec, WavWriter};
use minimp3::{Decoder, Error as Mp3Error};

use crate::audio;
use crate::models::{AudioOptions, BitDepth};

#[derive(Debug)]
pub enum ConversionError {
    Io(std::io::Error),
    Mp3Decode(String),
    WavWrite(String),
    Resample(String),
    EmptyFile,
}

impl std::fmt::Display for ConversionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "IO error: {}", e),
            Self::Mp3Decode(e) => write!(f, "MP3 decode error: {}", e),
            Self::WavWrite(e) => write!(f, "WAV write error: {}", e),
            Self::Resample(e) => write!(f, "Resample error: {}", e),
            Self::EmptyFile => write!(f, "Empty or invalid MP3 file"),
        }
    }
}

impl std::error::Error for ConversionError {}

impl From<std::io::Error> for ConversionError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<hound::Error> for ConversionError {
    fn from(e: hound::Error) -> Self {
        Self::WavWrite(e.to_string())
    }
}

/// Decode an MP3 file and return (interleaved i16 samples, sample_rate, channels).
fn decode_mp3(path: &Path) -> Result<(Vec<i16>, u32, u16), ConversionError> {
    let file = File::open(path)?;
    let mut decoder = Decoder::new(BufReader::new(file));

    let mut all_samples: Vec<i16> = Vec::new();
    let mut source_rate: Option<i32> = None;
    let mut source_channels: Option<usize> = None;

    loop {
        match decoder.next_frame() {
            Ok(frame) => {
                if source_rate.is_none() {
                    source_rate = Some(frame.sample_rate);
                    source_channels = Some(frame.channels);
                }
                all_samples.extend_from_slice(&frame.data);
            }
            Err(Mp3Error::Eof) => break,
            Err(e) => return Err(ConversionError::Mp3Decode(format!("{:?}", e))),
        }
    }

    let rate = source_rate.ok_or(ConversionError::EmptyFile)? as u32;
    let channels = source_channels.unwrap_or(2) as u16;

    if all_samples.is_empty() {
        return Err(ConversionError::EmptyFile);
    }

    Ok((all_samples, rate, channels))
}

/// Write processed f32 samples to a WAV file.
fn write_wav(
    path: &Path,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    bit_depth: &BitDepth,
) -> Result<(), ConversionError> {
    let spec = WavSpec {
        channels,
        sample_rate,
        bits_per_sample: bit_depth.bits_per_sample(),
        sample_format: if bit_depth.is_float() {
            SampleFormat::Float
        } else {
            SampleFormat::Int
        },
    };

    let mut writer = WavWriter::create(path, spec)?;

    match bit_depth {
        BitDepth::I16 => {
            for &s in samples {
                let v = (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
                writer.write_sample(v)?;
            }
        }
        BitDepth::I24 => {
            for &s in samples {
                let v = (s * 8_388_607.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                writer.write_sample(v)?;
            }
        }
        BitDepth::I32 => {
            for &s in samples {
                let v = (s * 2_147_483_647.0)
                    .round()
                    .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32;
                writer.write_sample(v)?;
            }
        }
        BitDepth::F32 => {
            for &s in samples {
                writer.write_sample(s)?;
            }
        }
    }

    writer.finalize()?;
    Ok(())
}

/// Convert a single MP3 file to WAV with the given audio options.
pub fn convert_file(
    input: &Path,
    output: &Path,
    options: &AudioOptions,
) -> Result<(), ConversionError> {
    // 1. Decode MP3
    let (raw_samples, source_rate, source_channels) = decode_mp3(input)?;

    // 2. Convert i16 → f32 (normalized to -1.0..1.0)
    let samples_f32: Vec<f32> = raw_samples.iter().map(|&s| s as f32 / 32768.0).collect();

    // 3. Deinterleave
    let mut channels = audio::deinterleave(&samples_f32, source_channels as usize);

    // 4. Channel conversion
    let target_channels = options.channels.unwrap_or(source_channels);
    if target_channels != source_channels {
        channels = audio::convert_channels(&channels, target_channels as usize);
    }

    // 5. Resample
    let target_rate = options.sample_rate.unwrap_or(source_rate);
    if target_rate != source_rate {
        channels =
            audio::resample(&channels, source_rate, target_rate).map_err(ConversionError::Resample)?;
    }

    // 6. Volume adjustment
    if (options.volume - 1.0).abs() > f32::EPSILON {
        for ch in &mut channels {
            audio::apply_volume(ch, options.volume);
        }
    }

    // 7. Interleave
    let final_samples = audio::interleave(&channels);

    // 8. Write WAV
    write_wav(output, &final_samples, target_rate, target_channels, &options.bit_depth)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::BitDepth;

    #[test]
    fn test_write_wav_i16() {
        let dir = std::env::temp_dir();
        let path = dir.join("test_write_i16.wav");

        let samples: Vec<f32> = (0..1000)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44100.0).sin())
            .collect();

        write_wav(&path, &samples, 44100, 1, &BitDepth::I16).unwrap();

        // Verify by reading back
        let reader = hound::WavReader::open(&path).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.channels, 1);
        assert_eq!(spec.sample_rate, 44100);
        assert_eq!(spec.bits_per_sample, 16);
        assert_eq!(spec.sample_format, SampleFormat::Int);
        assert_eq!(reader.len(), 1000);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn test_write_wav_f32() {
        let dir = std::env::temp_dir();
        let path = dir.join("test_write_f32.wav");

        let samples: Vec<f32> = vec![0.0, 0.5, -0.5, 1.0, -1.0];

        write_wav(&path, &samples, 48000, 1, &BitDepth::F32).unwrap();

        let reader = hound::WavReader::open(&path).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.bits_per_sample, 32);
        assert_eq!(spec.sample_format, SampleFormat::Float);
        assert_eq!(spec.sample_rate, 48000);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn test_write_wav_24bit() {
        let dir = std::env::temp_dir();
        let path = dir.join("test_write_i24.wav");

        let samples: Vec<f32> = vec![0.0, 0.5, -0.5];
        write_wav(&path, &samples, 44100, 1, &BitDepth::I24).unwrap();

        let reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().bits_per_sample, 24);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn test_decode_mp3_nonexistent() {
        let result = decode_mp3(Path::new("nonexistent.mp3"));
        assert!(result.is_err());
    }

    #[test]
    fn test_conversion_error_display() {
        let e = ConversionError::EmptyFile;
        assert_eq!(format!("{}", e), "Empty or invalid MP3 file");

        let e = ConversionError::Resample("test error".to_string());
        assert!(format!("{}", e).contains("test error"));
    }
}
