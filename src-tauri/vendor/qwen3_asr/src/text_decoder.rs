use anyhow::Result;
use std::collections::HashMap;

use crate::tensor::{DType, Device, Tensor};

use crate::config::TextDecoderConfig;
use crate::layers::{LayerKvCache, Linear, RmsNorm, TextDecoderLayer};
use crate::weights::get_weight;

/// Bound prompt activations and attention masks while staying aligned with the
/// cache allocator's 256-token growth step.
pub const PREFILL_BLOCK_SIZE: usize = 512;

/// KV cache for autoregressive generation.
pub struct KvCache {
    layers: Vec<LayerKvCache>,
}

impl KvCache {
    pub fn new(num_layers: usize) -> Self {
        let layers = std::iter::repeat_with(LayerKvCache::new)
            .take(num_layers)
            .collect();
        Self { layers }
    }

    pub fn seq_len(&self) -> i64 {
        self.layers.first().map_or(0, LayerKvCache::seq_len)
    }

    /// Places a single-row cache in batch row `slot` of `slots`, ending at the
    /// current write column. Rows share write columns, so each occupies a
    /// suffix and callers mask the columns before it. When `row` is longer
    /// than the columns written so far, every row moves right; returns by how
    /// many columns.
    pub fn insert_row(&mut self, slot: usize, slots: usize, row: &KvCache) -> i64 {
        let shift = (row.seq_len() - self.seq_len()).max(0);
        for (layer, row_layer) in self.layers.iter_mut().zip(&row.layers) {
            if shift > 0 {
                layer.shift_right(shift);
            }
            layer.write_row(slot as i64, slots as i64, row_layer);
        }
        shift
    }

    /// Batch row `index` from column `start` on, as a single-row cache.
    pub fn row(&self, index: usize, start: i64) -> KvCache {
        KvCache {
            layers: self
                .layers
                .iter()
                .map(|layer| layer.row(index as i64, start))
                .collect(),
        }
    }

    /// Discards the first `columns` columns of every row.
    pub fn drop_leading(&mut self, columns: i64) {
        for layer in &mut self.layers {
            layer.drop_leading(columns);
        }
    }
}

/// Qwen3 Text Decoder model.
pub struct TextDecoder {
    embed_tokens: Tensor,
    layers: Vec<TextDecoderLayer>,
    norm: RmsNorm,
    lm_head: Linear,
    config: TextDecoderConfig,
}

impl TextDecoder {
    pub fn load(
        weights: &HashMap<String, Tensor>,
        prefix: &str,
        config: &TextDecoderConfig,
    ) -> Result<Self> {
        let embed_tokens = get_weight(weights, &format!("{}.embed_tokens", prefix), "weight")?;

        let mut layers = Vec::new();
        for i in 0..config.num_hidden_layers {
            let layer = TextDecoderLayer::load(
                weights,
                &format!("{}.layers.{}", prefix, i),
                config.num_attention_heads,
                config.num_key_value_heads,
                config.head_dim,
                config.rms_norm_eps,
            )?;
            layers.push(layer);
        }

        let norm = RmsNorm::load(weights, &format!("{}.norm", prefix), config.rms_norm_eps)?;

        let lm_head_key = format!("{}", prefix.replace(".model", ".lm_head"));
        let lm_head_weight = if config.tie_word_embeddings {
            embed_tokens.shallow_clone()
        } else {
            get_weight(weights, &lm_head_key, "weight")?
        };

        Ok(Self {
            embed_tokens,
            layers,
            norm,
            lm_head: Linear::from_weight(lm_head_weight, None),
            config: config.clone(),
        })
    }

    /// Quantize every decoder projection and the LM head. The embedding table
    /// stays dense for token lookup.
    #[cfg(feature = "mlx")]
    pub fn quantize(&mut self, group_size: i32, bits: i32) {
        for layer in &mut self.layers {
            layer.quantize(group_size, bits);
        }
        self.lm_head.quantize(group_size, bits);
    }

    /// Activation dtype that matches the weights, so matmuls never upcast them.
    pub fn dtype(&self) -> DType {
        self.embed_tokens.kind()
    }

    pub fn embed(&self, input_ids: &Tensor) -> Tensor {
        Tensor::embedding(&self.embed_tokens, input_ids)
    }

    pub fn forward(
        &self,
        hidden_states: &Tensor,
        cos: &Tensor,
        sin: &Tensor,
        kv_cache: &mut KvCache,
        mask: Option<&Tensor>,
    ) -> Tensor {
        self.lm_head
            .forward(&self.forward_hidden(hidden_states, cos, sin, kv_cache, mask))
    }

    /// Run a prefill while projecting only its final position to vocabulary logits.
    pub fn forward_last_token(
        &self,
        hidden_states: &Tensor,
        cos: &Tensor,
        sin: &Tensor,
        kv_cache: &mut KvCache,
        mask: Option<&Tensor>,
    ) -> Tensor {
        let hidden = self.forward_hidden(hidden_states, cos, sin, kv_cache, mask);
        let last_position = hidden.size()[1] - 1;
        self.lm_head.forward(&hidden.narrow(1, last_position, 1))
    }

    /// Prefill a long prompt in fixed-size blocks while reusing the KV cache.
    ///
    /// Each block attends to all cached prefix tokens and causally to its own
    /// tokens. This is mathematically equivalent to one full causal prefill,
    /// but bounds query activations to `block_size` and avoids a full square
    /// causal mask.
    ///
    /// `padding[i]` is how many leading positions of batch row `i` are
    /// padding: those keys stay hidden from the row's real tokens, so prompts
    /// of different lengths can prefill together left-padded, all ending on
    /// the last column. `cos`/`sin` are `[seq_len, head_dim]` shared by every
    /// row, or `[rows, seq_len, head_dim]`.
    pub fn prefill_last_token(
        &self,
        hidden_states: &Tensor,
        cos: &Tensor,
        sin: &Tensor,
        kv_cache: &mut KvCache,
        block_size: usize,
        padding: &[i64],
    ) -> Tensor {
        assert!(block_size > 0, "prefill block size must be positive");
        let rows = hidden_states.size()[0];
        let seq_len = hidden_states.size()[1];
        assert!(seq_len > 0, "prefill requires at least one token");
        assert_eq!(padding.len() as i64, rows, "one padding per row");
        let position_axis = cos.dim() as i64 - 2;
        assert_eq!(
            cos.size()[position_axis as usize],
            seq_len,
            "cos positions must match prompt"
        );
        assert_eq!(
            sin.size()[position_axis as usize],
            seq_len,
            "sin positions must match prompt"
        );
        let padded = padding.iter().any(|&pad| pad > 0);

        let mut block_start = 0;
        loop {
            let block_len = std::cmp::min(block_size as i64, seq_len - block_start);
            let block_end = block_start + block_len;
            let block_hidden = hidden_states.narrow(1, block_start, block_len);
            let block_cos = cos.narrow(position_axis, block_start, block_len);
            let block_sin = sin.narrow(position_axis, block_start, block_len);
            let past_len = kv_cache.seq_len();
            let mask = if padded {
                Tensor::from_slice_f32(&padded_causal_mask(padding, past_len, block_len))
                    .reshape(&[rows, 1, block_len, past_len + block_len])
                    .to_device(hidden_states.device())
            } else {
                create_causal_mask(block_len, past_len, hidden_states.device())
            }
            .to_dtype(hidden_states.kind());
            let hidden =
                self.forward_layers(&block_hidden, &block_cos, &block_sin, kv_cache, Some(&mask));

            if block_end == seq_len {
                let hidden = self.norm.forward(&hidden);
                return self.lm_head.forward(&hidden.narrow(1, block_len - 1, 1));
            }

            // MLX records operations lazily. Evaluate once per prefill block so
            // cache updates do not retain the entire prompt activation graph.
            hidden.eval();
            block_start = block_end;
        }
    }

    fn forward_hidden(
        &self,
        hidden_states: &Tensor,
        cos: &Tensor,
        sin: &Tensor,
        kv_cache: &mut KvCache,
        mask: Option<&Tensor>,
    ) -> Tensor {
        let hidden = self.forward_layers(hidden_states, cos, sin, kv_cache, mask);
        self.norm.forward(&hidden)
    }

    fn forward_layers(
        &self,
        hidden_states: &Tensor,
        cos: &Tensor,
        sin: &Tensor,
        kv_cache: &mut KvCache,
        mask: Option<&Tensor>,
    ) -> Tensor {
        let mut hidden = hidden_states.shallow_clone();

        for (layer, layer_cache) in self.layers.iter().zip(kv_cache.layers.iter_mut()) {
            hidden = layer.forward(&hidden, cos, sin, layer_cache, mask);
        }

        hidden
    }

    pub fn config(&self) -> &TextDecoderConfig {
        &self.config
    }
}

/// Causal mask for left-padded rows, `rows x block_len x (past_len + block_len)`.
/// A padding query sees only itself, so no softmax row is fully masked.
fn padded_causal_mask(padding: &[i64], past_len: i64, block_len: i64) -> Vec<f32> {
    let columns = past_len + block_len;
    padding
        .iter()
        .flat_map(|&pad| {
            (past_len..columns).flat_map(move |query| {
                (0..columns).map(move |key| {
                    if key == query || (key <= query && key >= pad) {
                        0.0
                    } else {
                        f32::NEG_INFINITY
                    }
                })
            })
        })
        .collect()
}

/// Create a causal attention mask.
pub fn create_causal_mask(seq_len: i64, past_len: i64, device: Device) -> Tensor {
    let total_len = past_len + seq_len;
    let mask = Tensor::full(
        &[seq_len, total_len],
        f64::NEG_INFINITY,
        DType::Float32,
        device,
    );
    let mask = mask.triu(past_len + 1);
    mask.unsqueeze(0).unsqueeze(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padded_mask_hides_padding_from_real_tokens() {
        let ninf = f32::NEG_INFINITY;
        // One row with two padding positions, three columns in one block.
        assert_eq!(
            padded_causal_mask(&[2], 0, 3),
            vec![
                0.0, ninf, ninf, // padding sees itself
                ninf, 0.0, ninf, // padding sees itself
                ninf, ninf, 0.0, // first real token
            ]
        );
        // Second block of a padded row: cached padding stays hidden.
        assert_eq!(padded_causal_mask(&[1], 2, 1), vec![ninf, 0.0, 0.0]);
    }

    #[cfg(feature = "tch-backend")]
    #[test]
    fn chunked_causal_mask_exposes_prefix_and_prior_block_positions() {
        let mask = create_causal_mask(3, 2, Device::Cpu);
        assert_eq!(mask.size(), vec![1, 1, 3, 5]);

        let values = mask.to_vec_f32();
        assert_eq!(&values[0..3], &[0.0, 0.0, 0.0]);
        assert!(values[3].is_infinite() && values[3].is_sign_negative());
        assert!(values[4].is_infinite() && values[4].is_sign_negative());
        assert_eq!(&values[5..9], &[0.0, 0.0, 0.0, 0.0]);
        assert!(values[9].is_infinite() && values[9].is_sign_negative());
        assert_eq!(&values[10..15], &[0.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn prefill_block_size_is_cache_allocator_aligned() {
        assert_eq!(PREFILL_BLOCK_SIZE % 256, 0);
    }
}
