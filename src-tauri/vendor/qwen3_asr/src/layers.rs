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

    pub fn forward(&self, x: &Tensor) -> Tensor {
        x.conv2d(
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

    /// See [`crate::text_decoder::KvCache::stack_left_padded`].
    pub fn stack_left_padded(rows: Vec<LayerKvCache>) -> Self {
        let offset = rows.iter().map(|row| row.offset).max().unwrap_or(0);
        let stack = |cached: Vec<(Tensor, i64)>| {
            let padded: Vec<Tensor> = cached
                .into_iter()
                .map(|(tensor, len)| {
                    let visible = tensor.narrow(2, 0, len);
                    if len == offset {
                        return visible;
                    }
                    let mut shape = tensor.size();
                    shape[2] = offset - len;
                    let padding = Tensor::zeros(&shape, tensor.kind(), tensor.device());
                    Tensor::cat(&[padding, visible], 2)
                })
                .collect();
            Tensor::cat(&padded, 0)
        };
        let (keys, values): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .map(|row| {
                (
                    (row.keys.expect("prefilled rows have keys"), row.offset),
                    (row.values.expect("prefilled rows have values"), row.offset),
                )
            })
            .unzip();
        Self {
            keys: Some(stack(keys)),
            values: Some(stack(values)),
            offset,
        }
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
        let capacity = ((required + KV_CACHE_STEP - 1) / KV_CACHE_STEP) * KV_CACHE_STEP;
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
