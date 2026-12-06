use std::ops::Range;
use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

pub const SAMPLE_RATE: usize = 16_000;
pub const HOP: usize = 160;
pub const N_MELS: usize = 128;
const WINDOW: usize = 400;
const FFT_SIZE: usize = 512;
const BINS: usize = FFT_SIZE / 2 + 1;
const PAD: usize = WINDOW / 2;

/// 128-band Slaney log-mel features matching speech-swift's
/// `SortformerMelExtractor`, the host the Nemotron 3 Core ML export was
/// validated with: symmetric Hann window over 400 samples zero-padded to a
/// 512-point FFT, reflect padding, no pre-emphasis, and `ln(x + 2^-24)`.
/// vDSP's real FFT returns twice the DFT, so the power spectrum here is
/// scaled by 4 to feed the model the same values.
pub struct MelExtractor {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    /// `[BINS, N_MELS]`, row-major.
    filterbank: Vec<f32>,
}

impl MelExtractor {
    pub fn new() -> Self {
        let window = (0..WINDOW)
            .map(|i| {
                0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (WINDOW - 1) as f32).cos()
            })
            .collect();
        Self {
            fft: FftPlanner::new().plan_fft_forward(FFT_SIZE),
            window,
            filterbank: slaney_filterbank(),
        }
    }

    /// Number of frames a `samples`-long signal yields (centered STFT).
    pub fn frame_count(samples: usize) -> usize {
        if samples == 0 {
            0
        } else {
            samples / HOP + 1
        }
    }

    /// Log-mel frames `frames` of the whole signal, flat `[frames.len(), N_MELS]`.
    /// `read` returns samples for a range of the original signal so long
    /// recordings never sit in memory whole.
    pub fn extract(
        &self,
        total_samples: usize,
        frames: Range<usize>,
        read: &mut dyn FnMut(Range<usize>) -> crate::error::AppResult<Vec<f32>>,
    ) -> crate::error::AppResult<Vec<f32>> {
        if frames.is_empty() {
            return Ok(Vec::new());
        }
        // Padded-signal span covering the requested frames, mapped back to
        // original samples with reflection at both ends.
        let padded_start = frames.start * HOP;
        let padded_end = (frames.end - 1) * HOP + WINDOW;
        let source_start = padded_start.saturating_sub(PAD).min(total_samples);
        let source_end = padded_end.saturating_sub(PAD).min(total_samples);
        let source = read(source_start..source_end)?;
        let sample_at = |padded: usize| -> f32 {
            let index = reflect(padded as isize - PAD as isize, total_samples);
            source
                .get(index.wrapping_sub(source_start))
                .copied()
                .unwrap_or(0.0)
        };

        let mut buffer = vec![Complex32::new(0.0, 0.0); FFT_SIZE];
        let mut scratch = vec![Complex32::new(0.0, 0.0); self.fft.get_inplace_scratch_len()];
        let mut power = vec![0f32; frames.len() * BINS];
        for (row, frame) in frames.clone().enumerate() {
            let start = frame * HOP;
            for (i, value) in buffer.iter_mut().enumerate() {
                *value = if i < WINDOW {
                    Complex32::new(sample_at(start + i) * self.window[i], 0.0)
                } else {
                    Complex32::new(0.0, 0.0)
                };
            }
            self.fft.process_with_scratch(&mut buffer, &mut scratch);
            for (bin, value) in buffer[..BINS].iter().enumerate() {
                power[row * BINS + bin] = 4.0 * value.norm_sqr();
            }
        }

        let mut mel = vec![0f32; frames.len() * N_MELS];
        unsafe {
            matrixmultiply::sgemm(
                frames.len(),
                BINS,
                N_MELS,
                1.0,
                power.as_ptr(),
                BINS as isize,
                1,
                self.filterbank.as_ptr(),
                N_MELS as isize,
                1,
                0.0,
                mel.as_mut_ptr(),
                N_MELS as isize,
                1,
            );
        }
        const ZERO_GUARD: f32 = 1.0 / (1 << 24) as f32;
        for value in &mut mel {
            *value = (*value + ZERO_GUARD).ln();
        }
        Ok(mel)
    }
}

/// Index into the original signal for a position `offset` relative to its
/// start, reflecting at both edges the way speech-swift pads.
fn reflect(offset: isize, len: usize) -> usize {
    let len = len as isize;
    if offset < 0 {
        (-offset).min(len - 1).max(0) as usize
    } else if offset >= len {
        (2 * len - 2 - offset).max(0) as usize
    } else {
        offset as usize
    }
}

fn slaney_filterbank() -> Vec<f32> {
    let f_sp = 200.0f32 / 3.0;
    let min_log_hz = 1000.0f32;
    let min_log_mel = min_log_hz / f_sp;
    let log_step = 6.4f32.ln() / 27.0;
    let hz_to_mel = |hz: f32| {
        if hz >= min_log_hz {
            min_log_mel + (hz / min_log_hz).ln() / log_step
        } else {
            hz / f_sp
        }
    };
    let mel_to_hz = |mel: f32| {
        if mel >= min_log_mel {
            min_log_hz * (log_step * (mel - min_log_mel)).exp()
        } else {
            f_sp * mel
        }
    };

    let mel_max = hz_to_mel(SAMPLE_RATE as f32 / 2.0);
    let points = N_MELS + 2;
    let freqs: Vec<f32> = (0..points)
        .map(|i| mel_to_hz(i as f32 * mel_max / (points - 1) as f32))
        .collect();

    let mut bank = vec![0f32; BINS * N_MELS];
    for bin in 0..BINS {
        let freq = bin as f32 * SAMPLE_RATE as f32 / FFT_SIZE as f32;
        for mel in 0..N_MELS {
            let down = (freq - freqs[mel]) / (freqs[mel + 1] - freqs[mel]);
            let up = (freqs[mel + 2] - freq) / (freqs[mel + 2] - freqs[mel + 1]);
            let enorm = 2.0 / (freqs[mel + 2] - freqs[mel]);
            bank[bin * N_MELS + mel] = down.min(up).max(0.0) * enorm;
        }
    }
    bank
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflect_matches_centered_stft_padding() {
        assert_eq!(reflect(-3, 10), 3);
        assert_eq!(reflect(10, 10), 8);
        assert_eq!(reflect(11, 10), 7);
        assert_eq!(reflect(4, 10), 4);
    }

    #[test]
    fn chunked_extraction_matches_whole_signal() {
        let samples: Vec<f32> = (0..16_000)
            .map(|i| ((i as f32) * 0.05).sin() * 0.3 + ((i * 7919) % 97) as f32 / 970.0)
            .collect();
        let extractor = MelExtractor::new();
        let frames = MelExtractor::frame_count(samples.len());
        let mut read = |range: Range<usize>| Ok(samples[range].to_vec());
        let whole = extractor
            .extract(samples.len(), 0..frames, &mut read)
            .unwrap();
        let part = extractor
            .extract(samples.len(), 40..frames, &mut read)
            .unwrap();
        assert_eq!(&whole[40 * N_MELS..], &part[..]);
    }
}
