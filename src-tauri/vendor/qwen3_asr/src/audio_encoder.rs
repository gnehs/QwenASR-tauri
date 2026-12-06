use crate::tensor::{DType, Device, Tensor};
use anyhow::Result;
use std::collections::HashMap;
use std::ops::Range;

use crate::config::AudioEncoderConfig;
use crate::layers::{AudioEncoderLayer, Conv2d, LayerNorm, Linear};

/// One-second mel chunks per conv stem call. The first conv's output is about
/// 6 MB per chunk in F32, so this bounds the stem's peak memory.
const STEM_BATCH_CHUNKS: usize = 32;
/// Encoder windows (up to 8 s each) per transformer call.
const WINDOW_BATCH: usize = 64;

/// Qwen3 ASR Audio Encoder (Whisper-style with chunk-based processing).
pub struct AudioEncoder {
    // Convolutional downsampling
    conv2d1: Conv2d,
    conv2d2: Conv2d,
    conv2d3: Conv2d,
    conv_out: Linear,

    // Positional embedding (sinusoidal, precomputed)
    positional_embedding: Tensor,

    // Transformer encoder layers
    layers: Vec<AudioEncoderLayer>,

    // Output projection
    ln_post: LayerNorm,
    proj1: Linear,
    proj2: Linear,

    config: AudioEncoderConfig,
}

impl AudioEncoder {
    pub fn load(
        weights: &HashMap<String, Tensor>,
        prefix: &str,
        config: &AudioEncoderConfig,
        device: Device,
    ) -> Result<Self> {
        let conv2d1 = Conv2d::load(weights, &format!("{}.conv2d1", prefix), [2, 2], [1, 1])?;
        let conv2d2 = Conv2d::load(weights, &format!("{}.conv2d2", prefix), [2, 2], [1, 1])?;
        let conv2d3 = Conv2d::load(weights, &format!("{}.conv2d3", prefix), [2, 2], [1, 1])?;
        let conv_out = Linear::load(weights, &format!("{}.conv_out", prefix))?;

        let mut layers = Vec::new();
        for i in 0..config.encoder_layers {
            let layer = AudioEncoderLayer::load(
                weights,
                &format!("{}.layers.{}", prefix, i),
                config.encoder_attention_heads,
                config.d_model as usize,
            )?;
            layers.push(layer);
        }

        let ln_post = LayerNorm::load(weights, &format!("{}.ln_post", prefix), 1e-5)?;
        let proj1 = Linear::load(weights, &format!("{}.proj1", prefix))?;
        let proj2 = Linear::load(weights, &format!("{}.proj2", prefix))?;

        // Create sinusoidal positional embedding
        let positional_embedding = create_sinusoidal_embedding(
            config.max_source_positions,
            config.d_model as usize,
            device,
        );

        Ok(Self {
            conv2d1,
            conv2d2,
            conv2d3,
            conv_out,
            positional_embedding,
            layers,
            ln_post,
            proj1,
            proj2,
            config: config.clone(),
        })
    }

    /// Encode mel spectrogram features into continuous audio embeddings.
    pub fn forward(&self, mel_features: &Tensor) -> Tensor {
        self.forward_batch(std::slice::from_ref(mel_features))
            .pop()
            .expect("one mel gives one embedding")
    }

    /// Encodes several mel spectrograms together, returning one
    /// `(num_tokens, output_dim)` embedding per input. Every encoder window
    /// attends only within itself, so windows from different inputs batch
    /// into the same transformer call; one call per small window is bound by
    /// kernel launches, not arithmetic.
    pub fn forward_batch(&self, mels: &[Tensor]) -> Vec<Tensor> {
        let chunk_size = self.config.n_window * 2;
        let chunks_per_window = self.config.n_window_infer / chunk_size;

        let mut stem_inputs = Vec::new();
        let mut stem_tokens = Vec::new();
        let mut chunks_per_mel = Vec::with_capacity(mels.len());
        for mel in mels {
            let num_frames = mel.size()[1] as usize;
            let mut count = 0;
            for start in (0..num_frames).step_by(chunk_size) {
                let frames = chunk_size.min(num_frames - start);
                let mut chunk = mel.narrow(1, start as i64, frames as i64);
                if frames < chunk_size {
                    let pad = Tensor::zeros(
                        &[mel.size()[0], (chunk_size - frames) as i64],
                        DType::Float32,
                        mel.device(),
                    );
                    chunk = Tensor::cat(&[chunk, pad], 1);
                }
                stem_inputs.push(chunk);
                stem_tokens.push(Self::feat_extract_output_length(frames));
                count += 1;
            }
            chunks_per_mel.push(count);
        }

        let mut chunk_embeds = Vec::with_capacity(stem_inputs.len());
        for (inputs, tokens) in stem_inputs
            .chunks(STEM_BATCH_CHUNKS)
            .zip(stem_tokens.chunks(STEM_BATCH_CHUNKS))
        {
            let embeds = self.stem(inputs);
            embeds.eval();
            for (i, &valid) in tokens.iter().enumerate() {
                chunk_embeds.push(embeds.get(i as i64).narrow(0, 0, valid as i64));
            }
        }

        let mut windows = Vec::new();
        let mut windows_per_mel = Vec::with_capacity(mels.len());
        let mut first_chunk = 0;
        for &count in &chunks_per_mel {
            let embeds = &chunk_embeds[first_chunk..first_chunk + count];
            let tokens = &stem_tokens[first_chunk..first_chunk + count];
            first_chunk += count;
            let flattened = Tensor::cat(embeds, 0);
            let ranges = token_window_ranges(tokens, chunks_per_window);
            windows_per_mel.push(ranges.len());
            windows.extend(
                ranges
                    .into_iter()
                    .map(|range| flattened.narrow(0, range.start as i64, range.len() as i64)),
            );
        }

        let mut encoded = Vec::with_capacity(windows.len());
        for group in windows.chunks(WINDOW_BATCH) {
            encoded.extend(self.encode_windows(group));
        }

        let mut outputs = Vec::with_capacity(mels.len());
        let mut encoded = encoded.into_iter();
        for count in windows_per_mel {
            let parts: Vec<Tensor> = encoded.by_ref().take(count).collect();
            outputs.push(Tensor::cat(&parts, 0));
        }
        outputs
    }

    /// Conv stem over `(mel_bins, chunk_size)` chunks, returning
    /// `(chunks, tokens_per_chunk, d_model)` with positions added.
    fn stem(&self, chunks: &[Tensor]) -> Tensor {
        let batched = Tensor::stack(chunks, 0).unsqueeze(3);
        let x = self.conv2d1.forward(&batched).gelu();
        let x = self.conv2d2.forward(&x).gelu();
        let x = self.conv2d3.forward(&x).gelu();
        let (b, f, t, c) = x.size4();
        let x = x
            .permute(&[0, 2, 3, 1])
            .contiguous()
            .reshape(&[b, t, c * f]);
        let x = self.conv_out.forward(&x);
        x + self.positional_embedding.narrow(0, 0, t).unsqueeze(0)
    }

    /// Runs independent `(tokens, d_model)` windows through the transformer
    /// and output projection as one right-padded batch.
    fn encode_windows(&self, windows: &[Tensor]) -> Vec<Tensor> {
        let lengths: Vec<i64> = windows.iter().map(|window| window.size()[0]).collect();
        let longest = *lengths.iter().max().expect("at least one window");
        let padded: Vec<Tensor> = windows
            .iter()
            .zip(&lengths)
            .map(|(window, &len)| {
                if len == longest {
                    return window.shallow_clone();
                }
                let pad = Tensor::zeros(
                    &[longest - len, window.size()[1]],
                    window.kind(),
                    window.device(),
                );
                Tensor::cat(&[window.shallow_clone(), pad], 0)
            })
            .collect();
        let mut hidden = Tensor::stack(&padded, 0);
        let mask = lengths.iter().any(|&len| len < longest).then(|| {
            Tensor::from_slice_f32(&padding_mask(&lengths, longest))
                .reshape(&[lengths.len() as i64, 1, 1, longest])
                .to_dtype(hidden.kind())
                .to_device(hidden.device())
        });

        for layer in &self.layers {
            hidden = layer.forward(&hidden, mask.as_ref());
        }
        let hidden = self.ln_post.forward(&hidden);
        let hidden = self.proj1.forward(&hidden).gelu();
        let hidden = self.proj2.forward(&hidden);
        // MLX is lazy. Materializing per batch keeps graphs and attention
        // activations bounded by one batch of windows.
        hidden.eval();

        lengths
            .iter()
            .enumerate()
            .map(|(i, &len)| hidden.get(i as i64).narrow(0, 0, len))
            .collect()
    }

    /// Compute output token count for a given number of input frames through 3x Conv2d.
    fn feat_extract_output_length(input_frames: usize) -> usize {
        let after_conv = |len: usize| -> usize { (len - 1) / 2 + 1 };
        after_conv(after_conv(after_conv(input_frames)))
    }

    /// Get the number of output audio tokens for a given number of mel frames.
    pub fn get_output_length(&self, input_frames: usize) -> usize {
        let chunk_size = self.config.n_window * 2;
        let num_full_chunks = input_frames / chunk_size;
        let tail_frames = input_frames % chunk_size;

        let mut total = num_full_chunks * Self::feat_extract_output_length(chunk_size);
        if tail_frames > 0 {
            total += Self::feat_extract_output_length(tail_frames);
        }
        total
    }
}

/// Additive key mask for right-padded windows, `lengths.len() x longest`.
fn padding_mask(lengths: &[i64], longest: i64) -> Vec<f32> {
    lengths
        .iter()
        .flat_map(|&len| {
            (0..longest).map(move |key| if key < len { 0.0 } else { f32::NEG_INFINITY })
        })
        .collect()
}

/// Convert chunk boundaries into contiguous token ranges for independent
/// encoder windows. A zero window size preserves the previous global-attention
/// fallback used for invalid/smaller-than-one-window configurations.
fn token_window_ranges(
    chunk_token_counts: &[usize],
    chunks_per_window: usize,
) -> Vec<Range<usize>> {
    if chunk_token_counts.is_empty() {
        return Vec::new();
    }

    let chunks_per_window = if chunks_per_window == 0 {
        chunk_token_counts.len()
    } else {
        chunks_per_window
    };
    let mut token_offset = 0;

    chunk_token_counts
        .chunks(chunks_per_window)
        .map(|chunk_counts| {
            let start = token_offset;
            token_offset += chunk_counts.iter().sum::<usize>();
            start..token_offset
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{padding_mask, token_window_ranges};

    #[test]
    fn padding_mask_hides_keys_past_each_window() {
        let ninf = f32::NEG_INFINITY;
        assert_eq!(
            padding_mask(&[3, 1], 3),
            vec![0.0, 0.0, 0.0, 0.0, ninf, ninf]
        );
    }

    #[test]
    fn token_windows_follow_chunk_groups_and_keep_tail() {
        assert_eq!(
            token_window_ranges(&[13, 13, 13, 7, 4], 2),
            vec![0..26, 26..46, 46..50]
        );
    }

    #[test]
    fn zero_chunks_per_window_preserves_global_attention_fallback() {
        assert_eq!(token_window_ranges(&[13, 7, 4], 0), vec![0..24]);
        assert!(token_window_ranges(&[], 8).is_empty());
    }
}

/// Create sinusoidal positional embeddings.
fn create_sinusoidal_embedding(max_len: usize, dim: usize, device: Device) -> Tensor {
    let half_dim = dim / 2;
    let log_timescale_increment = (10000.0f64).ln() / (half_dim - 1) as f64;

    let mut embeddings = vec![0.0f32; max_len * dim];

    for pos in 0..max_len {
        for i in 0..half_dim {
            let inv_timescale = (-(i as f64) * log_timescale_increment).exp();
            let angle = pos as f64 * inv_timescale;
            embeddings[pos * dim + i] = angle.sin() as f32;
            embeddings[pos * dim + half_dim + i] = angle.cos() as f32;
        }
    }

    Tensor::from_slice_f32(&embeddings)
        .reshape(&[max_len as i64, dim as i64])
        .to_device(device)
}
