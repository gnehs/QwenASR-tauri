# QwenASR Studio patches

This directory vendors `second-state/qwen3_asr_rs` commit
`3fa673441682350b12da5c21429fea71ce212023`.

## Decode position budget

Upstream v0.2.0 permits 4,096 generated tokens but precomputes only 512 decode
positions. If a transcription does not emit EOS within 512 tokens, MLX receives
an empty RoPE slice and terminates while reshaping the decoder output.

QwenASR Studio uses Qwen's Transformers default of 512 generated tokens and
derives the position-table capacity from the same constant. This is sufficient
for the app's bounded 30-second audio chunks and prevents runaway repetition.

## Streaming decode callback

Upstream returns text only after the autoregressive decode loop finishes.
QwenASR Studio adds a backward-compatible streaming samples API that reports a
cumulative parsed transcript after each generated token. Its callback can stop
before the next decoder step, which lets the desktop app stream partial text and
cancel an active chunk without changing the final transcription API.

## Decoder activation dtype

Upstream builds RoPE tables, causal masks, and audio-encoder output as F32 while
the safetensors weights are BF16. MLX promotes each mixed matmul to F32, so every
decoder step converted every weight matrix to a fresh F32 copy. QwenASR Studio
casts those inputs to the text decoder's weight dtype (`TextDecoder::dtype`),
matching Qwen's BF16 reference inference. On a 17-minute recording with the
1.7B model this cut decode time from about 111 ms to 15 ms per token.

`Tensor::to_vec_i64` reads a whole integer tensor in one transfer; the forced
aligner uses it to collect timestamp bins without one GPU sync per timestamp.

## Decoder quantization

Upstream runs the text decoder in BF16 only. QwenASR Studio adds optional
load-time affine quantization (group size 64) of the decoder's projections and
LM head, built from the existing BF16 weights with MLX `quantize` and
`quantized_matmul` (`Linear::quantize`, `TextDecoderLayer::quantize`,
`TextDecoder::quantize`, `QuantizedTensor`). The audio encoder and embedding
lookup stay dense. The code is gated on the `mlx` feature.

`AsrInference::load` takes a `decoder_quantization_bits: Option<i32>` argument.
`None` keeps the BF16 decoder. `Some(bits)` quantizes it at load, and non-MLX
builds ignore it. The app passes `Some(8)` for its "Fast mode (8-bit)" setting,
which decodes about 1.7x faster with about 1.5% of characters differing from
BF16.
