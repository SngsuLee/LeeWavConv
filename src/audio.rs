use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

/// Deinterleave samples: [L,R,L,R,...] -> [[L,L,...], [R,R,...]]
pub fn deinterleave(samples: &[f32], channels: usize) -> Vec<Vec<f32>> {
    if channels == 0 {
        return vec![];
    }
    let frames = samples.len() / channels;
    let mut result = vec![Vec::with_capacity(frames); channels];
    for frame_idx in 0..frames {
        for ch in 0..channels {
            result[ch].push(samples[frame_idx * channels + ch]);
        }
    }
    result
}

/// Interleave samples: [[L,L,...], [R,R,...]] -> [L,R,L,R,...]
pub fn interleave(channels: &[Vec<f32>]) -> Vec<f32> {
    if channels.is_empty() {
        return vec![];
    }
    let num_channels = channels.len();
    let frames = channels[0].len();
    let mut result = Vec::with_capacity(frames * num_channels);
    for frame_idx in 0..frames {
        for ch in channels {
            result.push(if frame_idx < ch.len() { ch[frame_idx] } else { 0.0 });
        }
    }
    result
}

/// Convert channel count.
/// - stereo→mono: average (L+R)/2
/// - mono→stereo: duplicate
/// - same: no-op
pub fn convert_channels(channels: &[Vec<f32>], target_channels: usize) -> Vec<Vec<f32>> {
    let src_ch = channels.len();
    if src_ch == target_channels || target_channels == 0 {
        return channels.to_vec();
    }

    match (src_ch, target_channels) {
        // Stereo → Mono: average
        (2, 1) => {
            let frames = channels[0].len();
            let mut mono = Vec::with_capacity(frames);
            for i in 0..frames {
                mono.push((channels[0][i] + channels[1][i]) * 0.5);
            }
            vec![mono]
        }
        // Mono → Stereo: duplicate
        (1, 2) => {
            vec![channels[0].clone(), channels[0].clone()]
        }
        // Multi-channel → Mono: average all
        (_, 1) => {
            let frames = channels[0].len();
            let mut mono = Vec::with_capacity(frames);
            let scale = 1.0 / src_ch as f32;
            for i in 0..frames {
                let sum: f32 = channels.iter().map(|ch| ch[i]).sum();
                mono.push(sum * scale);
            }
            vec![mono]
        }
        // Other conversions: take what we can, pad with silence
        _ => {
            let frames = if channels.is_empty() { 0 } else { channels[0].len() };
            (0..target_channels)
                .map(|ch| {
                    if ch < src_ch {
                        channels[ch].clone()
                    } else {
                        vec![0.0; frames]
                    }
                })
                .collect()
        }
    }
}

/// Resample audio using high-quality sinc interpolation.
pub fn resample(
    channels: &[Vec<f32>],
    from_rate: u32,
    to_rate: u32,
) -> Result<Vec<Vec<f32>>, String> {
    if from_rate == to_rate || channels.is_empty() {
        return Ok(channels.to_vec());
    }

    let num_channels = channels.len();
    let num_frames = channels[0].len();
    if num_frames == 0 {
        return Ok(channels.to_vec());
    }

    let ratio = to_rate as f64 / from_rate as f64;

    let params = SincInterpolationParameters {
        sinc_len: 256,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 256,
        window: WindowFunction::BlackmanHarris2,
    };

    let chunk_size = 1024.min(num_frames);
    let mut resampler = SincFixedIn::<f32>::new(ratio, 2.0, params, chunk_size, num_channels)
        .map_err(|e| format!("Resampler init error: {}", e))?;

    let mut output: Vec<Vec<f32>> = vec![Vec::new(); num_channels];
    let mut pos = 0;

    // Process full chunks
    while pos + chunk_size <= num_frames {
        let chunk: Vec<&[f32]> = channels.iter().map(|ch| &ch[pos..pos + chunk_size]).collect();
        let result = resampler
            .process(&chunk, None)
            .map_err(|e| format!("Resample error: {}", e))?;
        for (out_ch, res_ch) in output.iter_mut().zip(result.iter()) {
            out_ch.extend_from_slice(res_ch);
        }
        pos += chunk_size;
    }

    // Process remaining samples (partial chunk)
    if pos < num_frames {
        let remaining: Vec<&[f32]> = channels.iter().map(|ch| &ch[pos..]).collect();
        let result = resampler
            .process_partial(Some(&remaining), None)
            .map_err(|e| format!("Resample partial error: {}", e))?;
        for (out_ch, res_ch) in output.iter_mut().zip(result.iter()) {
            out_ch.extend_from_slice(res_ch);
        }
    }

    Ok(output)
}

/// Apply volume scaling with clipping protection.
pub fn apply_volume(samples: &mut [f32], volume: f32) {
    if (volume - 1.0).abs() < f32::EPSILON {
        return;
    }
    for sample in samples.iter_mut() {
        *sample = (*sample * volume).clamp(-1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deinterleave_stereo() {
        let interleaved = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let result = deinterleave(&interleaved, 2);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], vec![1.0, 3.0, 5.0]);
        assert_eq!(result[1], vec![2.0, 4.0, 6.0]);
    }

    #[test]
    fn test_deinterleave_mono() {
        let samples = vec![1.0, 2.0, 3.0];
        let result = deinterleave(&samples, 1);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0], vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn test_interleave_stereo() {
        let channels = vec![vec![1.0, 3.0, 5.0], vec![2.0, 4.0, 6.0]];
        let result = interleave(&channels);
        assert_eq!(result, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn test_interleave_mono() {
        let channels = vec![vec![1.0, 2.0, 3.0]];
        let result = interleave(&channels);
        assert_eq!(result, vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn test_roundtrip_interleave() {
        let original = vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
        let deint = deinterleave(&original, 2);
        let reint = interleave(&deint);
        assert_eq!(original.len(), reint.len());
        for (a, b) in original.iter().zip(reint.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn test_convert_channels_stereo_to_mono() {
        let channels = vec![vec![0.5, 0.3], vec![0.5, 0.7]];
        let result = convert_channels(&channels, 1);
        assert_eq!(result.len(), 1);
        assert!((result[0][0] - 0.5).abs() < 1e-6);
        assert!((result[0][1] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn test_convert_channels_mono_to_stereo() {
        let channels = vec![vec![0.5, 0.3]];
        let result = convert_channels(&channels, 2);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], result[1]);
        assert_eq!(result[0], vec![0.5, 0.3]);
    }

    #[test]
    fn test_convert_channels_same() {
        let channels = vec![vec![0.5], vec![0.3]];
        let result = convert_channels(&channels, 2);
        assert_eq!(result, channels);
    }

    #[test]
    fn test_apply_volume_unity() {
        let mut samples = vec![0.5, -0.3, 0.8];
        let original = samples.clone();
        apply_volume(&mut samples, 1.0);
        assert_eq!(samples, original);
    }

    #[test]
    fn test_apply_volume_half() {
        let mut samples = vec![0.5, -0.4, 0.8];
        apply_volume(&mut samples, 0.5);
        assert!((samples[0] - 0.25).abs() < 1e-6);
        assert!((samples[1] - (-0.2)).abs() < 1e-6);
        assert!((samples[2] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn test_apply_volume_clipping() {
        let mut samples = vec![0.8, -0.9];
        apply_volume(&mut samples, 2.0);
        assert_eq!(samples[0], 1.0); // clipped
        assert_eq!(samples[1], -1.0); // clipped
    }

    #[test]
    fn test_resample_same_rate() {
        let channels = vec![vec![0.1, 0.2, 0.3]];
        let result = resample(&channels, 44100, 44100).unwrap();
        assert_eq!(result, channels);
    }

    #[test]
    fn test_resample_changes_length() {
        // Generate a simple sine wave at 44100 Hz, 1 second
        let num_samples = 44100;
        let samples: Vec<f32> = (0..num_samples)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44100.0).sin())
            .collect();
        let channels = vec![samples];

        let result = resample(&channels, 44100, 22050).unwrap();
        // Downsampling by 2x should produce roughly half the samples
        let expected_len = num_samples / 2;
        let actual_len = result[0].len();
        // Allow some tolerance due to resampler latency/padding
        assert!(
            (actual_len as i64 - expected_len as i64).unsigned_abs() < 500,
            "Expected ~{} samples, got {}",
            expected_len,
            actual_len
        );
    }

    #[test]
    fn test_deinterleave_empty() {
        let result = deinterleave(&[], 2);
        assert_eq!(result.len(), 2);
        assert!(result[0].is_empty());
    }

    #[test]
    fn test_interleave_empty() {
        let result = interleave(&[]);
        assert!(result.is_empty());
    }
}
