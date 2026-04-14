use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use hound::{SampleFormat, WavSpec, WavWriter};
use minimp3::{Decoder, Error as Mp3Error};

use crate::audio;
use crate::models::{AudioOptions, Encoding, SampleBits};

// ── 쉐이프드 디더링 ────────────────────────────────────────
/// TPDF 노이즈 + 3-tap E-가중 노이즈 쉐이핑 상태.
/// 채널당 하나씩 생성하여 채널 간 오차 피드백 교차를 주의한다.
struct DitherState {
    rng: u64,
    /// 양자화 오차 피드백 버퍼 (3-tap)
    err: [f64; 3],
}

impl DitherState {
    fn new(seed: u64) -> Self {
        // 시드 보증: 0이면 xorshift와 구분되는 값으로 대체
        let rng = if seed == 0 { 0x6C62_272E_07BB_0142 } else { seed };
        Self { rng, err: [0.0; 3] }
    }

    /// xorshift64 PRNG → [0.0, 1.0)
    fn next_f64(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        // 53-bit mantissa
        (self.rng >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    /// TPDF 디더 노이즈: 삼각 분포 [-1.0, 1.0)
    fn tpdf(&mut self) -> f64 {
        self.next_f64() - self.next_f64()
    }

    /// 쉐이프드 디더링 적용 후 정수 반올림.
    /// `max_pos`: 양의 최대값 (e.g. 32767.0), `max_neg`: 음의 최대값 (e.g. -32768.0)
    ///
    /// E-가중 노이즈 쉐이핑 계수 (3-tap):
    ///   h = [1.623, -0.982, 0.109]  (Wannamaker-inspired, general-purpose)
    fn apply(&mut self, sample: f32, max_pos: f64, max_neg: f64) -> f64 {
        const H: [f64; 3] = [1.623, -0.982, 0.109];
        let target = sample as f64 * max_pos;
        // 노이즈 쉐이핑: 오차를 고주파로 푸시
        let ns = target + H[0] * self.err[0] + H[1] * self.err[1] + H[2] * self.err[2];
        // 디더링 후 반올림
        let q = (ns + self.tpdf()).round().clamp(max_neg, max_pos);
        // 오차 업데이트 (타겟 기준)
        self.err[2] = self.err[1];
        self.err[1] = self.err[0];
        self.err[0] = target - q;
        q
    }
}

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
/// IEEE Float 인코딩을 선택하면 sample_bits 값에 관계없이 항상 32비트로 기록됩니다.
/// `dither`: PCM 인코딩 시 쉐이프드 디더링 적용 (채널당 독립된 DitherState 사용)
fn write_wav(
    path: &Path,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    encoding: Encoding,
    sample_bits: SampleBits,
    dither: bool,
) -> Result<(), ConversionError> {
    let (bits_per_sample, sample_format) = match encoding {
        Encoding::IeeeFloat => (32u16, SampleFormat::Float),
        Encoding::Pcm       => (sample_bits.bits(), SampleFormat::Int),
    };

    let spec = WavSpec {
        channels,
        sample_rate,
        bits_per_sample,
        sample_format,
    };

    let mut writer = WavWriter::create(path, spec)?;

    match (encoding, sample_bits) {
        (Encoding::IeeeFloat, _) => {
            for &s in samples {
                writer.write_sample(s)?;
            }
        }
        (Encoding::Pcm, SampleBits::B16) => {
            if dither {
                // 삘4당 DitherState (채널 열 수만큼 생성, 시드는 채널 번호로 구분)
                let ch = channels as usize;
                let mut states: Vec<DitherState> =
                    (0..ch).map(|i| DitherState::new(0xDEAD_BEEF_0000_0000 ^ i as u64)).collect();
                for (i, &s) in samples.iter().enumerate() {
                    let q = states[i % ch].apply(s, 32767.0, -32768.0) as i16;
                    writer.write_sample(q)?;
                }
            } else {
                for &s in samples {
                    let v = (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
                    writer.write_sample(v)?;
                }
            }
        }
        (Encoding::Pcm, SampleBits::B24) => {
            if dither {
                let ch = channels as usize;
                let mut states: Vec<DitherState> =
                    (0..ch).map(|i| DitherState::new(0xCAFE_BABE_0000_0000 ^ i as u64)).collect();
                for (i, &s) in samples.iter().enumerate() {
                    let q = states[i % ch].apply(s, 8_388_607.0, -8_388_608.0) as i32;
                    writer.write_sample(q)?;
                }
            } else {
                for &s in samples {
                    let v = (s * 8_388_607.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                    writer.write_sample(v)?;
                }
            }
        }
        (Encoding::Pcm, SampleBits::B32) => {
            if dither {
                let ch = channels as usize;
                let mut states: Vec<DitherState> =
                    (0..ch).map(|i| DitherState::new(0xFEED_FACE_0000_0000 ^ i as u64)).collect();
                for (i, &s) in samples.iter().enumerate() {
                    let q = states[i % ch].apply(s, 2_147_483_647.0, -2_147_483_648.0) as i32;
                    writer.write_sample(q)?;
                }
            } else {
                for &s in samples {
                    let v = (s * 2_147_483_647.0)
                        .round()
                        .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32;
                    writer.write_sample(v)?;
                }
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
    write_wav(output, &final_samples, target_rate, target_channels,
              options.encoding, options.sample_bits, options.dither)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Encoding, SampleBits};

    #[test]
    fn test_write_wav_i16() {
        let dir = std::env::temp_dir();
        let path = dir.join("test_write_i16.wav");

        let samples: Vec<f32> = (0..1000)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44100.0).sin())
            .collect();

        write_wav(&path, &samples, 44100, 1, Encoding::Pcm, SampleBits::B16, false).unwrap();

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

        write_wav(&path, &samples, 48000, 1, Encoding::IeeeFloat, SampleBits::B16, false).unwrap();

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
        write_wav(&path, &samples, 44100, 1, Encoding::Pcm, SampleBits::B24, false).unwrap();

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
