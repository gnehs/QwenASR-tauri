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

## Continuous batching

Upstream decodes one audio chunk at a time, so every generated token reads
every decoder weight for a single row. QwenASR Studio adds
`AsrInference::transcribe_samples_continuous`, which decodes up to `slots`
chunks with one greedy loop and shares each weight read across them. A slot
whose chunk ends is refilled with the next chunk before the next step, so no
row idles until the longest chunk in a fixed batch finishes. On 32 minutes of
LibriSpeech, fixed batches of 32 ran 442 decoder steps with 41% of rows doing
useful work; continuous batching needs about 215.

When a slot needs a chunk and none is waiting, the next `slots` chunks are
encoded together (see "Batched audio encoder") and prefilled in small groups
(see "Batched prefill"). `KvCache::insert_row` writes a prefilled chunk's
cache into the
batch so it ends at the current write column. All rows share write columns,
so each occupies a suffix of the cache and an additive mask hides the columns
before its start. A prompt longer than the columns written so far moves every
row right first. Each row keeps its own RoPE positions. Once every live row
starts at least 256 columns in, `KvCache::drop_leading` discards those
columns, so attention covers about the longest live row rather than the
whole file.

Chunks finish out of order and arrive as `ContinuousEvent::Finished`; the app
holds each until every earlier chunk is in. A `Progress` event after each
decoder step lists the chunks in flight, and returning `Stop` ends decoding
for cancellation. Each finished chunk carries its own `StreamingStatus`:
`Completed` or `ReachedTokenLimit`.

MLX picks its matmul kernel by row count, so the slot count has narrow sweet
spots. With 8- or 4-bit decoders, B from about 5 to 12 lands in the slow
quantized matrix-vector range; B=16 and B=32 are efficient. With BF16, B=2 is
slower than B=1, B=8 helps and B=16 is best.

On an M5 Pro, 32 minutes of LibriSpeech, interleaved runs against fixed
batches: 1.7B int8 decode 11.6 s to 5.6 s and the whole file 30.1 s to 24.0 s
(WER 1.36% to 1.32%); 0.6B int8 20.6 s to 16.9 s; 1.7B BF16 at B=16 46.1 s
to 34.7 s. Peak memory footprint rose from 6.8 GB to 7.9 GB for 1.7B int8,
since the shared cache spans the oldest live row plus up to 255 dead columns.

Batched kernels reduce in a different order than the single-chunk path, so a
near-tie argmax can pick a different token. On 24 chunks of 30 s, slots=4
matched single-chunk output exactly, and slots=16 differed on 2 chunks by one
comma each (4 of 9,924 characters).

## Persistent MLX build directory

Upstream builds mlx-c and MLX inside Cargo's `OUT_DIR`, so `cargo clean`, a
toolchain upgrade, or any profile change clones and compiles MLX from scratch,
about two minutes of a three-minute release build. When
`QWEN3_ASR_MLX_BUILD_DIR` is set, `build.rs` points CMake at a subdirectory of
it keyed by target, optimization level, debug info, and macOS deployment
target, and CMake rebuilds only what changed. `mlx.metallib` is then linked
into `OUT_DIR/lib`, where the app's bundling script looks for it. The app sets
the variable in `.cargo/config.toml`.

## Required NAX kernels

MLX builds its M5 neural-accelerator (NAX) matmul and attention kernels only
when the macOS SDK and deployment target are 26.2 or newer. Otherwise it
defines `MLX_METAL_NO_NAX` and builds without them, and nothing reports it.
QwenASR Studio targets macOS 26.2, so `build.rs` fails the build when
`MACOSX_DEPLOYMENT_TARGET` is 26.2 or newer and `mlx.metallib` lacks them. On
an M5 Pro with the 1.7B int8 model, NAX cut prefill for 32 minutes of
LibriSpeech from about 15.5 s to 6.3 s and the whole file from about 49 s to
36 s.

## Batched STFT

Upstream's `stft_magnitude` built the spectrogram one frame at a time: a
slice, a window multiply, an `rfft` and an `abs` per 10 ms hop, about 770,000
graph nodes for 32 minutes of audio. It now takes one `as_strided` view of all
frames and runs a single batched `rfft`, which needs the `mlx_as_strided`
binding. The mel spectrogram is lazy, so its cost appeared inside the audio
encoder's time: on 32 minutes of LibriSpeech it fell from about 1.65 s to
0.1 s. Batched and per-frame FFTs round differently, and the transcript
changed on one word of 4,634.

## Batched audio encoder

Upstream encodes one chunk at a time and runs each 8-second encoder window
through the transformer on its own, so a 10-second chunk makes two calls of
about 104 tokens per layer. Those calls are bound by kernel launches: on 32
minutes of LibriSpeech the 1.7B encoder sustained roughly 2 TFLOPS against
about 12 for prefill. `AudioEncoder::forward_batch` takes several mel
spectrograms at once. It runs their one-second conv stem chunks 32 per call,
then right-pads every window from every input to the longest and runs up to
64 windows per transformer call, with an additive mask hiding the padded keys.
Windows attend only within themselves, so batching does not change what each
token sees. `forward` is `forward_batch` with one input.

On the same file the 1.7B int8 encoder fell from about 10.2 s to 4.6 s and the
whole file from 23.4 s to 17.9 s; peak memory rose about 0.2 to 0.6 GB across
the 0.6B, 1.7B int8 and 1.7B BF16 models. Padded batches round differently,
and the 1.7B int8 transcript changed in one word and six punctuation marks of
4,634 words.

The conv stem keeps its activations channels-last. MLX convolves `[N, H, W, C]`
tensors, and upstream's `conv2d` transposed each layer's input in and its
output back to PyTorch's `[N, C, H, W]`; the bias add then materialized the
transposed layout, so every layer copied its activations twice.
`Tensor::conv2d_nhwc` takes and returns channels-last tensors. On the same
file this cut the 1.7B int8 encoder by about 0.3 to 0.4 s with an identical
transcript. Two other stem changes were measured and dropped: running the
convs in BF16, and im2col with a matmul for conv2 and conv3. Each saved at
most 0.2 s and changed the transcript.

## Batched prefill

A chunk's prompt averages about 140 tokens, too few to keep the GPU busy: on
an M5 Pro, prefilling one 150-token prompt of the 1.7B model took 34 ms with
8-bit weights and 62 ms in BF16, while 4 to 8 prompts prefilled together cost
about 22 ms each in both. `TextDecoder::prefill_last_token` takes a batch of
left-padded prompts, with a per-row `padding` count. A causal mask hides each
row's padding keys from its real tokens; a padding query sees only itself, so
no softmax row is fully masked. Each row's RoPE positions start at its first
real token.

Left padding ends every prompt on the same column, which is how the
continuous batch lays rows out, so `KvCache::row` hands each row its slice of
the batched cache for `insert_row`. Each batch of encoded chunks is sorted
longest first, and up to 8 consecutive prompts prefill together while padding
adds at most a quarter of their real tokens. Neighbouring chunks differ too
much in length to group in file order. Longest first also leaves short chunks,
not long ones, for the file's last decoder steps: in file order, grouping left
the long outliers for last, raising the decoder steps on 32 minutes of
LibriSpeech from 210 to 235; sorted, it took 199.

Chunks therefore start decoding out of file order within each batch of
`slots`. The app already holds finished chunks until every earlier one is in.
On that file, with the machine otherwise busy, 1.7B BF16 prefill fell from
13.1 s to 6.7 s, 0.6B int8 from 3.5 s to 2.6 s, and 1.7B int8 by 0.2 to 1.7 s
across runs.

Only GPUs with neural accelerators (M5 and later) batch prefill. Without them
one prompt already fills the GPU: on an M3 Pro, batched 1.7B prefill took 3 to
7% longer than one prompt at a time. `stream::gpu_has_neural_accelerators`
reads the Metal architecture name and applies MLX's own NAX rule; other GPUs
prefill with `max_rows` of 1.

`prefill_batch` and `prefill_group_len` are public because the app's forced
aligner groups its prompts by the same rules.

## Typed scalar reads

MLX's `item` and `data` accessors reinterpret the buffer as the requested type
without converting it. Upstream read `argmax`'s uint32 token as int64, so the
upper half came from the next four bytes in memory. When those were not zero,
the single-chunk decoder missed `<|im_end|>`, kept generating, and transcribed
the chunk a second time after a stray "assistant". It hit one chunk in 200 on
32 minutes of LibriSpeech on some runs, on both M3 and M5. Every `MlxArray`
reader now casts to the type it reads first.
