use crate::tensor::{Device, Tensor};
use anyhow::{Context, Result};
use std::cmp::Reverse;
use std::collections::VecDeque;
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

use crate::audio;
use crate::audio_encoder::AudioEncoder;
use crate::config::AsrConfig;
use crate::layers::compute_mrope_cos_sin;
use crate::mel::WhisperFeatureExtractor;
use crate::text_decoder::{KvCache, TextDecoder, PREFILL_BLOCK_SIZE};
use crate::tokenizer::{AsrTokenizer, AUDIO_PAD_TOKEN_ID, ENDOFTEXT_TOKEN_ID, IM_END_TOKEN_ID};
use crate::weights;

const MEL_SAMPLE_RATE: u32 = 16000;
// Qwen's Transformers backend uses a 512-token generation budget. Keeping
// this limit aligned with the precomputed RoPE table also prevents a missing
// EOS token from reading an empty position slice and terminating MLX.
const MAX_NEW_TOKENS: usize = 512;
// Full tokenizer.decode is linear in all generated IDs. Keep callback polling
// per-token for cancellation, but only rebuild cumulative text periodically.
const STREAMING_DECODE_INTERVAL_TOKENS: usize = 4;

#[derive(Debug, Clone, Default)]
pub struct InferenceTimings {
    pub mel_ms: u128,
    pub audio_encoder_ms: u128,
    pub prompt_ms: u128,
    pub prefill_ms: u128,
    pub decode_ms: u128,
    pub postprocess_ms: u128,
    pub total_ms: u128,
    pub generated_tokens: usize,
}

/// ASR inference engine.
pub struct AsrInference {
    audio_encoder: AudioEncoder,
    text_decoder: TextDecoder,
    mel_extractor: WhisperFeatureExtractor,
    tokenizer: AsrTokenizer,
    config: AsrConfig,
    device: Device,
}

impl AsrInference {
    /// Load model from directory containing config.json, model.safetensors, tokenizer.json
    pub fn load(
        model_dir: &Path,
        device: Device,
        decoder_quantization_bits: Option<i32>,
    ) -> Result<Self> {
        tracing::info!("Loading model from {:?}", model_dir);

        // Load config
        let config = AsrConfig::from_file(&model_dir.join("config.json"))
            .context("Failed to load config")?;

        // Load weights (supports both single-file and sharded safetensors)
        let all_weights =
            weights::load_model_weights(model_dir, device).context("Failed to load weights")?;

        tracing::info!("Loaded {} weight tensors", all_weights.len());

        // Load audio encoder
        tracing::info!("Loading audio encoder...");
        let audio_encoder = AudioEncoder::load(
            &all_weights,
            "thinker.audio_tower",
            &config.thinker_config.audio_config,
            device,
        )
        .context("Failed to load audio encoder")?;

        // Load text decoder
        tracing::info!("Loading text decoder...");
        #[allow(unused_mut)]
        let mut text_decoder = TextDecoder::load(
            &all_weights,
            "thinker.model",
            &config.thinker_config.text_config,
        )
        .context("Failed to load text decoder")?;

        #[cfg(feature = "mlx")]
        if let Some(bits) = decoder_quantization_bits {
            tracing::info!("Quantizing text decoder to {bits}-bit");
            text_decoder.quantize(64, bits);
        }
        #[cfg(not(feature = "mlx"))]
        let _ = decoder_quantization_bits;

        // Load tokenizer
        tracing::info!("Loading tokenizer...");
        let tokenizer = AsrTokenizer::from_dir(model_dir).context("Failed to load tokenizer")?;

        // Create mel feature extractor
        let mel_extractor = WhisperFeatureExtractor::new(
            400, // n_fft
            160, // hop_length
            config.thinker_config.audio_config.num_mel_bins,
            MEL_SAMPLE_RATE,
            device,
        );

        tracing::info!("Model loaded successfully");

        Ok(Self {
            audio_encoder,
            text_decoder,
            mel_extractor,
            tokenizer,
            config,
            device,
        })
    }

    /// Transcribe an audio file.
    pub fn transcribe(&self, audio_path: &str, language: Option<&str>) -> Result<TranscribeResult> {
        self.transcribe_with_context(audio_path, "", language)
    }

    /// Transcribe an audio file with optional context that guides recognition.
    pub fn transcribe_with_context(
        &self,
        audio_path: &str,
        context: &str,
        language: Option<&str>,
    ) -> Result<TranscribeResult> {
        tracing::info!("Loading audio from {}", audio_path);
        let samples = audio::load_audio(audio_path, MEL_SAMPLE_RATE)?;

        self.transcribe_samples_with_context(&samples, context, language)
    }

    /// Transcribe decoded mono audio samples at 16 kHz.
    pub fn transcribe_samples(
        &self,
        samples: &[f32],
        language: Option<&str>,
    ) -> Result<TranscribeResult> {
        self.transcribe_samples_with_context(samples, "", language)
    }

    /// Transcribe decoded mono audio samples at 16 kHz with optional context.
    pub fn transcribe_samples_with_context(
        &self,
        samples: &[f32],
        context: &str,
        language: Option<&str>,
    ) -> Result<TranscribeResult> {
        let result = self
            .transcribe_samples_with_context_impl::<fn(&PartialTranscription) -> StreamingControl>(
                samples, context, language, None,
            )?;
        if result.status == StreamingStatus::ReachedTokenLimit {
            return Err(anyhow::anyhow!(
                "ASR generation reached the {MAX_NEW_TOKENS}-token limit; audio chunk may be truncated"
            ));
        }
        Ok(result.transcription)
    }

    /// Transcribe decoded mono audio samples while reporting each generated token.
    ///
    /// The callback is polled after every non-EOS token so cancellation remains
    /// responsive. Text fields are refreshed periodically and otherwise reuse
    /// the latest parsed snapshot. Returning [`StreamingControl::Stop`] prevents
    /// the next decoder step from starting. Callers must inspect
    /// [`StreamingStatus`] to distinguish a callback stop from completion.
    pub fn transcribe_samples_with_context_streaming<F>(
        &self,
        samples: &[f32],
        context: &str,
        language: Option<&str>,
        on_partial: F,
    ) -> Result<StreamingTranscribeResult>
    where
        F: FnMut(&PartialTranscription) -> StreamingControl,
    {
        self.transcribe_samples_with_context_impl(samples, context, language, Some(on_partial))
    }

    fn transcribe_samples_with_context_impl<F>(
        &self,
        samples: &[f32],
        context: &str,
        language: Option<&str>,
        mut on_partial: Option<F>,
    ) -> Result<StreamingTranscribeResult>
    where
        F: FnMut(&PartialTranscription) -> StreamingControl,
    {
        let inference_started = Instant::now();
        let mut timings = InferenceTimings::default();

        let prompt = self.encode_prompt(samples, context, language, &mut timings)?;
        let duration_seconds = prompt.duration_seconds;
        let seq_len = prompt.seq_len;
        let hidden_states = prompt.hidden_states;

        // Precompute MRoPE cos/sin for all positions (prefill + max decode)
        let prefill_started = Instant::now();
        let text_config = &self.config.thinker_config.text_config;
        // The decode loop and position table must share the same budget.
        let max_total_positions = seq_len + MAX_NEW_TOKENS;
        let (all_cos, all_sin) = self.rope_table(max_total_positions);

        // Prefill cos/sin: positions 0..seq_len
        let cos = all_cos.narrow(0, 0, seq_len as i64);
        let sin = all_sin.narrow(0, 0, seq_len as i64);

        // Step 7: Prefill
        let mut kv_cache = KvCache::new(text_config.num_hidden_layers);

        let logits = self.text_decoder.prefill_last_token(
            &hidden_states,
            &cos,
            &sin,
            &mut kv_cache,
            PREFILL_BLOCK_SIZE,
            &[0],
        );
        // Eval prefill output to materialize computation graph before decode loop
        logits.eval();
        timings.prefill_ms = prefill_started.elapsed().as_millis();

        // Step 8: Autoregressive generation
        let decode_started = Instant::now();
        let mut generated_ids: Vec<i64> = Vec::with_capacity(MAX_NEW_TOKENS);
        let eos_token_ids = [ENDOFTEXT_TOKEN_ID, IM_END_TOKEN_ID];
        let mut streaming_status = StreamingStatus::Completed;
        let mut latest_partial_text: Option<String> = None;

        let mut next_logits = logits.squeeze_dim(1);

        let mut current_pos = seq_len;
        // Derive the loop bound from the actual table capacity so future
        // budget changes cannot make decode positions diverge again.
        for _ in seq_len..max_total_positions {
            let next_token_tensor = next_logits.argmax(-1, false);
            let next_token = next_token_tensor.int64_value(&[0]);

            if eos_token_ids.contains(&next_token) {
                break;
            }

            generated_ids.push(next_token);

            if let Some(on_partial) = on_partial.as_mut() {
                if should_refresh_streaming_text(generated_ids.len()) {
                    latest_partial_text = Some(self.tokenizer.decode(&generated_ids)?);
                }
                let raw_text = latest_partial_text
                    .as_deref()
                    .expect("the first generated token always refreshes streaming text");
                if dispatch_partial(
                    raw_text,
                    language.is_some(),
                    next_token,
                    generated_ids.len(),
                    on_partial,
                ) == StreamingControl::Stop
                {
                    streaming_status = StreamingStatus::StoppedByCallback;
                    break;
                }
            }

            let next_hidden = self.text_decoder.embed(&next_token_tensor).unsqueeze(0);

            // Index into precomputed cos/sin for this position
            let new_cos = all_cos.narrow(0, current_pos as i64, 1);
            let new_sin = all_sin.narrow(0, current_pos as i64, 1);

            // Single-token decode: causal mask is all-zeros (no masking needed)
            next_logits =
                self.text_decoder
                    .forward(&next_hidden, &new_cos, &new_sin, &mut kv_cache, None);
            next_logits = next_logits.squeeze_dim(1);

            current_pos += 1;
        }
        if streaming_status == StreamingStatus::Completed && generated_ids.len() == MAX_NEW_TOKENS {
            streaming_status = StreamingStatus::ReachedTokenLimit;
        }
        timings.decode_ms = decode_started.elapsed().as_millis();

        // Step 9: Parse output
        tracing::info!("Generated {} tokens", generated_ids.len());
        let postprocess_started = Instant::now();
        let raw_text = self.tokenizer.decode(&generated_ids)?;
        tracing::debug!("Raw output: {:?}", raw_text);
        let (language_detected, transcription) = parse_asr_output(&raw_text, language.is_some());
        timings.postprocess_ms = postprocess_started.elapsed().as_millis();
        timings.generated_tokens = generated_ids.len();
        timings.total_ms = inference_started.elapsed().as_millis();

        Ok(StreamingTranscribeResult {
            transcription: TranscribeResult {
                text: transcription,
                language: language_detected,
                raw_output: raw_text,
                duration_seconds,
                timings,
            },
            status: streaming_status,
        })
    }

    /// Mel, audio encoder, and prompt embedding with the audio injected.
    /// Returns `[1, seq_len, hidden]` in the decoder's compute dtype.
    fn encode_prompt(
        &self,
        samples: &[f32],
        context: &str,
        language: Option<&str>,
        timings: &mut InferenceTimings,
    ) -> Result<EncodedPrompt> {
        let audio_embeds = self
            .encode_audio(&[samples], std::slice::from_mut(timings))?
            .pop()
            .expect("one chunk gives one embedding");
        self.embed_prompt(
            &audio_embeds,
            samples_duration_seconds(samples),
            context,
            language,
            timings,
        )
    }

    /// Mel and audio encoder for several chunks in one encoder batch. Each
    /// chunk's timings get the batch's time in proportion to its length.
    fn encode_audio(
        &self,
        chunks: &[&[f32]],
        timings: &mut [InferenceTimings],
    ) -> Result<Vec<Tensor>> {
        let mel_started = Instant::now();
        let mels = chunks
            .iter()
            .map(|samples| self.mel_extractor.extract(samples, self.device))
            .collect::<Result<Vec<_>>>()?;
        let mel_ms = mel_started.elapsed().as_millis();

        let audio_encoder_started = Instant::now();
        let audio_embeds = self.audio_encoder.forward_batch(&mels);
        for embeds in &audio_embeds {
            embeds.eval();
        }
        let audio_encoder_ms = audio_encoder_started.elapsed().as_millis();

        let total_samples: usize = chunks.iter().map(|samples| samples.len()).sum();
        for (samples, timings) in chunks.iter().zip(timings.iter_mut()) {
            let share = |ms: u128| match total_samples {
                0 => ms,
                total => ms * samples.len() as u128 / total as u128,
            };
            timings.mel_ms = share(mel_ms);
            timings.audio_encoder_ms = share(audio_encoder_ms);
        }
        Ok(audio_embeds)
    }

    /// Prompt embedding with `audio_embeds` injected at the audio placeholders.
    fn embed_prompt(
        &self,
        audio_embeds: &Tensor,
        duration_seconds: f64,
        context: &str,
        language: Option<&str>,
        timings: &mut InferenceTimings,
    ) -> Result<EncodedPrompt> {
        let num_audio_tokens = audio_embeds.size()[0] as usize;
        tracing::debug!("Audio encoder: {} tokens", num_audio_tokens);

        let prompt_started = Instant::now();
        let (input_ids, audio_positions) =
            self.build_prompt(num_audio_tokens, context, language)?;
        let seq_len = input_ids.len();

        let input_tensor = Tensor::from_slice_i64(&input_ids).to_device(self.device);
        let token_embeds = self.text_decoder.embed(&input_tensor).unsqueeze(0);

        // Audio placeholders are contiguous. Replace the whole range at once so
        // MLX does not build one full-sequence slice-update node per audio token.
        let prefix = token_embeds.narrow(1, 0, audio_positions.start as i64);
        // Mixing F32 activations into BF16 weights would promote every decoder
        // matmul to F32 and copy each weight matrix on every generated token.
        let compute_dtype = self.text_decoder.dtype();
        let audio = audio_embeds.to_dtype(compute_dtype).unsqueeze(0);
        let suffix = token_embeds.narrow(
            1,
            audio_positions.end as i64,
            (seq_len - audio_positions.end) as i64,
        );
        let hidden_states = Tensor::cat(&[prefix, audio, suffix], 1);
        timings.prompt_ms = prompt_started.elapsed().as_millis();

        Ok(EncodedPrompt {
            hidden_states,
            seq_len,
            duration_seconds,
        })
    }

    /// Text MRoPE cos/sin for positions `0..num_positions`, `[num_positions, head_dim]`.
    /// Text tokens use the same position on all three MRoPE rows.
    fn rope_table(&self, num_positions: usize) -> (Tensor, Tensor) {
        let text_config = &self.config.thinker_config.text_config;
        let positions: Vec<i64> = (0..num_positions as i64).collect();
        let pos_ids: [Vec<i64>; 3] = [positions.clone(), positions.clone(), positions];
        let (cos, sin) = compute_mrope_cos_sin(
            &pos_ids,
            text_config.head_dim,
            text_config.rope_theta,
            &text_config.mrope_section(),
            text_config.mrope_interleaved(),
            self.device,
        );
        let compute_dtype = self.text_decoder.dtype();
        (cos.to_dtype(compute_dtype), sin.to_dtype(compute_dtype))
    }

    /// Transcribes `chunk_count` chunks with continuous batching: up to
    /// `slots` chunks decode together, and a slot whose chunk finishes is
    /// refilled with the next chunk at once, so no row idles until the batch's
    /// longest chunk ends. `load_chunk(i)` supplies chunk `i`'s samples when
    /// it is about to be encoded.
    ///
    /// Chunks finish out of order; each arrives as a `Finished` event. When
    /// the callback returns `Stop`, decoding ends and unfinished chunks get no
    /// event. Returns the summed per-chunk timings, with `decode_ms` covering
    /// only shared decoder steps.
    pub fn transcribe_samples_continuous<L, F>(
        &self,
        chunk_count: usize,
        slots: usize,
        mut load_chunk: L,
        context: &str,
        language: Option<&str>,
        mut on_event: F,
    ) -> Result<InferenceTimings>
    where
        L: FnMut(usize) -> Vec<f32>,
        F: FnMut(ContinuousEvent<'_>) -> StreamingControl,
    {
        anyhow::ensure!(slots > 0, "continuous batching needs at least one slot");
        let started = Instant::now();
        let compute_dtype = self.text_decoder.dtype();
        let num_layers = self.config.thinker_config.text_config.num_hidden_layers;
        let mut totals = InferenceTimings::default();
        let mut rope = RopeTable::new(self, MAX_NEW_TOKENS);
        let mut cache = KvCache::new(num_layers);
        let mut rows: Vec<Option<DecodeRow>> = (0..slots).map(|_| None).collect();
        let mut next_inputs = vec![0i64; slots];
        let mut next_chunk = 0;
        let mut encoded = VecDeque::new();
        let mut prefilled = VecDeque::new();

        loop {
            for slot in 0..slots {
                while rows[slot].is_none()
                    && (!prefilled.is_empty() || !encoded.is_empty() || next_chunk < chunk_count)
                {
                    if prefilled.is_empty() {
                        if encoded.is_empty() {
                            let indices = next_chunk..chunk_count.min(next_chunk + slots);
                            next_chunk = indices.end;
                            encoded =
                                self.encode_chunks(indices, &mut load_chunk, context, language)?;
                            // Longest first: similar lengths prefill together
                            // with little padding, and short chunks, not long
                            // ones, are left for the file's last decoder steps.
                            encoded
                                .make_contiguous()
                                .sort_by_key(|chunk| Reverse(chunk.prompt.seq_len));
                        }
                        let lens: Vec<usize> =
                            encoded.iter().map(|chunk| chunk.prompt.seq_len).collect();
                        let group = encoded.drain(..prefill_group_len(&lens, prefill_batch())).collect();
                        prefilled = self.prefill_rows(group, &mut rope)?;
                    }
                    let Some(PrefilledRow {
                        mut row,
                        cache: row_cache,
                        first_token,
                    }) = prefilled.pop_front()
                    else {
                        break;
                    };
                    let index = row.index;
                    let shift = cache.insert_row(slot, slots, &row_cache);
                    for other in rows.iter_mut().flatten() {
                        other.start += shift;
                    }
                    row.start = cache.seq_len() - row.prompt_len as i64;
                    match row.accept(first_token) {
                        Some(status) => {
                            let result = self.finish_row(row, status, language, &mut totals)?;
                            if on_event(ContinuousEvent::Finished { index, result })
                                == StreamingControl::Stop
                            {
                                return Ok(self.close_totals(totals, started));
                            }
                        }
                        None => {
                            next_inputs[slot] = first_token;
                            rows[slot] = Some(row);
                        }
                    }
                }
            }
            if rows.iter().all(Option::is_none) {
                break;
            }

            let step_started = Instant::now();
            let columns = cache.seq_len() + 1;
            let positions: Vec<i64> = rows
                .iter()
                .map(|row| row.as_ref().map_or(0, DecodeRow::input_position))
                .collect();
            let starts: Vec<Option<i64>> =
                rows.iter().map(|row| row.as_ref().map(|row| row.start)).collect();
            let positions = Tensor::from_slice_i64(&positions).reshape(&[slots as i64, 1]);
            let mask = Tensor::from_slice_f32(&continuous_decode_mask(&starts, columns))
                .reshape(&[slots as i64, 1, 1, columns])
                .to_dtype(compute_dtype);
            let hidden = self
                .text_decoder
                .embed(&Tensor::from_slice_i64(&next_inputs))
                .unsqueeze(1);
            let logits = self.text_decoder.forward(
                &hidden,
                &Tensor::embedding(&rope.cos, &positions),
                &Tensor::embedding(&rope.sin, &positions),
                &mut cache,
                Some(&mask),
            );
            let tokens = logits.squeeze_dim(1).argmax(-1, false).to_vec_i64();
            totals.decode_ms += step_started.elapsed().as_millis();

            for (slot, token) in tokens.into_iter().enumerate() {
                let Some(row) = rows[slot].as_mut() else {
                    continue;
                };
                match row.accept(token) {
                    None => next_inputs[slot] = token,
                    Some(status) => {
                        let row = rows[slot].take().expect("slot holds a row");
                        let index = row.index;
                        let result = self.finish_row(row, status, language, &mut totals)?;
                        if on_event(ContinuousEvent::Finished { index, result })
                            == StreamingControl::Stop
                        {
                            return Ok(self.close_totals(totals, started));
                        }
                    }
                }
            }

            let in_flight: Vec<RowProgress> = rows
                .iter()
                .flatten()
                .map(|row| RowProgress {
                    index: row.index,
                    generated_tokens: row.ids.len(),
                })
                .collect();
            if on_event(ContinuousEvent::Progress {
                in_flight: &in_flight,
            }) == StreamingControl::Stop
            {
                return Ok(self.close_totals(totals, started));
            }

            // Columns before every live row's start are dead. Dropping them
            // keeps attention over roughly the longest live row, not the
            // whole file.
            if let Some(dead) = rows.iter().flatten().map(|row| row.start).min() {
                if dead >= COMPACT_DEAD_COLUMNS {
                    cache.drop_leading(dead);
                    for row in rows.iter_mut().flatten() {
                        row.start -= dead;
                    }
                }
            }
        }

        Ok(self.close_totals(totals, started))
    }

    /// Loads and encodes `indices` as one audio encoder batch.
    fn encode_chunks<L>(
        &self,
        indices: Range<usize>,
        load_chunk: &mut L,
        context: &str,
        language: Option<&str>,
    ) -> Result<VecDeque<EncodedChunk>>
    where
        L: FnMut(usize) -> Vec<f32>,
    {
        let samples: Vec<Vec<f32>> = indices.clone().map(&mut *load_chunk).collect();
        let slices: Vec<&[f32]> = samples.iter().map(Vec::as_slice).collect();
        let mut timings = vec![InferenceTimings::default(); samples.len()];
        let audio_embeds = self.encode_audio(&slices, &mut timings)?;
        indices
            .zip(samples.iter())
            .zip(audio_embeds.iter().zip(timings))
            .map(|((index, samples), (audio_embeds, mut timings))| {
                let prompt = self.embed_prompt(
                    audio_embeds,
                    samples_duration_seconds(samples),
                    context,
                    language,
                    &mut timings,
                )?;
                Ok(EncodedChunk {
                    index,
                    prompt,
                    timings,
                })
            })
            .collect()
    }

    /// Prefills `chunks` together, left-padded so every prompt ends on the
    /// same column, and returns each one's decode state, single-row cache and
    /// first generated token. Short prompts alone leave the GPU underused.
    fn prefill_rows(
        &self,
        chunks: Vec<EncodedChunk>,
        rope: &mut RopeTable,
    ) -> Result<VecDeque<PrefilledRow>> {
        let prefill_started = Instant::now();
        let longest = chunks
            .iter()
            .map(|chunk| chunk.prompt.seq_len)
            .max()
            .expect("at least one chunk");
        rope.ensure(self, longest + MAX_NEW_TOKENS);
        let padding: Vec<i64> = chunks
            .iter()
            .map(|chunk| (longest - chunk.prompt.seq_len) as i64)
            .collect();
        let hidden: Vec<Tensor> = chunks
            .iter()
            .zip(&padding)
            .map(|(chunk, &pad)| {
                let states = &chunk.prompt.hidden_states;
                if pad == 0 {
                    return states.shallow_clone();
                }
                let mut shape = states.size();
                shape[1] = pad;
                let zeros = Tensor::zeros(&shape, states.kind(), states.device());
                Tensor::cat(&[zeros, states.shallow_clone()], 1)
            })
            .collect();
        let positions: Vec<i64> = padding
            .iter()
            .flat_map(|&pad| (0..longest as i64).map(move |column| (column - pad).max(0)))
            .collect();
        let positions =
            Tensor::from_slice_i64(&positions).reshape(&[chunks.len() as i64, longest as i64]);
        let mut batch_cache =
            KvCache::new(self.config.thinker_config.text_config.num_hidden_layers);
        let logits = self.text_decoder.prefill_last_token(
            &Tensor::cat(&hidden, 0),
            &Tensor::embedding(&rope.cos, &positions),
            &Tensor::embedding(&rope.sin, &positions),
            &mut batch_cache,
            PREFILL_BLOCK_SIZE,
            &padding,
        );
        let first_tokens = logits.squeeze_dim(1).argmax(-1, false).to_vec_i64();
        let prefill_ms = prefill_started.elapsed().as_millis();

        let total_tokens: usize = chunks.iter().map(|chunk| chunk.prompt.seq_len).sum();
        Ok(chunks
            .into_iter()
            .zip(padding)
            .zip(first_tokens)
            .enumerate()
            .map(|(i, ((chunk, pad), first_token))| {
                let EncodedChunk {
                    index,
                    prompt,
                    mut timings,
                } = chunk;
                timings.prefill_ms = prefill_ms * prompt.seq_len as u128 / total_tokens as u128;
                PrefilledRow {
                    row: DecodeRow {
                        index,
                        start: 0,
                        prompt_len: prompt.seq_len,
                        ids: Vec::new(),
                        duration_seconds: prompt.duration_seconds,
                        timings,
                    },
                    cache: batch_cache.row(i, pad),
                    first_token,
                }
            })
            .collect())
    }

    fn finish_row(
        &self,
        row: DecodeRow,
        status: StreamingStatus,
        language: Option<&str>,
        totals: &mut InferenceTimings,
    ) -> Result<StreamingTranscribeResult> {
        let mut timings = row.timings;
        let postprocess_started = Instant::now();
        let raw_text = self.tokenizer.decode(&row.ids)?;
        let (language_detected, text) = parse_asr_output(&raw_text, language.is_some());
        timings.postprocess_ms = postprocess_started.elapsed().as_millis();
        timings.generated_tokens = row.ids.len();

        totals.mel_ms += timings.mel_ms;
        totals.audio_encoder_ms += timings.audio_encoder_ms;
        totals.prompt_ms += timings.prompt_ms;
        totals.prefill_ms += timings.prefill_ms;
        totals.postprocess_ms += timings.postprocess_ms;
        totals.generated_tokens += timings.generated_tokens;
        Ok(StreamingTranscribeResult {
            transcription: TranscribeResult {
                text,
                language: language_detected,
                raw_output: raw_text,
                duration_seconds: row.duration_seconds,
                timings,
            },
            status,
        })
    }

    fn close_totals(&self, mut totals: InferenceTimings, started: Instant) -> InferenceTimings {
        totals.total_ms = started.elapsed().as_millis();
        totals
    }

    fn build_prompt(
        &self,
        num_audio_tokens: usize,
        context: &str,
        language: Option<&str>,
    ) -> Result<(Vec<i64>, Range<usize>)> {
        let mut tokens: Vec<i64> = vec![
            151644, // <|im_start|>
            8948,   // system
            198,    // \n
        ];
        tokens.extend(self.tokenizer.encode(context.trim())?);
        tokens.extend_from_slice(&[
            151645, // <|im_end|>
            198,    // \n
            151644, // <|im_start|>
            872,    // user
            198,    // \n
            151669, // <|audio_start|>
        ]);

        let audio_start_pos = tokens.len();
        for _ in 0..num_audio_tokens {
            tokens.push(AUDIO_PAD_TOKEN_ID);
        }
        let audio_positions = audio_start_pos..audio_start_pos + num_audio_tokens;

        tokens.extend_from_slice(&[
            151670, // <|audio_end|>
            151645, // <|im_end|>
            198,    // \n
            151644, // <|im_start|>
        ]);

        if let Some(lang) = language {
            tokens.push(77091); // assistant
            tokens.push(198); // \n
            let prefix = format!("language {}", capitalize_first(lang));
            tokens.extend(self.tokenizer.encode(&prefix)?);
            tokens.push(crate::tokenizer::ASR_TEXT_TOKEN_ID);
        } else {
            tokens.push(77091); // assistant
            tokens.push(198); // \n
        }

        Ok((tokens, audio_positions))
    }
}

fn samples_duration_seconds(samples: &[f32]) -> f64 {
    samples.len() as f64 / MEL_SAMPLE_RATE as f64
}

struct EncodedPrompt {
    hidden_states: Tensor,
    seq_len: usize,
    duration_seconds: f64,
}

/// A prefilled chunk waiting for a decode slot.
struct PrefilledRow {
    row: DecodeRow,
    cache: KvCache,
    first_token: i64,
}

/// Most prompts prefilled in one batch. Per-row cost stops falling at about
/// 4 to 8 rows on M5 Pro. Without neural accelerators one prompt already fills
/// the GPU: on an M3 Pro, batching made 1.7B prefill 3 to 7% slower.
const PREFILL_BATCH: usize = 8;
/// Padding may add at most this fraction of the group's real tokens.
const PREFILL_PADDING_LIMIT: f64 = 0.25;

/// Most prompts to prefill together on this GPU.
pub fn prefill_batch() -> usize {
    #[cfg(feature = "mlx")]
    if crate::backend::mlx::stream::gpu_has_neural_accelerators() {
        return PREFILL_BATCH;
    }
    1
}

/// How many prompts from the front of `lens` to prefill together: up to
/// `max_rows`, stopping before padding to the longest would add more
/// than [`PREFILL_PADDING_LIMIT`] of the real tokens. At least one when
/// `lens` is not empty.
pub fn prefill_group_len(lens: &[usize], max_rows: usize) -> usize {
    let mut longest = 0;
    let mut real = 0;
    for (count, &len) in lens.iter().take(max_rows).enumerate() {
        let next_longest = longest.max(len);
        let next_real = real + len;
        let padding = next_longest * (count + 1) - next_real;
        if count > 0 && padding as f64 > PREFILL_PADDING_LIMIT * next_real as f64 {
            return count;
        }
        longest = next_longest;
        real = next_real;
    }
    lens.len().min(max_rows)
}

/// A chunk whose prompt is encoded and waiting for a decode slot.
struct EncodedChunk {
    index: usize,
    prompt: EncodedPrompt,
    timings: InferenceTimings,
}

/// Once every live row starts at least this many columns in, the batch
/// cache drops those columns. One cache allocation step keeps the copy rare.
const COMPACT_DEAD_COLUMNS: i64 = 256;

/// One chunk decoding in a continuous batch.
struct DecodeRow {
    index: usize,
    /// First batch-cache column this row may attend to.
    start: i64,
    prompt_len: usize,
    ids: Vec<i64>,
    duration_seconds: f64,
    timings: InferenceTimings,
}

impl DecodeRow {
    /// Records a generated token; returns the row's final status once it ends.
    fn accept(&mut self, token: i64) -> Option<StreamingStatus> {
        if [ENDOFTEXT_TOKEN_ID, IM_END_TOKEN_ID].contains(&token) {
            return Some(StreamingStatus::Completed);
        }
        self.ids.push(token);
        (self.ids.len() >= MAX_NEW_TOKENS).then_some(StreamingStatus::ReachedTokenLimit)
    }

    /// RoPE position of the token this row feeds next: its last generated one.
    fn input_position(&self) -> i64 {
        (self.prompt_len + self.ids.len() - 1) as i64
    }
}

/// Text RoPE tables, grown to the longest prompt seen plus the decode budget.
struct RopeTable {
    cos: Tensor,
    sin: Tensor,
    positions: usize,
}

impl RopeTable {
    fn new(inference: &AsrInference, positions: usize) -> Self {
        let (cos, sin) = inference.rope_table(positions);
        Self { cos, sin, positions }
    }

    fn ensure(&mut self, inference: &AsrInference, positions: usize) {
        if positions > self.positions {
            (self.cos, self.sin) = inference.rope_table(positions);
            self.positions = positions;
        }
    }
}

/// Additive `[slots, 1, 1, columns]` decode mask, flattened. A live row sees
/// its columns from `start` on; an empty slot sees only the column being
/// written, so its softmax stays finite.
fn continuous_decode_mask(starts: &[Option<i64>], columns: i64) -> Vec<f32> {
    starts
        .iter()
        .flat_map(|start| {
            let first_visible = start.unwrap_or(columns - 1);
            (0..columns).map(move |column| {
                if column < first_visible {
                    f32::NEG_INFINITY
                } else {
                    0.0
                }
            })
        })
        .collect()
}

/// Result of ASR transcription.
pub struct TranscribeResult {
    pub text: String,
    pub language: String,
    pub raw_output: String,
    pub duration_seconds: f64,
    pub timings: InferenceTimings,
}

/// Control returned by a streaming transcription callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamingControl {
    Continue,
    Stop,
}

/// Indicates how autoregressive decoding terminated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamingStatus {
    Completed,
    StoppedByCallback,
    ReachedTokenLimit,
}

/// Cumulative parsed transcription emitted after a generated token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialTranscription {
    pub text: String,
    pub language: String,
    pub raw_output: String,
    pub latest_token_id: i64,
    pub generated_tokens: usize,
}

/// Result of a streaming transcription, including its termination status.
pub struct StreamingTranscribeResult {
    pub transcription: TranscribeResult,
    pub status: StreamingStatus,
}

/// A chunk still decoding in a continuous batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowProgress {
    pub index: usize,
    pub generated_tokens: usize,
}

/// Reported by `transcribe_samples_continuous`.
pub enum ContinuousEvent<'a> {
    /// A decoder step ran; lists the chunks still decoding.
    Progress { in_flight: &'a [RowProgress] },
    /// Chunk `index` finished. Chunks finish out of order.
    Finished {
        index: usize,
        result: StreamingTranscribeResult,
    },
}

fn dispatch_partial<F>(
    raw_output: &str,
    language_forced: bool,
    latest_token_id: i64,
    generated_tokens: usize,
    on_partial: &mut F,
) -> StreamingControl
where
    F: FnMut(&PartialTranscription) -> StreamingControl,
{
    let (language, text) = parse_asr_output(raw_output, language_forced);
    on_partial(&PartialTranscription {
        text,
        language,
        raw_output: raw_output.to_string(),
        latest_token_id,
        generated_tokens,
    })
}

fn should_refresh_streaming_text(generated_tokens: usize) -> bool {
    generated_tokens == 1 || generated_tokens % STREAMING_DECODE_INTERVAL_TOKENS == 0
}

fn parse_asr_output(raw: &str, language_forced: bool) -> (String, String) {
    if language_forced {
        return ("forced".to_string(), raw.trim().to_string());
    }

    let raw = raw.trim();

    if let Some(rest) = raw.strip_prefix("language ") {
        if let Some(asr_pos) = rest.find("<asr_text>") {
            let lang = rest[..asr_pos].trim().to_string();
            let text = rest[asr_pos + "<asr_text>".len()..].trim().to_string();
            return (lang, text);
        }
        let mut lang_end = 0;
        for (i, c) in rest.char_indices() {
            if c.is_whitespace() || !c.is_alphabetic() {
                lang_end = i;
                break;
            }
            lang_end = i + c.len_utf8();
        }
        if lang_end > 0 {
            let lang = rest[..lang_end].to_string();
            let text = rest[lang_end..].trim().to_string();
            return (lang, text);
        }
    }

    ("unknown".to_string(), raw.to_string())
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_partial_emits_cumulative_parsed_snapshots_and_stops() {
        let mut snapshots = Vec::new();
        let mut callback = |partial: &PartialTranscription| {
            snapshots.push(partial.clone());
            if partial.generated_tokens == 2 {
                StreamingControl::Stop
            } else {
                StreamingControl::Continue
            }
        };

        assert_eq!(
            dispatch_partial(
                "language English<asr_text>Hello",
                false,
                101,
                1,
                &mut callback,
            ),
            StreamingControl::Continue
        );
        assert_eq!(
            dispatch_partial(
                "language English<asr_text>Hello world",
                false,
                202,
                2,
                &mut callback,
            ),
            StreamingControl::Stop
        );

        assert_eq!(snapshots.len(), 2);
        assert_eq!(snapshots[0].language, "English");
        assert_eq!(snapshots[0].text, "Hello");
        assert_eq!(snapshots[0].latest_token_id, 101);
        assert_eq!(snapshots[1].text, "Hello world");
        assert_eq!(
            snapshots[1].raw_output,
            "language English<asr_text>Hello world"
        );
    }

    #[test]
    fn dispatch_partial_marks_forced_language_without_stripping_text() {
        let mut snapshot = None;
        let control = dispatch_partial(" hello ", true, 42, 1, &mut |partial| {
            snapshot = Some(partial.clone());
            StreamingControl::Continue
        });

        assert_eq!(control, StreamingControl::Continue);
        let snapshot = snapshot.expect("callback should receive a snapshot");
        assert_eq!(snapshot.language, "forced");
        assert_eq!(snapshot.text, "hello");
        assert_eq!(snapshot.generated_tokens, 1);
    }

    #[test]
    fn prefill_groups_stop_before_padding_grows_too_large() {
        assert_eq!(prefill_group_len(&[], 8), 0);
        assert_eq!(prefill_group_len(&[300], 8), 1);
        assert_eq!(prefill_group_len(&[100; 12], 8), 8);
        assert_eq!(prefill_group_len(&[100; 12], 1), 1);
        // 120 + 100 pads 20 of 220 real tokens; then 40 would pad 200 of 260.
        assert_eq!(prefill_group_len(&[120, 100, 40, 40], 8), 2);
        assert_eq!(prefill_group_len(&[400, 40, 400], 8), 1);
    }

    #[test]
    fn continuous_mask_shows_each_row_from_its_start() {
        let mask = continuous_decode_mask(&[Some(0), Some(2), None], 4);
        let visible: Vec<bool> = mask.iter().map(|v| *v == 0.0).collect();
        assert_eq!(
            visible,
            vec![
                true, true, true, true, //
                false, false, true, true, //
                false, false, false, true,
            ]
        );
    }

    #[test]
    fn decode_rows_end_on_eos_or_token_limit() {
        let row = || DecodeRow {
            index: 0,
            start: 0,
            prompt_len: 10,
            ids: Vec::new(),
            duration_seconds: 1.0,
            timings: InferenceTimings::default(),
        };

        let mut eos = row();
        assert_eq!(eos.accept(7), None);
        assert_eq!(eos.input_position(), 10);
        assert_eq!(eos.accept(IM_END_TOKEN_ID), Some(StreamingStatus::Completed));
        assert_eq!(eos.ids, vec![7]);

        let mut looping = row();
        for _ in 1..MAX_NEW_TOKENS {
            assert_eq!(looping.accept(7), None);
        }
        assert_eq!(looping.accept(7), Some(StreamingStatus::ReachedTokenLimit));
        assert_eq!(looping.ids.len(), MAX_NEW_TOKENS);
    }

    #[test]
    fn streaming_text_refresh_is_throttled_but_starts_immediately() {
        let refreshes: Vec<usize> = (1..=10)
            .filter(|&tokens| should_refresh_streaming_text(tokens))
            .collect();

        assert_eq!(refreshes, vec![1, 4, 8]);
    }
}
