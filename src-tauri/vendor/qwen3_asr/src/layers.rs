use std::collections::HashMap;
use anyhow::Result;
use crate::tensor::{Device, Tensor};
use crate::weights::{get_weight, get_weight_opt};

// ============================================================================
// LayerNorm (with bias, used in audio encoder)
// ============================================================================

pub struct LayerNorm {
    pub weight: Tensor,
    pub bias: Tensor,
    pub eps: f64,
}

impl LayerNorm {
    pub fn load(weights: &HashMap<String, Tensor>, prefix: &str, eps: f64) -> Result<Self> {
        Ok(Self {
            weight: get_weight(weights, prefix, "weight")?,
            bias: get_weight(weights, prefix, "bias")?,
            eps,
        })
    }

    pub fn forward(&self, x: &Tensor) -> Tensor {
        let ndim = x.dim();
        x.layer_norm(&[x.size()[ndim - 1]], Some(&self.weight), Some(&self.bias), self.eps)
    }
}

// ============================================================================
// RMSNorm (used in text decoder)
// ============================================================================

pub struct RmsNorm {
    pub weight: Tensor,
    pub eps: f64,
}

impl RmsNorm {
    pub fn load(weights: &HashMap<String, Tensor>, prefix: &str, eps: f64) -> Result<Self> {
        Ok(Self {
            weight: get_weight(weights, prefix, "weight")?,
            eps,
        })
    }

    pub fn forward(&self, x: &Tensor) -> Tensor {
        x.rms_norm(&self.weight, self.eps)
    }
}

// ============================================================================
// Linear layer
// ============================================================================

pub struct Linear {
    weight: LinearWeight,
    pub bias: Option<Tensor>,
}

enum LinearWeight {
    /// Pre-transposed `[in, out]` weight for a plain matmul.
    Dense(Tensor),
    #[cfg(feature = "mlx")]
    Quantized(crate::tensor::QuantizedTensor),
}

impl Linear {
    pub fn load(weights: &HashMap<String, Tensor>, prefix: &str) -> Result<Self> {
        let weight = get_weight(weights, prefix, "weight")?;
        Ok(Self::from_weight(weight, get_weight_opt(weights, prefix, "bias")))
    }

    /// Build from an `[out, in]` weight.
    pub fn from_weight(weight: Tensor, bias: Option<Tensor>) -> Self {
        Self {
            weight: LinearWeight::Dense(weight.tr()), // Pre-transpose at load time
            bias,
        }
    }

    /// Replace the dense weight with an affine-quantized copy.
    #[cfg(feature = "mlx")]
    pub fn quantize(&mut self, group_size: i32, bits: i32) {
        if let LinearWeight::Dense(weight_t) = &self.weight {
            let quantized = weight_t.tr().quantize(group_size, bits);
            quantized.eval();
            self.weight = LinearWeight::Quantized(quantized);
        }
    }

    pub fn forward(&self, x: &Tensor) -> Tensor {
        let out = match &self.weight {
            LinearWeight::Dense(weight_t) => x.matmul(weight_t),
            #[cfg(feature = "mlx")]
            LinearWeight::Quantized(weight) => weight.matmul_t(x),
        };
        match &self.bias {
            Some(b) => out + b,
            None => out,
        }
    }
}

// ============================================================================
// Conv2d layer
// ============================================================================

pub struct Conv2d {
    pub weight: Tensor,
    pub bias: Option<Tensor>,
    pub stride: [i64; 2],
    pub padding: [i64; 2],
}

impl Conv2d {
    pub fn load(
        weights: &HashMap<String, Tensor>,
        prefix: &str,
        stride: [i64; 2],
        padding: [i64; 2],
    ) -> Result<Self> {
        Ok(Self {
            weight: get_weight(weights, prefix, "weight")?,
            bias: get_weight_opt(weights, prefix, "bias"),
            stride,
            padding,
        })
    }

    /// `x` is channels-last: `[batch, height, width, channels]`.
    pub fn forward(&self, x: &Tensor) -> Tensor {
        x.conv2d_nhwc(
            &self.weight,
            self.bias.as_ref(),
            &self.stride,
            &self.padding,
            &[1, 1], // dilation
            1,        // groups
        )
    }
}

// ============================================================================
// Audio encoder self-attention (bidirectional, with bias)
// ============================================================================

pub struct AudioAttention {
    pub q_proj: Linear,
    pub k_proj: Linear,
    pub v_proj: Linear,
    pub out_proj: Linear,
    pub num_heads: usize,
    pub head_dim: usize,
}

impl AudioAttention {
    pub fn load(
        weights: &HashMap<String, Tensor>,
        prefix: &str,
        num_heads: usize,
        d_model: usize,
    ) -> Result<Self> {
        let head_dim = d_model / num_heads;
        Ok(Self {
            q_proj: Linear::load(weights, &format!("{}.q_proj", prefix))?,
            k_proj: Linear::load(weights, &format!("{}.k_proj", prefix))?,
            v_proj: Linear::load(weights, &format!("{}.v_proj", prefix))?,
            out_proj: Linear::load(weights, &format!("{}.out_proj", prefix))?,
            num_heads,
            head_dim,
        })
    }

    pub fn forward(&self, x: &Tensor, mask: Option<&Tensor>) -> Tensor {
        let (bsz, seq_len, _) = x.size3();
        let nh = self.num_heads as i64;
        let hd = self.head_dim as i64;

        let q = self.q_proj.forward(x).reshape(&[bsz, seq_len, nh, hd]).permute(&[0, 2, 1, 3]);
        let k = self.k_proj.forward(x).reshape(&[bsz, seq_len, nh, hd]).permute(&[0, 2, 1, 3]);
        let v = self.v_proj.forward(x).reshape(&[bsz, seq_len, nh, hd]).permute(&[0, 2, 1, 3]);

        let scale = 1.0 / (hd as f64).sqrt();
        let out = Tensor::scaled_dot_product_attention(&q, &k, &v, scale, mask);
        let out = out.permute(&[0, 2, 1, 3]).reshape(&[bsz, seq_len, nh * hd]);
        self.out_proj.forward(&out)
    }
}

// ============================================================================
// Audio encoder FFN
// ============================================================================

pub struct AudioFfn {
    pub fc1: Linear,
    pub fc2: Linear,
}

impl AudioFfn {
    pub fn load(weights: &HashMap<String, Tensor>, prefix: &str) -> Result<Self> {
        Ok(Self {
            fc1: Linear::load(weights, &format!("{}.fc1", prefix))?,
            fc2: Linear::load(weights, &format!("{}.fc2", prefix))?,
        })
    }

    pub fn forward(&self, x: &Tensor) -> Tensor {
        let x = self.fc1.forward(x).gelu();
        self.fc2.forward(&x)
    }
}

// ============================================================================
// Audio encoder layer
// ============================================================================

pub struct AudioEncoderLayer {
    pub self_attn_layer_norm: LayerNorm,
    pub self_attn: AudioAttention,
    pub final_layer_norm: LayerNorm,
    pub ffn: AudioFfn,
}

impl AudioEncoderLayer {
    pub fn load(
        weights: &HashMap<String, Tensor>,
        prefix: &str,
        num_heads: usize,
        d_model: usize,
    ) -> Result<Self> {
        Ok(Self {
            self_attn_layer_norm: LayerNorm::load(
                weights, &format!("{}.self_attn_layer_norm", prefix), 1e-5,
            )?,
            self_attn: AudioAttention::load(
                weights, &format!("{}.self_attn", prefix), num_heads, d_model,
            )?,
            final_layer_norm: LayerNorm::load(
                weights, &format!("{}.final_layer_norm", prefix), 1e-5,
            )?,
            ffn: AudioFfn::load(weights, prefix)?,
        })
    }

    pub fn forward(&self, x: &Tensor, mask: Option<&Tensor>) -> Tensor {
        // Pre-norm + self-attention + residual
        let residual = x;
        let x = self.self_attn_layer_norm.forward(x);
        let x = self.self_attn.forward(&x, mask);
        let x = &x + residual;

        // Pre-norm + FFN + residual
        let residual = x.shallow_clone();
        let h = self.final_layer_norm.forward(&x);
        let h = self.ffn.forward(&h);
        h + residual
    }
}

// ============================================================================
// Text decoder attention (GQA with QK-norm and MRoPE)
// ============================================================================

const KV_CACHE_STEP: i64 = 256;

fn cache_capacity(columns: i64) -> i64 {
    ((columns + KV_CACHE_STEP - 1) / KV_CACHE_STEP).max(1) * KV_CACHE_STEP
}

pub struct LayerKvCache {
    keys: Option<Tensor>,
    values: Option<Tensor>,
    offset: i64,
}

impl LayerKvCache {
    pub fn new() -> Self {
        Self {
            keys: None,
            values: None,
            offset: 0,
        }
    }

    pub fn seq_len(&self) -> i64 {
        self.offset
    }

    /// Batch row `index` from column `start` on, as a single-row cache.
    pub(crate) fn row(&self, index: i64, start: i64) -> Self {
        let len = self.offset - start;
        let slice = |cached: &Option<Tensor>| {
            cached
                .as_ref()
                .map(|cached| cached.narrow(0, index, 1).narrow(2, start, len))
        };
        Self {
            keys: slice(&self.keys),
            values: slice(&self.values),
            offset: len,
        }
    }

    /// Moves every row `columns` to the right, leaving zeros in front.
    pub(crate) fn shift_right(&mut self, columns: i64) {
        self.relayout(self.offset + columns, 0, columns, self.offset);
        self.offset += columns;
    }

    /// Discards the first `columns` columns of every row.
    pub(crate) fn drop_leading(&mut self, columns: i64) {
        self.relayout(self.offset - columns, columns, 0, self.offset - columns);
        self.offset -= columns;
    }

    /// Writes `row`'s single-row cache into batch row `slot` so that it ends
    /// at the current write column. The caller makes room first.
    pub(crate) fn write_row(&mut self, slot: i64, slots: i64, row: &LayerKvCache) {
        let len = row.offset;
        let end = self.offset;
        assert!(len <= end, "row must fit before the write column");
        let write = |batch: Option<&Tensor>, source: Option<&Tensor>| {
            let source = source.expect("prefilled rows have a cache").narrow(2, 0, len);
            let mut line_shape = source.size();
            line_shape[2] = batch.map_or_else(|| cache_capacity(end), |b| b.size()[2]);
            let line = Tensor::zeros(&line_shape, source.kind(), source.device())
                .slice_scatter(&source, 2, end - len, end, 1);
            let batch = batch.map(Tensor::shallow_clone).unwrap_or_else(|| {
                let mut shape = line_shape.clone();
                shape[0] = slots;
                Tensor::zeros(&shape, source.kind(), source.device())
            });
            batch.slice_scatter(&line, 0, slot, slot + 1, 1)
        };
        self.keys = Some(write(self.keys.as_ref(), row.keys.as_ref()));
        self.values = Some(write(self.values.as_ref(), row.values.as_ref()));
    }

    /// Reallocates for `len` columns, copying `count` columns from `from` to `to`.
    fn relayout(&mut self, len: i64, from: i64, to: i64, count: i64) {
        let move_columns = |cached: Option<&Tensor>| {
            cached.map(|cached| {
                let mut shape = cached.size();
                shape[2] = cache_capacity(len);
                let moved = Tensor::zeros(&shape, cached.kind(), cached.device());
                if count == 0 {
                    return moved;
                }
                moved.slice_scatter(&cached.narrow(2, from, count), 2, to, to + count, 1)
            })
        };
        self.keys = move_columns(self.keys.as_ref());
        self.values = move_columns(self.values.as_ref());
    }

    fn update_and_fetch(&mut self, keys: Tensor, values: Tensor) -> (Tensor, Tensor) {
        let new_tokens = keys.size()[2];
        let previous = self.offset;
        let required = previous.saturating_add(new_tokens);

        if self
            .keys
            .as_ref()
            .map_or(true, |cached| required > cached.size()[2])
        {
            self.grow(&keys, &values, required);
        }

        self.keys = Some(
            self.keys
                .as_ref()
                .expect("KV key cache must be allocated")
                .slice_scatter(&keys, 2, previous, required, 1),
        );
        self.values = Some(
            self.values
                .as_ref()
                .expect("KV value cache must be allocated")
                .slice_scatter(&values, 2, previous, required, 1),
        );
        self.offset = required;

        let visible_keys = self
            .keys
            .as_ref()
            .expect("KV key cache must exist")
            .narrow(2, 0, required);
        let visible_values = self
            .values
            .as_ref()
            .expect("KV value cache must exist")
            .narrow(2, 0, required);
        (visible_keys, visible_values)
    }

    fn grow(&mut self, keys: &Tensor, values: &Tensor, required: i64) {
        let capacity = cache_capacity(required);
        let mut key_shape = keys.size();
        let mut value_shape = values.size();
        key_shape[2] = capacity;
        value_shape[2] = capacity;

        let mut expanded_keys = Tensor::zeros(&key_shape, keys.kind(), keys.device());
        let mut expanded_values = Tensor::zeros(&value_shape, values.kind(), values.device());

        if self.offset > 0 {
            let cached_keys = self
                .keys
                .as_ref()
                .expect("KV key cache must exist before growth")
                .narrow(2, 0, self.offset);
            let cached_values = self
                .values
                .as_ref()
                .expect("KV value cache must exist before growth")
                .narrow(2, 0, self.offset);
            expanded_keys = expanded_keys.slice_scatter(&cached_keys, 2, 0, self.offset, 1);
            expanded_values = expanded_values.slice_scatter(&cached_values, 2, 0, self.offset, 1);
        }

        self.keys = Some(expanded_keys);
        self.values = Some(expanded_values);
    }
}

pub struct TextAttention {
    pub q_proj: Linear,
    pub k_proj: Linear,
    pub v_proj: Linear,
    pub o_proj: Linear,
    pub q_norm: RmsNorm,
    pub k_norm: RmsNorm,
    pub num_q_heads: usize,
    pub num_kv_heads: usize,
    pub head_dim: usize,
}

impl TextAttention {
    pub fn load(
        weights: &HashMap<String, Tensor>,
        prefix: &str,
        num_q_heads: usize,
        num_kv_heads: usize,
        head_dim: usize,
        rms_norm_eps: f64,
    ) -> Result<Self> {
        Ok(Self {
            q_proj: Linear::load(weights, &format!("{}.q_proj", prefix))?,
            k_proj: Linear::load(weights, &format!("{}.k_proj", prefix))?,
            v_proj: Linear::load(weights, &format!("{}.v_proj", prefix))?,
            o_proj: Linear::load(weights, &format!("{}.o_proj", prefix))?,
            q_norm: RmsNorm::load(weights, &format!("{}.q_norm", prefix), rms_norm_eps)?,
            k_norm: RmsNorm::load(weights, &format!("{}.k_norm", prefix), rms_norm_eps)?,
            num_q_heads,
            num_kv_heads,
            head_dim,
        })
    }

    /// Forward pass with KV cache support.
    pub fn forward(
        &self,
        x: &Tensor,
        cos: &Tensor,
        sin: &Tensor,
        kv_cache: &mut LayerKvCache,
        mask: Option<&Tensor>,
    ) -> Tensor {
        let (bsz, seq_len, _) = x.size3();
        let nqh = self.num_q_heads as i64;
        let nkvh = self.num_kv_heads as i64;
        let hd = self.head_dim as i64;

        // Project Q, K, V
        let q = self.q_proj.forward(x).reshape(&[bsz, seq_len, nqh, hd]).transpose(1, 2);
        let k = self.k_proj.forward(x).reshape(&[bsz, seq_len, nkvh, hd]).transpose(1, 2);
        let v = self.v_proj.forward(x).reshape(&[bsz, seq_len, nkvh, hd]).transpose(1, 2);

        // Apply QK normalization (per-head RMSNorm)
        let q = self.apply_head_norm(&q, &self.q_norm);
        let k = self.apply_head_norm(&k, &self.k_norm);

        // Apply RoPE
        let q = q.apply_rope(cos, sin);
        let k = k.apply_rope(cos, sin);

        // Update the block-allocated KV cache and expose only initialized tokens.
        let (k, v) = kv_cache.update_and_fetch(k, v);

        // Compute attention using fused SDPA (handles GQA natively)
        let scale = 1.0 / (hd as f64).sqrt();
        let out = Tensor::scaled_dot_product_attention(&q, &k, &v, scale, mask);

        // Reshape and project output
        let out = out.transpose(1, 2).reshape(&[bsz, seq_len, nqh * hd]);
        let out = self.o_proj.forward(&out);

        out
    }

    fn apply_head_norm(&self, x: &Tensor, norm: &RmsNorm) -> Tensor {
        norm.forward(x)
    }
}

// ============================================================================
// Text decoder MLP (SwiGLU)
// ============================================================================

pub struct TextMlp {
    pub gate_proj: Linear,
    pub up_proj: Linear,
    pub down_proj: Linear,
}

impl TextMlp {
    pub fn load(weights: &HashMap<String, Tensor>, prefix: &str) -> Result<Self> {
        Ok(Self {
            gate_proj: Linear::load(weights, &format!("{}.gate_proj", prefix))?,
            up_proj: Linear::load(weights, &format!("{}.up_proj", prefix))?,
            down_proj: Linear::load(weights, &format!("{}.down_proj", prefix))?,
        })
    }

    pub fn forward(&self, x: &Tensor) -> Tensor {
        let gate = self.gate_proj.forward(x).silu();
        let up = self.up_proj.forward(x);
        self.down_proj.forward(&(gate * up))
    }
}

// ============================================================================
// Text decoder layer
// ============================================================================

pub struct TextDecoderLayer {
    pub input_layernorm: RmsNorm,
    pub self_attn: TextAttention,
    pub post_attention_layernorm: RmsNorm,
    pub mlp: TextMlp,
}

impl TextDecoderLayer {
    pub fn load(
        weights: &HashMap<String, Tensor>,
        prefix: &str,
        num_q_heads: usize,
        num_kv_heads: usize,
        head_dim: usize,
        rms_norm_eps: f64,
    ) -> Result<Self> {
        Ok(Self {
            input_layernorm: RmsNorm::load(
                weights, &format!("{}.input_layernorm", prefix), rms_norm_eps,
            )?,
            self_attn: TextAttention::load(
                weights,
                &format!("{}.self_attn", prefix),
                num_q_heads,
                num_kv_heads,
                head_dim,
                rms_norm_eps,
            )?,
            post_attention_layernorm: RmsNorm::load(
                weights, &format!("{}.post_attention_layernorm", prefix), rms_norm_eps,
            )?,
            mlp: TextMlp::load(weights, &format!("{}.mlp", prefix))?,
        })
    }

    pub fn forward(
        &self,
        x: &Tensor,
        cos: &Tensor,
        sin: &Tensor,
        kv_cache: &mut LayerKvCache,
        mask: Option<&Tensor>,
    ) -> Tensor {
        // Pre-norm + self-attention + residual
        let residual = x;
        let h = self.input_layernorm.forward(x);
        let h = self.self_attn.forward(&h, cos, sin, kv_cache, mask);
        let x = &h + residual;

        // Pre-norm + MLP + residual
        let residual = x.shallow_clone();
        let h = self.post_attention_layernorm.forward(&x);
        let h = self.mlp.forward(&h);
        let out = h + residual;

        out
    }
}

// ============================================================================
// MRoPE (Multimodal Rotary Position Embedding) utilities
// ============================================================================

/// Compute MRoPE cos/sin tensors for the given 3D position IDs.
pub fn compute_mrope_cos_sin(
    position_ids: &[Vec<i64>; 3],
    head_dim: usize,
    rope_theta: f64,
    mrope_section: &[usize],
    interleaved: bool,
    device: Device,
) -> (Tensor, Tensor) {
    let half_dim = head_dim / 2;
    let seq_len = position_ids[0].len();

    // Compute inverse frequencies
    let inv_freq: Vec<f64> = (0..half_dim)
        .map(|i| 1.0 / rope_theta.powf(2.0 * i as f64 / head_dim as f64))
        .collect();

    // Build dim_map: for each freq index (0..half_dim), which MRoPE dim to use (0,1,2)
    let dim_map = if interleaved {
        build_interleaved_dim_map(mrope_section, half_dim)
    } else {
        build_contiguous_dim_map(mrope_section, half_dim)
    };

    // Compute cos/sin for each position
    let mut cos_vals = vec![0.0f32; seq_len * head_dim];
    let mut sin_vals = vec![0.0f32; seq_len * head_dim];

    for t in 0..seq_len {
        for j in 0..half_dim {
            let dim = dim_map[j];
            let pos = position_ids[dim][t] as f64;
            let angle = pos * inv_freq[j];
            let c = angle.cos() as f32;
            let s = angle.sin() as f32;
            // First half
            cos_vals[t * head_dim + j] = c;
            sin_vals[t * head_dim + j] = s;
            // Second half (identical, standard RoPE doubling)
            cos_vals[t * head_dim + j + half_dim] = c;
            sin_vals[t * head_dim + j + half_dim] = s;
        }
    }

    let cos = Tensor::from_slice_f32(&cos_vals)
        .reshape(&[seq_len as i64, head_dim as i64])
        .to_device(device);
    let sin = Tensor::from_slice_f32(&sin_vals)
        .reshape(&[seq_len as i64, head_dim as i64])
        .to_device(device);

    (cos, sin)
}

fn build_contiguous_dim_map(sections: &[usize], total: usize) -> Vec<usize> {
    let mut map = Vec::with_capacity(total);
    for (dim, &size) in sections.iter().enumerate() {
        for _ in 0..size {
            if map.len() >= total {
                break;
            }
            map.push(dim);
        }
    }
    while map.len() < total {
        map.push(sections.len() - 1);
    }
    map
}

fn build_interleaved_dim_map(sections: &[usize], total: usize) -> Vec<usize> {
    let n_dims = sections.len();
    let mut map = Vec::with_capacity(total);
    let mut counts = vec![0usize; n_dims];

    while map.len() < total {
        let prev_len = map.len();
        for dim in 0..n_dims {
            if map.len() >= total {
                break;
            }
            if counts[dim] < sections[dim] {
                map.push(dim);
                counts[dim] += 1;
            }
        }
        if map.len() == prev_len {
            break;
        }
    }

    map
}

#[cfg(feature = "mlx")]
impl TextDecoderLayer {
    /// Quantize every projection in this layer.
    pub fn quantize(&mut self, group_size: i32, bits: i32) {
        let attn = &mut self.self_attn;
        let mlp = &mut self.mlp;
        for linear in [
            &mut attn.q_proj,
            &mut attn.k_proj,
            &mut attn.v_proj,
            &mut attn.o_proj,
            &mut mlp.gate_proj,
            &mut mlp.up_proj,
            &mut mlp.down_proj,
        ] {
            linear.quantize(group_size, bits);
        }
    }
}

#[cfg(all(test, feature = "mlx"))]
mod kv_cache_tests {
    use super::*;

    /// A one-row, one-head cache whose column `i` holds `first + i`.
    fn row(first: f32, len: i64) -> LayerKvCache {
        let mut cache = LayerKvCache::new();
        let values: Vec<f32> = (0..len).map(|i| first + i as f32).collect();
        let columns = Tensor::from_slice_f32(&values).reshape(&[1, 1, len, 1]);
        cache.update_and_fetch(columns.shallow_clone(), columns);
        cache
    }

    /// Reads the whole buffer, since `to_vec_f32` ignores a view's strides.
    fn visible_rows(cache: &LayerKvCache) -> Vec<Vec<f32>> {
        let keys = cache.keys.as_ref().unwrap();
        let capacity = keys.size()[2] as usize;
        keys.to_vec_f32()
            .chunks(capacity)
            .map(|row| row[..cache.offset as usize].to_vec())
            .collect()
    }

    #[test]
    fn rows_end_at_the_write_column_and_shift_when_longer() {
        crate::backend::mlx::stream::init_mlx(false);
        let mut batch = LayerKvCache::new();

        batch.shift_right(2);
        batch.write_row(0, 2, &row(10.0, 2));
        assert_eq!(visible_rows(&batch), vec![vec![10.0, 11.0], vec![0.0, 0.0]]);

        batch.shift_right(1);
        batch.write_row(1, 2, &row(20.0, 3));
        assert_eq!(
            visible_rows(&batch),
            vec![vec![0.0, 10.0, 11.0], vec![20.0, 21.0, 22.0]]
        );

        batch.write_row(0, 2, &row(30.0, 1));
        assert_eq!(
            visible_rows(&batch),
            vec![vec![0.0, 0.0, 30.0], vec![20.0, 21.0, 22.0]]
        );

        batch.drop_leading(2);
        assert_eq!(visible_rows(&batch), vec![vec![30.0], vec![22.0]]);
    }
}
