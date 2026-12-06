//! Speaker diarization with NVIDIA Nemotron 3 Diarization (Core ML INT8
//! export). Produces "who spoke when" turns for up to eight speakers; it does
//! not identify people.
//!
//! The host logic around the model (log-mel features, speaker cache update,
//! segment post-processing) is ported from soniqo/speech-swift's
//! `Nemotron3Diarizer`, licensed under the Apache License 2.0.

mod cache;
#[cfg(target_os = "macos")]
mod coreml;
mod labels;
mod mel;

pub use labels::{assign_speakers, labeled_transcript, speaker_prefix};

use std::fs;
use std::ops::Range;
use std::path::Path;

use crate::error::{AppError, AppResult};
use cache::{SpeakerCache, CACHE_LEN, DIM, FIFO_LEN, SPEAKERS};
use mel::{MelExtractor, HOP, N_MELS, SAMPLE_RATE};

/// Encoder frames are 80 ms; the head also emits 10 ms (mel-rate) frames.
const SUBSAMPLING: usize = 8;
const CORE_FRAMES: usize = 340;
const RIGHT_FRAMES: usize = 40;
const CHUNK_FRAMES: usize = CORE_FRAMES + RIGHT_FRAMES;
const PACKED_ROWS: usize = CACHE_LEN + FIFO_LEN + CHUNK_FRAMES;

const ONSET: f32 = 0.5;
const OFFSET: f32 = 0.5;
const MIN_SPEECH_FRAMES: usize = 30;
const MIN_SILENCE_FRAMES: usize = 15;
const FRAME_MS: u64 = (HOP * 1000 / SAMPLE_RATE) as u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeakerTurn {
    pub start_ms: u64,
    pub end_ms: u64,
    /// Zero-based, numbered by first appearance.
    pub speaker: usize,
}

#[cfg(target_os = "macos")]
pub struct Diarizer {
    graphs: coreml::Graphs,
    silence: Vec<f32>,
    mel: MelExtractor,
}

#[cfg(target_os = "macos")]
impl Diarizer {
    pub fn load(dir: &Path) -> AppResult<Self> {
        let silence_bytes = fs::read(dir.join("learnable_silence.f32"))?;
        if silence_bytes.len() != DIM * 4 {
            return Err(AppError::Model(
                "learnable_silence.f32 must hold 512 float32 values".into(),
            ));
        }
        let silence = silence_bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        Ok(Self {
            graphs: coreml::Graphs::load(dir)?,
            silence,
            mel: MelExtractor::new(),
        })
    }

    /// Diarizes a 16 kHz mono signal of `total_samples`, read on demand in
    /// ranges by `read`. `on_chunk` sees the fraction done and may abort.
    pub fn diarize(
        &self,
        total_samples: usize,
        mut read: impl FnMut(Range<usize>) -> AppResult<Vec<f32>>,
        mut on_chunk: impl FnMut(f64) -> AppResult<()>,
    ) -> AppResult<Vec<SpeakerTurn>> {
        let total_frames = MelExtractor::frame_count(total_samples);
        let mut cache = SpeakerCache::new(self.silence.clone());
        let mut probabilities = Vec::with_capacity(total_frames * SPEAKERS);
        let mut start = 0;
        while start < total_frames {
            let end = (start + CORE_FRAMES * SUBSAMPLING).min(total_frames);
            let right = (RIGHT_FRAMES * SUBSAMPLING).min(total_frames - end);
            let valid_mel = end + right - start;

            let mut chunk = self
                .mel
                .extract(total_samples, start..start + valid_mel, &mut read)?;
            chunk.resize(CHUNK_FRAMES * SUBSAMPLING * N_MELS, 0.0);
            let embeddings = self.graphs.preencode(&chunk)?;
            let valid_rows = CHUNK_FRAMES.min(valid_mel.div_ceil(SUBSAMPLING));
            let chunk_embeddings = &embeddings[..valid_rows * DIM];

            let mut packed = vec![0f32; PACKED_ROWS * DIM];
            let history = cache.pack_into(&mut packed);
            packed[history * DIM..(history + valid_rows) * DIM].copy_from_slice(chunk_embeddings);
            let output = self.graphs.head(&packed, history + valid_rows)?;

            let high_start = history * SUBSAMPLING * SPEAKERS;
            probabilities
                .extend_from_slice(&output.high[high_start..high_start + (end - start) * SPEAKERS]);
            cache.update(chunk_embeddings, &output.low, right.div_ceil(SUBSAMPLING));

            start = end;
            on_chunk(start as f64 / total_frames as f64)?;
        }
        let audio_ms = (total_samples as u64 * 1000) / SAMPLE_RATE as u64;
        Ok(speaker_turns(&probabilities, audio_ms))
    }
}

/// Diarizes a prepared 16 kHz mono recording, returning its speaker turns
/// and the wall time spent, model load included.
pub fn diarize_i16(
    model_dir: &Path,
    samples: &[i16],
    check_cancelled: &dyn Fn() -> AppResult<()>,
) -> AppResult<(Vec<SpeakerTurn>, u128)> {
    let started = std::time::Instant::now();
    #[cfg(target_os = "macos")]
    {
        let diarizer = Diarizer::load(model_dir)?;
        let turns = diarizer.diarize(
            samples.len(),
            |range| {
                Ok(samples[range]
                    .iter()
                    .map(|&s| s as f32 / 32_768.0)
                    .collect())
            },
            |_| check_cancelled(),
        )?;
        Ok((turns, started.elapsed().as_millis()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (model_dir, samples, check_cancelled, started);
        Err(AppError::Transcription(
            "Speaker diarization requires macOS.".into(),
        ))
    }
}

/// Thresholds each speaker's 10 ms track with hysteresis, drops short
/// bursts, bridges short gaps, and numbers speakers by first appearance.
fn speaker_turns(probabilities: &[f32], audio_ms: u64) -> Vec<SpeakerTurn> {
    let frames = probabilities.len() / SPEAKERS;
    let mut turns = Vec::new();
    for speaker in 0..SPEAKERS {
        let mut runs: Vec<Range<usize>> = Vec::new();
        let mut open: Option<usize> = None;
        for frame in 0..=frames {
            let p = if frame < frames {
                probabilities[frame * SPEAKERS + speaker]
            } else {
                f32::NEG_INFINITY
            };
            match open {
                None if p >= ONSET => open = Some(frame),
                Some(begin) if p < OFFSET => {
                    open = None;
                    if frame - begin < MIN_SPEECH_FRAMES {
                        continue;
                    }
                    match runs.last_mut() {
                        Some(last) if begin - last.end < MIN_SILENCE_FRAMES => last.end = frame,
                        _ => runs.push(begin..frame),
                    }
                }
                _ => {}
            }
        }
        turns.extend(runs.into_iter().map(|run| SpeakerTurn {
            start_ms: run.start as u64 * FRAME_MS,
            end_ms: (run.end as u64 * FRAME_MS).min(audio_ms),
            speaker,
        }));
    }
    turns.sort_by_key(|turn| (turn.start_ms, turn.speaker));

    let mut order: Vec<usize> = Vec::new();
    for turn in &mut turns {
        turn.speaker = match order.iter().position(|&s| s == turn.speaker) {
            Some(index) => index,
            None => {
                order.push(turn.speaker);
                order.len() - 1
            }
        };
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(spans: &[(usize, Range<usize>)], frames: usize) -> Vec<f32> {
        let mut p = vec![0f32; frames * SPEAKERS];
        for (speaker, range) in spans {
            for f in range.clone() {
                p[f * SPEAKERS + speaker] = 0.9;
            }
        }
        p
    }

    #[test]
    fn turns_drop_short_bursts_bridge_short_gaps_and_number_by_appearance() {
        let p = track(
            &[
                (5, 100..200),
                (5, 210..300), // 10-frame gap: bridged
                (2, 0..60),
                (2, 400..410), // 10 frames: too short
            ],
            500,
        );
        let turns = speaker_turns(&p, 5_000);
        assert_eq!(
            turns,
            vec![
                SpeakerTurn {
                    start_ms: 0,
                    end_ms: 600,
                    speaker: 0
                },
                SpeakerTurn {
                    start_ms: 1_000,
                    end_ms: 3_000,
                    speaker: 1
                },
            ]
        );
    }

    #[test]
    fn turn_open_at_the_end_closes_at_audio_length() {
        let p = track(&[(0, 50..100)], 100);
        assert_eq!(
            speaker_turns(&p, 990),
            vec![SpeakerTurn {
                start_ms: 500,
                end_ms: 990,
                speaker: 0
            }]
        );
    }
}
