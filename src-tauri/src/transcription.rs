use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc, Arc, Mutex, OnceLock,
};
use std::thread;
use std::time::{Duration, Instant};

use ferrous_opencc::{config::BuiltinConfig, OpenCC};
use qwen3_asr::{
    inference::{
        AsrInference, ContinuousEvent, InferenceTimings, RowProgress, StreamingControl,
        StreamingStatus, StreamingTranscribeResult, TranscribeResult as QwenTranscribeResult,
    },
    tensor::Device,
};
use serde::Serialize;
use tauri::{ipc::Channel, AppHandle, Emitter};
use unicode_segmentation::UnicodeSegmentation;

use crate::asr_batch::asr_batch_size_for_model;
use crate::audio;
use crate::diarization::{self, SpeakerTurn};
use crate::error::{AppError, AppResult};
use crate::forced_alignment::{
    tokenize_alignment_units, AlignedUnit, AlignmentInput, ForcedAlignerInference,
};
use crate::models::{
    AsrPrecision, TranscribeBatchRequest, TranscribeFileRequest, TranscribeOptions,
    TranscriptSegment, TranscriptWord, TranscriptionProgress, TranscriptionResult,
    TranscriptionTimings, FORCED_ALIGNER_MODEL_ID, SPEAKER_DIARIZATION_MODEL_ID,
};
use crate::paths::{model_dir, model_status};
use crate::srt;
use crate::vad::{self, AudioRange};

const TRANSCRIPTION_PROGRESS_EVENT: &str = "transcription-progress";
const TARGET_SRT_CHARS: usize = 42;
const MIN_SEGMENT_MS: u64 = 900;
const CHINESE_ASR_LANGUAGE: &str = "Chinese";
const TRADITIONAL_CHINESE_LANGUAGE: &str = "chinese";
const SIMPLIFIED_CHINESE_LANGUAGE: &str = "chinese (simplified)";
const PREPARE_PROGRESS_PERCENT: f64 = 2.0;
const MODEL_LOAD_PROGRESS_PERCENT: f64 = 8.0;
const TRANSCRIPTION_WORK_START_PERCENT: f64 = MODEL_LOAD_PROGRESS_PERCENT;
const TRANSCRIPTION_WORK_END_PERCENT: f64 = 99.0;
const VAD_PHASE_START: f64 = 0.0;
const VAD_PHASE_RATIO: f64 = 0.05;
const VAD_PHASE_END: f64 = VAD_PHASE_START + VAD_PHASE_RATIO;
const TRANSCRIBE_PHASE_START: f64 = VAD_PHASE_END;
// Based on the current measurements: VAD is about 5%, ASR about 91%,
// alignment about 4% of the post-model processing time.
const TRANSCRIBE_PHASE_END_WITH_ALIGNMENT: f64 = 0.96;
const TRANSCRIBE_PHASE_END_WITHOUT_ALIGNMENT: f64 = 1.0;
const ALIGN_PHASE_START: f64 = TRANSCRIBE_PHASE_END_WITH_ALIGNMENT;
const ALIGN_PHASE_END: f64 = 1.0;
const ASR_CHUNK_OVERHEAD_MS: u64 = 500;
const STREAM_UPDATE_INTERVAL_MS: u128 = 75;
// The decoder cannot know its final token count before EOS. Advance smoothly
// toward, but never reach, the chunk boundary until decoding actually finishes.
const STREAM_PROGRESS_TOKEN_SCALE: f64 = 16.0;
const STREAM_PROGRESS_MAX_RATIO: f64 = 0.9;
const ASR_ENGINE_IDLE_TTL: Duration = Duration::from_secs(120);
#[cfg(target_os = "macos")]
/// Most chunks aligned per batch. Sixteen 30-second chunks fill one audio
/// encoder batch of 64 windows; the batch is also the progress and
/// cancellation step.
const ALIGNMENT_BATCH: usize = 16;
const MLX_CACHE_LIMIT_BYTES: usize = 1024 * 1024 * 1024;
static S2TW_CONVERTER: OnceLock<OpenCC> = OnceLock::new();
static T2S_CONVERTER: OnceLock<OpenCC> = OnceLock::new();
static INFERENCE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static ASR_ENGINE_CACHE: OnceLock<Mutex<Option<CachedAsrEngine>>> = OnceLock::new();
static ASR_CACHE_REAPER: OnceLock<Option<mpsc::Sender<u64>>> = OnceLock::new();
static ASR_CACHE_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PunctuationProfile {
    Arabic,
    Chinese,
    Indic,
    Japanese,
    Korean,
    General,
}

const ASR_LANGUAGES: &[&str] = &[
    "Chinese",
    "English",
    "Cantonese (Hong Kong accent)",
    "Cantonese (Guangdong accent)",
    "Cantonese",
    "Arabic",
    "German",
    "French",
    "Spanish",
    "Portuguese",
    "Indonesian",
    "Italian",
    "Korean",
    "Russian",
    "Thai",
    "Vietnamese",
    "Japanese",
    "Turkish",
    "Hindi",
    "Malay",
    "Dutch",
    "Swedish",
    "Danish",
    "Finnish",
    "Polish",
    "Czech",
    "Filipino",
    "Persian",
    "Greek",
    "Hungarian",
    "Macedonian",
    "Romanian",
    "Anhui",
    "Dongbei",
    "Fujian",
    "Gansu",
    "Guizhou",
    "Hebei",
    "Henan",
    "Hubei",
    "Hunan",
    "Jiangxi",
    "Ningxia",
    "Shandong",
    "Shaanxi",
    "Shanxi",
    "Sichuan",
    "Tianjin",
    "Yunnan",
    "Zhejiang",
    "Wu language",
    "Minnan language",
];

pub type CancellationToken = Arc<AtomicBool>;

trait ProgressEmitter: Sync {
    fn send(&self, progress: TranscriptionProgress);

    fn streams_partial_transcript(&self) -> bool {
        false
    }
}

impl ProgressEmitter for AppHandle {
    fn send(&self, progress: TranscriptionProgress) {
        let _ = self.emit(TRANSCRIPTION_PROGRESS_EVENT, progress);
    }
}

impl ProgressEmitter for Channel<TranscriptionProgress> {
    fn send(&self, progress: TranscriptionProgress) {
        let _ = Channel::send(self, progress);
    }

    fn streams_partial_transcript(&self) -> bool {
        true
    }
}

#[derive(Clone, Default)]
pub struct TranscriptionControl {
    active: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl TranscriptionControl {
    pub fn register(&self, task_id: &str) -> AppResult<CancellationToken> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if active.contains_key(task_id) {
            return Err(AppError::Transcription(
                "A transcription task with this ID is already running.".into(),
            ));
        }

        let token = Arc::new(AtomicBool::new(false));
        active.insert(task_id.to_string(), Arc::clone(&token));
        Ok(token)
    }

    pub fn cancel(&self, task_id: &str) -> bool {
        let active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(token) = active.get(task_id) else {
            return false;
        };

        token.store(true, Ordering::Release);
        true
    }

    pub fn remove(&self, task_id: &str) {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        active.remove(task_id);
    }
}

fn inference_lock() -> &'static Mutex<()> {
    INFERENCE_LOCK.get_or_init(|| Mutex::new(()))
}

/// Releases an idle ASR engine, waiting for any active inference to finish.
///
/// The Tauri command wrapper lives in `lib.rs`; keeping the resource operation
/// here ensures it follows the same lock order as transcription and TTL expiry.
pub fn release_cached_engine() -> bool {
    let _inference_guard = inference_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    ASR_CACHE_GENERATION.fetch_add(1, Ordering::AcqRel);
    let cached = take_cached_engine();
    let released = cached.is_some();
    drop(cached);
    if released {
        release_mlx_cache("idle ASR model explicitly released");
    }
    released
}

fn check_cancelled(cancel: &CancellationToken) -> AppResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err(AppError::Cancelled("轉錄已終止".into()))
    } else {
        Ok(())
    }
}

pub fn transcribe_file(
    app: Channel<TranscriptionProgress>,
    request: TranscribeFileRequest,
    cancel: CancellationToken,
) -> AppResult<TranscriptionResult> {
    let _inference_guard = inference_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let started = Instant::now();
    let audio_path = request.audio_path.clone();

    let result = transcribe_file_inner(&app, started, request, &cancel);
    if let Err(error) = &result {
        if matches!(error, AppError::Cancelled(_)) {
            emit_progress(
                &app,
                started,
                "cancelled",
                "cancelled",
                "轉錄已終止",
                Some(&audio_path),
                Some(&audio_path),
                1,
                1,
                100.0,
                None,
            );
            return result;
        }

        emit_progress(
            &app,
            started,
            "error",
            "error",
            &format!("轉錄失敗：{error}"),
            Some(&audio_path),
            Some(&audio_path),
            1,
            1,
            100.0,
            None,
        );
    }

    result
}

fn transcribe_file_inner(
    app: &dyn ProgressEmitter,
    started: Instant,
    request: TranscribeFileRequest,
    cancel: &CancellationToken,
) -> AppResult<TranscriptionResult> {
    check_cancelled(cancel)?;
    emit_progress(
        app,
        started,
        "running",
        "preparing",
        "確認模型狀態",
        Some(&request.audio_path),
        Some(&request.audio_path),
        1,
        1,
        PREPARE_PROGRESS_PERCENT,
        None,
    );

    let model_path = ensure_model(&request.options.model_id)?;
    check_cancelled(cancel)?;
    let use_forced_aligner = should_use_forced_aligner(&request.options);
    let aligner_path = use_forced_aligner
        .then(|| ensure_model(FORCED_ALIGNER_MODEL_ID))
        .transpose()?;
    emit_progress(
        app,
        started,
        "running",
        "loadingModel",
        "載入 QwenASR 模型",
        Some(&request.audio_path),
        Some(&request.audio_path),
        1,
        1,
        MODEL_LOAD_PROGRESS_PERCENT,
        None,
    );

    let device = default_device();
    let mut memory_guard = MlxTaskMemoryGuard::new();
    let asr_range_end = if use_forced_aligner {
        progress_between(
            TRANSCRIPTION_WORK_START_PERCENT,
            TRANSCRIPTION_WORK_END_PERCENT,
            TRANSCRIBE_PHASE_END_WITH_ALIGNMENT,
        )
    } else {
        progress_between(
            TRANSCRIPTION_WORK_START_PERCENT,
            TRANSCRIPTION_WORK_END_PERCENT,
            TRANSCRIBE_PHASE_END_WITHOUT_ALIGNMENT,
        )
    };
    // Audio decoding and VAD use only the CPU, so they run while the model
    // loads instead of after it.
    let (engine, speech) = thread::scope(|scope| {
        let speech = scope.spawn(|| {
            prepare_speech(
                app,
                started,
                &request.audio_path,
                &request.options,
                1,
                1,
                TRANSCRIPTION_WORK_START_PERCENT,
                asr_range_end,
                cancel,
            )
        });
        let engine = load_engine_for_task(&model_path, device, request.options.asr_precision);
        let speech = speech
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        (engine, speech)
    });
    let engine = engine?;
    let speech = speech?;
    check_cancelled(cancel)?;
    let mut pending = transcribe_speech(
        app,
        started,
        &engine,
        &model_path,
        &request.audio_path,
        &request.options,
        1,
        1,
        TRANSCRIPTION_WORK_START_PERCENT,
        asr_range_end,
        speech,
        cancel,
    )?;
    pending.range_start = if use_forced_aligner {
        progress_between(
            TRANSCRIPTION_WORK_START_PERCENT,
            TRANSCRIPTION_WORK_END_PERCENT,
            ALIGN_PHASE_START,
        )
    } else {
        asr_range_end
    };
    pending.range_end = progress_between(
        TRANSCRIPTION_WORK_START_PERCENT,
        TRANSCRIPTION_WORK_END_PERCENT,
        ALIGN_PHASE_END,
    );
    if use_forced_aligner {
        drop(engine);
        release_mlx_cache("ASR model unloaded");
    } else {
        if cache_engine(model_path.clone(), request.options.asr_precision, engine) {
            memory_guard.preserve_cache();
        } else {
            memory_guard.clear_now("ASR model cache unavailable");
        }
    }
    check_cancelled(cancel)?;
    let aligner = load_aligner_after_transcription(
        app,
        started,
        aligner_path.as_deref(),
        device,
        Some(&request.audio_path),
        1,
        1,
        progress_between(
            TRANSCRIPTION_WORK_START_PERCENT,
            TRANSCRIPTION_WORK_END_PERCENT,
            ALIGN_PHASE_START,
        ),
    )?;
    check_cancelled(cancel)?;
    let mut result =
        finalize_transcription_with_context(app, started, aligner.as_ref(), pending, cancel)?;
    drop(aligner);
    if use_forced_aligner {
        memory_guard.clear_now("ForcedAligner unloaded after transcription");
    }
    result.duration_ms = started.elapsed().as_millis();
    result.timings.total_ms = result.duration_ms;
    if let Some(json_path) = result.json_path.as_deref() {
        rewrite_json_payload(
            Path::new(json_path),
            &result.audio_path,
            result.detected_language.as_deref(),
            &result.language_source,
            &result.alignment_status,
            result.alignment_coverage,
            &result.text,
            &result.segments,
            &result.words,
            result.duration_ms,
            &result.timings,
        )?;
    }

    emit_progress(
        app,
        started,
        "complete",
        "complete",
        "轉錄完成",
        Some(&request.audio_path),
        Some(&request.audio_path),
        1,
        1,
        100.0,
        Some(0),
    );

    Ok(result)
}

struct BenchmarkEmitter {
    stream: bool,
    chunk_ranges_ms: std::sync::Mutex<std::collections::BTreeSet<(u64, u64)>>,
}

impl ProgressEmitter for BenchmarkEmitter {
    fn send(&self, progress: TranscriptionProgress) {
        if let (Some(speech_ms), Some(skipped_ms), Some(0)) = (
            progress.total_speech_ms,
            progress.skipped_silence_ms,
            progress.processed_audio_ms,
        ) {
            eprintln!("vad: speech {speech_ms} ms, skipped {skipped_ms} ms");
        }
        if let (Some(start_ms), Some(end_ms)) = (progress.chunk_start_ms, progress.chunk_end_ms) {
            if let Ok(mut ranges) = self.chunk_ranges_ms.lock() {
                ranges.insert((start_ms, end_ms));
            }
        }
    }

    fn streams_partial_transcript(&self) -> bool {
        self.stream
    }
}

#[doc(hidden)]
pub fn benchmark_transcribe_file(
    audio_path: &str,
    options: TranscribeOptions,
    stream_partial_transcript: bool,
) -> AppResult<TranscriptionResult> {
    let emitter = BenchmarkEmitter {
        stream: stream_partial_transcript,
        chunk_ranges_ms: Default::default(),
    };
    let request = TranscribeFileRequest {
        task_id: "benchmark".to_string(),
        audio_path: audio_path.to_string(),
        options,
    };
    let result = transcribe_file_inner(
        &emitter,
        Instant::now(),
        request,
        &Arc::new(AtomicBool::new(false)),
    );
    if let Ok(ranges) = emitter.chunk_ranges_ms.lock() {
        for (start_ms, end_ms) in ranges.iter() {
            eprintln!("vad-chunk {start_ms} {end_ms}");
        }
    }
    result
}

pub fn transcribe_batch(
    app: AppHandle,
    request: TranscribeBatchRequest,
) -> AppResult<Vec<TranscriptionResult>> {
    let _inference_guard = inference_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let started = Instant::now();
    let cancel = Arc::new(AtomicBool::new(false));
    if request.audio_paths.is_empty() {
        emit_progress(
            &app,
            started,
            "error",
            "error",
            "沒有選取音訊檔案",
            None,
            None,
            0,
            0,
            100.0,
            None,
        );
        return Err(AppError::Transcription("No audio files selected.".into()));
    }

    emit_progress(
        &app,
        started,
        "running",
        "preparing",
        "確認模型與批次佇列",
        None,
        None,
        0,
        request.audio_paths.len(),
        PREPARE_PROGRESS_PERCENT,
        None,
    );

    let model_path = ensure_model(&request.options.model_id)?;
    let use_forced_aligner = should_use_forced_aligner(&request.options);
    let aligner_path = use_forced_aligner
        .then(|| ensure_model(FORCED_ALIGNER_MODEL_ID))
        .transpose()?;
    emit_progress(
        &app,
        started,
        "running",
        "loadingModel",
        "載入 QwenASR 模型",
        None,
        None,
        0,
        request.audio_paths.len(),
        MODEL_LOAD_PROGRESS_PERCENT,
        None,
    );

    let device = default_device();
    let mut memory_guard = MlxTaskMemoryGuard::new();
    let engine = load_engine_for_task(&model_path, device, request.options.asr_precision)?;
    let total = request.audio_paths.len();
    let mut pending_results = Vec::with_capacity(total);

    for (index, audio_path) in request.audio_paths.iter().enumerate() {
        let file_index = index + 1;
        let asr_request_end = progress_between(
            TRANSCRIPTION_WORK_START_PERCENT,
            TRANSCRIPTION_WORK_END_PERCENT,
            if use_forced_aligner {
                TRANSCRIBE_PHASE_END_WITH_ALIGNMENT
            } else {
                TRANSCRIBE_PHASE_END_WITHOUT_ALIGNMENT
            },
        );
        let range_start = progress_between(
            TRANSCRIPTION_WORK_START_PERCENT,
            asr_request_end,
            index as f64 / total as f64,
        );
        let range_end = progress_between(
            TRANSCRIPTION_WORK_START_PERCENT,
            asr_request_end,
            file_index as f64 / total as f64,
        );

        let pending = match transcribe_with_context(
            &app,
            started,
            &engine,
            &model_path,
            audio_path,
            &request.options,
            file_index,
            total,
            range_start,
            range_end,
            &cancel,
        ) {
            Ok(result) => result,
            Err(error) => {
                emit_progress(
                    &app,
                    started,
                    "error",
                    "error",
                    &format!("轉錄失敗：{error}"),
                    Some(audio_path),
                    Some(audio_path),
                    file_index,
                    total,
                    range_end,
                    None,
                );
                return Err(error);
            }
        };
        let mut pending = pending;
        if use_forced_aligner {
            let align_request_start = progress_between(
                TRANSCRIPTION_WORK_START_PERCENT,
                TRANSCRIPTION_WORK_END_PERCENT,
                ALIGN_PHASE_START,
            );
            let align_request_end = progress_between(
                TRANSCRIPTION_WORK_START_PERCENT,
                TRANSCRIPTION_WORK_END_PERCENT,
                ALIGN_PHASE_END,
            );
            pending.range_start = progress_between(
                align_request_start,
                align_request_end,
                index as f64 / total as f64,
            );
            pending.range_end = progress_between(
                align_request_start,
                align_request_end,
                file_index as f64 / total as f64,
            );
        } else {
            pending.range_start = range_end;
            pending.range_end = range_end;
        }
        pending_results.push(pending);
    }

    if use_forced_aligner {
        drop(engine);
        release_mlx_cache("ASR model unloaded before batch alignment");
    } else {
        if cache_engine(model_path.clone(), request.options.asr_precision, engine) {
            memory_guard.preserve_cache();
        } else {
            memory_guard.clear_now("ASR model cache unavailable");
        }
    }
    let aligner = load_aligner_after_transcription(
        &app,
        started,
        aligner_path.as_deref(),
        device,
        None,
        total,
        total,
        progress_between(
            TRANSCRIPTION_WORK_START_PERCENT,
            TRANSCRIPTION_WORK_END_PERCENT,
            ALIGN_PHASE_START,
        ),
    )?;
    let mut results = Vec::with_capacity(total);
    for pending in pending_results {
        let audio_path = pending.audio_path.clone();
        let file_index = pending.file_index;
        let range_end = pending.range_end;
        let result = match finalize_transcription_with_context(
            &app,
            started,
            aligner.as_ref(),
            pending,
            &cancel,
        ) {
            Ok(result) => result,
            Err(error) => {
                emit_progress(
                    &app,
                    started,
                    "error",
                    "error",
                    &format!("轉錄失敗：{error}"),
                    Some(&audio_path),
                    Some(&audio_path),
                    file_index,
                    total,
                    range_end,
                    None,
                );
                return Err(error);
            }
        };
        results.push(result);
    }
    drop(aligner);
    if use_forced_aligner {
        memory_guard.clear_now("ForcedAligner unloaded after batch transcription");
    }

    emit_progress(
        &app,
        started,
        "complete",
        "complete",
        "批次轉錄完成",
        None,
        None,
        total,
        total,
        100.0,
        Some(0),
    );

    Ok(results)
}

#[allow(clippy::too_many_arguments)]
fn emit_progress(
    app: &dyn ProgressEmitter,
    started: Instant,
    state: &str,
    phase: &str,
    message: &str,
    audio_path: Option<&str>,
    current_file: Option<&str>,
    file_index: usize,
    total_files: usize,
    percent: f64,
    eta_ms: Option<u128>,
) {
    emit_progress_with_metrics(
        app,
        started,
        state,
        phase,
        message,
        audio_path,
        current_file,
        file_index,
        total_files,
        percent,
        eta_ms,
        None,
    );
}

#[derive(Debug, Clone, Default)]
struct ProgressMetrics {
    chunk_index: Option<usize>,
    total_chunks: Option<usize>,
    chunk_start_ms: Option<u64>,
    chunk_end_ms: Option<u64>,
    processed_audio_ms: Option<u64>,
    total_speech_ms: Option<u64>,
    skipped_silence_ms: Option<u64>,
    partial_segments_start: Option<usize>,
    partial_segments: Option<Vec<TranscriptSegment>>,
    timings: Option<TranscriptionTimings>,
}

#[allow(clippy::too_many_arguments)]
fn emit_progress_with_metrics(
    app: &dyn ProgressEmitter,
    started: Instant,
    state: &str,
    phase: &str,
    message: &str,
    audio_path: Option<&str>,
    current_file: Option<&str>,
    file_index: usize,
    total_files: usize,
    percent: f64,
    eta_ms: Option<u128>,
    metrics: Option<ProgressMetrics>,
) {
    let percent = clamp_percent(percent);
    let metrics = metrics.unwrap_or_default();
    let eta_ms = match state {
        "complete" => Some(0),
        "error" => None,
        _ => eta_ms,
    };

    app.send(TranscriptionProgress {
        state: state.to_string(),
        phase: phase.to_string(),
        message: message.to_string(),
        audio_path: audio_path.map(str::to_string),
        current_file: current_file.map(str::to_string),
        file_index,
        total_files,
        percent,
        elapsed_ms: started.elapsed().as_millis(),
        eta_ms,
        chunk_index: metrics.chunk_index,
        total_chunks: metrics.total_chunks,
        chunk_start_ms: metrics.chunk_start_ms,
        chunk_end_ms: metrics.chunk_end_ms,
        processed_audio_ms: metrics.processed_audio_ms,
        total_speech_ms: metrics.total_speech_ms,
        skipped_silence_ms: metrics.skipped_silence_ms,
        partial_segments_start: metrics.partial_segments_start,
        partial_segments: metrics.partial_segments,
        timings: metrics.timings,
    });
}

#[allow(clippy::too_many_arguments)]
fn emit_chunk_progress(
    app: &dyn ProgressEmitter,
    progress_started: Instant,
    audio_path: &str,
    file_index: usize,
    total_files: usize,
    chunk_index: usize,
    total_chunks: usize,
    chunk: AudioRange,
    processed_audio_ms: u64,
    total_speech_ms: u64,
    skipped_silence_ms: u64,
    percent: f64,
    eta_ms: Option<u128>,
    phase: &str,
    message: &str,
    partial_segments_start: Option<usize>,
    partial_segments: Option<Vec<TranscriptSegment>>,
    timings: Option<TranscriptionTimings>,
) {
    emit_progress_with_metrics(
        app,
        progress_started,
        "running",
        phase,
        message,
        Some(audio_path),
        Some(audio_path),
        file_index,
        total_files,
        percent,
        eta_ms,
        Some(ProgressMetrics {
            chunk_index: Some(chunk_index),
            total_chunks: Some(total_chunks),
            chunk_start_ms: Some(chunk.start_ms()),
            chunk_end_ms: Some(chunk.end_ms()),
            processed_audio_ms: Some(processed_audio_ms),
            total_speech_ms: Some(total_speech_ms),
            skipped_silence_ms: Some(skipped_silence_ms),
            partial_segments_start,
            partial_segments,
            timings,
        }),
    );
}

fn clamp_percent(percent: f64) -> f64 {
    if percent.is_finite() {
        percent.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

fn progress_between(start: f64, end: f64, ratio: f64) -> f64 {
    start + (end - start).max(0.0) * ratio.clamp(0.0, 1.0)
}

fn estimated_stream_progress_ratio(generated_tokens: usize) -> f64 {
    let generated_tokens = generated_tokens as f64;
    STREAM_PROGRESS_MAX_RATIO
        * (generated_tokens / (generated_tokens + STREAM_PROGRESS_TOKEN_SCALE))
}

fn estimate_remaining_ms(started: Instant, processed_ms: u64, total_ms: u64) -> Option<u128> {
    let elapsed_ms = started.elapsed().as_millis();
    if elapsed_ms < 800 {
        return None;
    }

    estimate_remaining_ms_from_elapsed(elapsed_ms, processed_ms, total_ms)
}

fn estimate_remaining_ms_from_elapsed(
    elapsed_ms: u128,
    processed_ms: u64,
    total_ms: u64,
) -> Option<u128> {
    if processed_ms == 0 || processed_ms >= total_ms {
        return None;
    }

    let elapsed = elapsed_ms as f64;
    let remaining_ms = total_ms.saturating_sub(processed_ms);
    let remaining = elapsed * (remaining_ms as f64 / processed_ms as f64);
    Some(remaining.max(0.0).round() as u128)
}

fn ensure_model(model_id: &str) -> AppResult<PathBuf> {
    let status = model_status(model_id)?;
    if !status.installed {
        return Err(AppError::Model(format!(
            "{} is not installed. Missing: {}",
            status.title,
            status.missing_files.join(", ")
        )));
    }
    model_dir(model_id)
}

fn load_engine(
    model_path: &Path,
    device: Device,
    precision: AsrPrecision,
) -> AppResult<AsrInference> {
    AsrInference::load(model_path, device, precision.quantization_bits()).map_err(|error| {
        AppError::Model(format!(
            "Failed to load model from {}: {error}",
            model_path.display()
        ))
    })
}

struct CachedAsrEngine {
    model_path: PathBuf,
    precision: AsrPrecision,
    engine: AsrInference,
    last_used: Instant,
    generation: u64,
}

fn asr_engine_cache() -> &'static Mutex<Option<CachedAsrEngine>> {
    ASR_ENGINE_CACHE.get_or_init(|| Mutex::new(None))
}

fn take_cached_engine() -> Option<CachedAsrEngine> {
    asr_engine_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
}

fn should_reuse_cached_engine(
    cached_model_path: &Path,
    cached_precision: AsrPrecision,
    requested_model_path: &Path,
    requested_precision: AsrPrecision,
    idle: Duration,
) -> bool {
    cached_model_path == requested_model_path
        && cached_precision == requested_precision
        && idle <= ASR_ENGINE_IDLE_TTL
}

fn load_engine_for_task(
    model_path: &Path,
    device: Device,
    precision: AsrPrecision,
) -> AppResult<AsrInference> {
    if let Some(cached) = take_cached_engine() {
        ASR_CACHE_GENERATION.fetch_add(1, Ordering::AcqRel);
        if should_reuse_cached_engine(
            &cached.model_path,
            cached.precision,
            model_path,
            precision,
            cached.last_used.elapsed(),
        ) {
            return Ok(cached.engine);
        }

        drop(cached);
        release_mlx_cache("stale or different ASR model unloaded");
    }

    load_engine(model_path, device, precision)
}

fn cache_engine(model_path: PathBuf, precision: AsrPrecision, engine: AsrInference) -> bool {
    let Some(reaper) = asr_cache_reaper() else {
        drop(engine);
        return false;
    };
    let generation = ASR_CACHE_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let replaced = asr_engine_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .replace(CachedAsrEngine {
            model_path,
            precision,
            engine,
            last_used: Instant::now(),
            generation,
        });
    debug_assert!(replaced.is_none());
    drop(replaced);

    if reaper.send(generation).is_err() {
        drop(take_cached_engine());
        return false;
    }
    true
}

fn asr_cache_reaper() -> Option<&'static mpsc::Sender<u64>> {
    ASR_CACHE_REAPER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel();
            match thread::Builder::new()
                .name("asr-cache-reaper".into())
                .spawn(move || run_asr_cache_reaper(receiver))
            {
                Ok(_) => Some(sender),
                Err(error) => {
                    eprintln!("failed to start ASR cache reaper: {error}");
                    None
                }
            }
        })
        .as_ref()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheReaperAction {
    KeepRunning,
    ExpireCurrent,
}

fn cache_reaper_action(observed_generation: u64, current_generation: u64) -> CacheReaperAction {
    if observed_generation == current_generation {
        CacheReaperAction::ExpireCurrent
    } else {
        CacheReaperAction::KeepRunning
    }
}

fn run_asr_cache_reaper(receiver: mpsc::Receiver<u64>) {
    while let Ok(mut generation) = receiver.recv() {
        loop {
            match receiver.recv_timeout(ASR_ENGINE_IDLE_TTL) {
                Ok(newer_generation) => generation = newer_generation,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }

        let _inference_guard = inference_lock()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if cache_reaper_action(generation, ASR_CACHE_GENERATION.load(Ordering::Acquire))
            == CacheReaperAction::KeepRunning
        {
            continue;
        }

        let expired = {
            let mut cache = asr_engine_cache()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if cache.as_ref().is_some_and(|cached| {
                cached.generation == generation && cached.last_used.elapsed() >= ASR_ENGINE_IDLE_TTL
            }) {
                cache.take()
            } else {
                None
            }
        };
        if expired.is_some() {
            drop(expired);
            release_mlx_cache("idle ASR model TTL expired");
        }
    }
}

fn load_forced_aligner(model_path: &Path, device: Device) -> AppResult<ForcedAlignerInference> {
    ForcedAlignerInference::load(model_path, device)
}

#[allow(clippy::too_many_arguments)]
fn load_aligner_after_transcription(
    app: &dyn ProgressEmitter,
    started: Instant,
    model_path: Option<&Path>,
    device: Device,
    audio_path: Option<&str>,
    file_index: usize,
    total_files: usize,
    percent: f64,
) -> AppResult<Option<ForcedAlignerInference>> {
    let Some(model_path) = model_path else {
        return Ok(None);
    };

    emit_progress(
        app,
        started,
        "running",
        "loadingModel",
        "ASR 轉錄完成，載入 ForcedAligner 模型",
        audio_path,
        audio_path,
        file_index,
        total_files,
        percent,
        None,
    );

    load_forced_aligner(model_path, device).map(Some)
}

struct PendingChunk {
    chunk_index: usize,
    range: AudioRange,
    raw_text: String,
    output_text: String,
    alignment_language: Option<&'static str>,
    punctuation_profile: PunctuationProfile,
}

struct PendingTranscription {
    prepared_audio: audio::PreparedAudio,
    audio_path: String,
    options: TranscribeOptions,
    file_index: usize,
    total_files: usize,
    range_start: f64,
    range_end: f64,
    total_chunks: usize,
    total_speech_ms: u64,
    skipped_silence_ms: u64,
    transcript_parts: Vec<String>,
    detected_language: Option<String>,
    language_source: String,
    vad_estimated_segments: Vec<TranscriptSegment>,
    chunks: Vec<PendingChunk>,
    speaker_turns: Vec<SpeakerTurn>,
    duration_ms: u128,
    timings: TranscriptionTimings,
}

fn default_device() -> Device {
    #[cfg(target_os = "macos")]
    {
        qwen3_asr::backend::mlx::stream::init_mlx(true);
        configure_mlx_memory();
        Device::Gpu(0)
    }

    #[cfg(not(target_os = "macos"))]
    {
        if tch::Cuda::is_available() {
            Device::Gpu(0)
        } else {
            Device::Cpu
        }
    }
}

struct MlxTaskMemoryGuard {
    cleaned: bool,
}

impl MlxTaskMemoryGuard {
    fn new() -> Self {
        Self { cleaned: false }
    }

    fn clear_now(&mut self, stage: &str) {
        release_mlx_cache(stage);
        self.cleaned = true;
    }

    fn preserve_cache(&mut self) {
        self.cleaned = true;
    }
}

impl Drop for MlxTaskMemoryGuard {
    fn drop(&mut self) {
        if !self.cleaned {
            release_mlx_cache("transcription stopped before completion");
        }
    }
}

#[cfg(target_os = "macos")]
fn configure_mlx_memory() {
    static CONFIGURED: OnceLock<()> = OnceLock::new();
    CONFIGURED.get_or_init(|| {
        if let Err(status) = qwen3_asr::backend::mlx::memory::set_cache_limit(MLX_CACHE_LIMIT_BYTES)
        {
            eprintln!("MLX failed to set the cache limit (status {status})");
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn configure_mlx_memory() {}

#[cfg(target_os = "macos")]
fn release_mlx_cache(stage: &str) {
    use qwen3_asr::backend::mlx::{memory, stream};

    stream::synchronize();
    let before = memory::stats().ok();
    if let Err(status) = memory::clear_cache() {
        eprintln!("MLX failed to clear the memory cache after {stage} (status {status})");
        return;
    }
    let after = memory::stats().ok();

    if let (Some(before), Some(after)) = (before, after) {
        const MIB: f64 = 1024.0 * 1024.0;
        eprintln!(
            "MLX memory after {stage}: active {:.1} MiB, cache {:.1} -> {:.1} MiB, peak {:.1} MiB",
            after.active as f64 / MIB,
            before.cache as f64 / MIB,
            after.cache as f64 / MIB,
            after.peak as f64 / MIB,
        );
    }
    let _ = memory::reset_peak();
}

#[cfg(not(target_os = "macos"))]
fn release_mlx_cache(_stage: &str) {}

#[allow(clippy::too_many_arguments)]
fn transcribe_with_context(
    app: &dyn ProgressEmitter,
    progress_started: Instant,
    engine: &AsrInference,
    model_path: &Path,
    audio_path: &str,
    options: &TranscribeOptions,
    file_index: usize,
    total_files: usize,
    range_start: f64,
    range_end: f64,
    cancel: &CancellationToken,
) -> AppResult<PendingTranscription> {
    let speech = prepare_speech(
        app,
        progress_started,
        audio_path,
        options,
        file_index,
        total_files,
        range_start,
        range_end,
        cancel,
    )?;
    transcribe_speech(
        app,
        progress_started,
        engine,
        model_path,
        audio_path,
        options,
        file_index,
        total_files,
        range_start,
        range_end,
        speech,
        cancel,
    )
}

/// A file decoded, normalized and split into speech chunks, ready for ASR.
struct PreparedSpeech {
    started: Instant,
    prepared_audio: audio::PreparedAudio,
    normalized_samples: Vec<i16>,
    chunks: Vec<vad::AudioRange>,
    total_chunk_audio_ms: u64,
    skipped_silence_ms: u64,
    timings: TranscriptionTimings,
}

/// Audio decoding and voice activity detection. Uses only the CPU, so it can
/// run while the ASR model loads.
#[allow(clippy::too_many_arguments)]
fn prepare_speech(
    app: &dyn ProgressEmitter,
    progress_started: Instant,
    audio_path: &str,
    options: &TranscribeOptions,
    file_index: usize,
    total_files: usize,
    range_start: f64,
    range_end: f64,
    cancel: &CancellationToken,
) -> AppResult<PreparedSpeech> {
    check_cancelled(cancel)?;
    let started = Instant::now();
    let mut timings = TranscriptionTimings::default();
    emit_progress(
        app,
        progress_started,
        "running",
        "loadingAudio",
        "讀取與正規化音訊",
        Some(audio_path),
        Some(audio_path),
        file_index,
        total_files,
        range_start,
        None,
    );

    let audio_prepare_started = Instant::now();
    let prepared_audio = audio::prepare_audio_for_asr(audio_path)?;
    let normalized_samples = audio::read_normalized_i16(prepared_audio.inference_path())?;
    check_cancelled(cancel)?;
    timings.audio_prepare_ms = audio_prepare_started.elapsed().as_millis();
    let analysis_percent = progress_between(range_start, range_end, VAD_PHASE_START);
    let analysis_message = if options.auto_skip_non_speech {
        "偵測語音與靜音片段"
    } else {
        "保留完整音訊片段"
    };
    emit_progress(
        app,
        progress_started,
        "running",
        "analyzingAudio",
        analysis_message,
        Some(audio_path),
        Some(audio_path),
        file_index,
        total_files,
        analysis_percent,
        None,
    );

    let mut last_vad_percent = analysis_percent;
    let mut last_vad_message = "";
    let vad_started = Instant::now();
    let cancel_for_vad = Arc::clone(cancel);
    let vad_analysis = vad::analyze_with_options(
        &normalized_samples,
        options.auto_skip_non_speech,
        |vad_progress| {
            if cancel_for_vad.load(Ordering::Relaxed) {
                return;
            }

            let file_ratio = progress_between(VAD_PHASE_START, VAD_PHASE_END, vad_progress.ratio);
            let percent = progress_between(range_start, range_end, file_ratio);
            let message_changed = vad_progress.message != last_vad_message;
            let moved_enough = percent - last_vad_percent >= 0.5;
            if message_changed || moved_enough || vad_progress.ratio >= 1.0 {
                last_vad_percent = percent;
                last_vad_message = vad_progress.message;
                emit_progress(
                    app,
                    progress_started,
                    "running",
                    "analyzingAudio",
                    vad_progress.message,
                    Some(audio_path),
                    Some(audio_path),
                    file_index,
                    total_files,
                    percent,
                    None,
                );
            }
        },
    )?;
    check_cancelled(cancel)?;
    timings.vad_ms = vad_started.elapsed().as_millis();
    Ok(PreparedSpeech {
        started,
        prepared_audio,
        normalized_samples,
        chunks: vad_analysis.chunks,
        total_chunk_audio_ms: vad_analysis.chunk_audio_ms.max(1),
        skipped_silence_ms: vad_analysis.skipped_silence_ms,
        timings,
    })
}

#[allow(clippy::too_many_arguments)]
fn transcribe_speech(
    app: &dyn ProgressEmitter,
    progress_started: Instant,
    engine: &AsrInference,
    model_path: &Path,
    audio_path: &str,
    options: &TranscribeOptions,
    file_index: usize,
    total_files: usize,
    range_start: f64,
    range_end: f64,
    speech: PreparedSpeech,
    cancel: &CancellationToken,
) -> AppResult<PendingTranscription> {
    let PreparedSpeech {
        started,
        prepared_audio,
        normalized_samples,
        chunks,
        total_chunk_audio_ms,
        skipped_silence_ms,
        timings,
    } = speech;
    check_cancelled(cancel)?;
    let total_chunks = chunks.len();
    let total_asr_work_ms = total_chunk_work_ms(&chunks);
    let vad_message = if !options.auto_skip_non_speech {
        format!("停用自動跳過非說話片段，將處理完整音訊（共 {total_chunks} 個片段）")
    } else if skipped_silence_ms > 0 {
        format!(
            "找到 {total_chunks} 個有聲片段，將跳過 {} 靜音",
            format_duration_short(skipped_silence_ms)
        )
    } else {
        format!("找到 {total_chunks} 個有聲片段，沒有可跳過的長靜音")
    };
    emit_progress_with_metrics(
        app,
        progress_started,
        "running",
        "analyzingAudio",
        &vad_message,
        Some(audio_path),
        Some(audio_path),
        file_index,
        total_files,
        progress_between(range_start, range_end, VAD_PHASE_END),
        None,
        Some(ProgressMetrics {
            chunk_index: None,
            total_chunks: Some(total_chunks),
            chunk_start_ms: None,
            chunk_end_ms: None,
            processed_audio_ms: Some(0),
            total_speech_ms: Some(total_chunk_audio_ms),
            skipped_silence_ms: Some(skipped_silence_ms),
            partial_segments_start: None,
            partial_segments: None,
            timings: Some(timings.clone()),
        }),
    );

    let output_language = normalize_output_language(options.language.as_deref());
    let asr_language = normalize_asr_language(output_language.as_deref());
    let context = context_for_model(&options.context, asr_language.as_deref())?;
    let mut stage = AsrStage {
        app,
        progress_started,
        audio_path,
        file_index,
        total_files,
        total_chunks,
        total_chunk_audio_ms,
        skipped_silence_ms,
        percent_start: progress_between(range_start, range_end, TRANSCRIBE_PHASE_START),
        percent_end: range_end,
        total_asr_work_ms,
        asr_started: Instant::now(),
        segment_by_punctuation: options.segment_by_punctuation,
        language_forced: asr_language.is_some(),
        output_converter: OutputConverter::new(output_language.as_deref(), &options.context)?,
        output_language,
        asr_language,
        timings,
        processed_audio_ms: 0,
        processed_asr_work_ms: 0,
        unflushed_asr_work_ms: 0,
        transcript_parts: Vec::with_capacity(total_chunks),
        detected_languages: Vec::new(),
        pending_chunks: Vec::with_capacity(total_chunks),
        vad_estimated_segments: Vec::new(),
    };

    let diarization_dir = options
        .diarize_speakers
        .then(|| ensure_model(SPEAKER_DIARIZATION_MODEL_ID))
        .transpose()?;
    // Diarization runs on the CPU while ASR runs on the GPU.
    let (asr_result, diarization) = thread::scope(|scope| {
        let diarization = diarization_dir.as_deref().map(|dir| {
            let samples = normalized_samples.as_slice();
            scope.spawn(move || diarization::diarize_i16(dir, samples, &|| check_cancelled(cancel)))
        });
        let asr_result = (|| -> AppResult<()> {
            let batch_size = options.asr_batch_size_override.unwrap_or_else(|| {
                asr_batch_size_for_model(model_path, options.asr_precision, total_chunks)
            });
            stage.timings.asr_batch_size = batch_size;
            if batch_size <= 1 {
                for (index, chunk) in chunks.iter().enumerate() {
                    transcribe_chunk(
                        &mut stage,
                        engine,
                        &normalized_samples,
                        &context,
                        index + 1,
                        *chunk,
                        cancel,
                    )?;
                }
            } else {
                transcribe_chunks_continuous(
                    &mut stage,
                    engine,
                    &normalized_samples,
                    &context,
                    &chunks,
                    batch_size,
                    cancel,
                )?;
            }
            Ok(())
        })();
        let wait_started = Instant::now();
        let diarization = diarization.map(|handle| {
            handle.join().unwrap_or_else(|_| {
                Err(AppError::Transcription(
                    "Speaker diarization crashed.".into(),
                ))
            })
        });
        stage.timings.diarization_wait_ms = wait_started.elapsed().as_millis();
        (asr_result, diarization)
    });
    asr_result?;
    let (speaker_turns, diarization_ms) = diarization.transpose()?.unwrap_or_default();
    stage.timings.diarization_ms = diarization_ms;

    let AsrStage {
        output_language: specified_language,
        mut timings,
        transcript_parts,
        detected_languages,
        pending_chunks,
        vad_estimated_segments,
        ..
    } = stage;
    let duration_ms = started.elapsed().as_millis();
    timings.total_ms = duration_ms;

    let (detected_language, language_source) = if let Some(language) = specified_language {
        (Some(language), "specified".to_string())
    } else if let Some(language) = most_common_language(&detected_languages) {
        (Some(language), "detected".to_string())
    } else {
        (None, "unknown".to_string())
    };

    Ok(PendingTranscription {
        prepared_audio,
        audio_path: audio_path.to_string(),
        options: options.clone(),
        file_index,
        total_files,
        range_start: range_end,
        range_end,
        total_chunks,
        total_speech_ms: total_chunk_audio_ms,
        skipped_silence_ms,
        transcript_parts,
        detected_language,
        language_source,
        vad_estimated_segments,
        chunks: pending_chunks,
        speaker_turns,
        duration_ms,
        timings,
    })
}

/// ASR-stage state for one file: fixed progress context plus everything the
/// stage accumulates as chunks finish in order.
struct AsrStage<'a> {
    app: &'a dyn ProgressEmitter,
    progress_started: Instant,
    audio_path: &'a str,
    file_index: usize,
    total_files: usize,
    total_chunks: usize,
    total_chunk_audio_ms: u64,
    skipped_silence_ms: u64,
    percent_start: f64,
    percent_end: f64,
    total_asr_work_ms: u64,
    asr_started: Instant,
    segment_by_punctuation: bool,
    language_forced: bool,
    output_language: Option<String>,
    output_converter: OutputConverter,
    asr_language: Option<String>,
    timings: TranscriptionTimings,
    processed_audio_ms: u64,
    processed_asr_work_ms: u64,
    /// Work done on chunks that have not joined the transcript yet, which
    /// continuous batching finishes out of order.
    unflushed_asr_work_ms: u64,
    transcript_parts: Vec<String>,
    detected_languages: Vec<String>,
    pending_chunks: Vec<PendingChunk>,
    vad_estimated_segments: Vec<TranscriptSegment>,
}

impl AsrStage<'_> {
    fn percent_at(&self, asr_work_ms: u64) -> f64 {
        progress_between(
            self.percent_start,
            self.percent_end,
            asr_work_ms as f64 / self.total_asr_work_ms as f64,
        )
    }

    fn done_asr_work_ms(&self) -> u64 {
        self.processed_asr_work_ms
            .saturating_add(self.unflushed_asr_work_ms)
    }

    fn remaining_ms(&self) -> Option<u128> {
        self.remaining_ms_within(0, 0.0)
    }

    /// Remaining time while `in_flight_work_ms` of work is `ratio` done, so a
    /// long chunk or batch yields an estimate before it finishes.
    fn remaining_ms_within(&self, in_flight_work_ms: u64, ratio: f64) -> Option<u128> {
        let in_flight_done_ms = (in_flight_work_ms as f64 * ratio.clamp(0.0, 1.0)) as u64;
        estimate_remaining_ms(
            self.asr_started,
            self.done_asr_work_ms().saturating_add(in_flight_done_ms),
            self.total_asr_work_ms,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(
        &self,
        chunk_index: usize,
        chunk: AudioRange,
        percent: f64,
        eta_ms: Option<u128>,
        message: &str,
        partial_segments_start: Option<usize>,
        partial_segments: Option<Vec<TranscriptSegment>>,
    ) {
        emit_chunk_progress(
            self.app,
            self.progress_started,
            self.audio_path,
            self.file_index,
            self.total_files,
            chunk_index,
            self.total_chunks,
            chunk,
            self.processed_audio_ms.min(self.total_chunk_audio_ms),
            self.total_chunk_audio_ms,
            self.skipped_silence_ms,
            percent,
            eta_ms,
            "transcribingSegments",
            message,
            partial_segments_start,
            partial_segments,
            Some(self.timings.clone()),
        );
    }

    /// Folds one finished chunk into the transcript and reports it. Chunks
    /// must arrive in order.
    fn finish_chunk(
        &mut self,
        chunk_index: usize,
        chunk: AudioRange,
        raw_result: &QwenTranscribeResult,
    ) -> AppResult<()> {
        let confirmed_segment_count = self.vad_estimated_segments.len();
        let raw_chunk_text = normalize_asr_text(raw_result, self.language_forced);
        let chunk_text = self.output_converter.convert(&raw_chunk_text)?;
        if !raw_chunk_text.trim().is_empty() {
            let chunk_detected_language = parse_auto_asr_language(&raw_result.raw_output)
                .map(str::to_string)
                .or_else(|| {
                    (!raw_result.language.eq_ignore_ascii_case("unknown"))
                        .then(|| raw_result.language.clone())
                });
            if self.output_language.is_none() {
                if let Some(language) = chunk_detected_language.as_deref() {
                    self.detected_languages.push(language.to_string());
                }
            }
            let alignment_language = alignment_language(
                self.asr_language.as_deref(),
                chunk_detected_language.as_deref().unwrap_or(""),
            );
            let chunk_punctuation_profile = punctuation_profile_for_chunk(
                self.asr_language.as_deref(),
                chunk_detected_language.as_deref(),
            );
            self.transcript_parts.push(chunk_text.clone());
            self.vad_estimated_segments
                .extend(build_approximate_segments_with_offset(
                    &chunk_text,
                    chunk.duration_ms(),
                    chunk.start_ms(),
                    self.segment_by_punctuation,
                    chunk_punctuation_profile,
                ));
            self.pending_chunks.push(PendingChunk {
                chunk_index,
                range: chunk,
                raw_text: raw_chunk_text,
                output_text: chunk_text,
                alignment_language,
                punctuation_profile: chunk_punctuation_profile,
            });
        }

        self.processed_audio_ms = self.processed_audio_ms.saturating_add(chunk.duration_ms());
        self.processed_asr_work_ms = self
            .processed_asr_work_ms
            .saturating_add(chunk_work_ms(chunk));
        self.emit(
            chunk_index,
            chunk,
            self.percent_at(self.done_asr_work_ms()),
            self.remaining_ms(),
            &format!("完成第 {chunk_index} / {} 個有聲片段", self.total_chunks),
            Some(confirmed_segment_count),
            Some(self.vad_estimated_segments[confirmed_segment_count..].to_vec()),
        );
        Ok(())
    }
}

fn token_limit_error(chunk_index: usize, total_chunks: usize) -> AppError {
    AppError::Transcription(format!(
        "Qwen3-ASR reached its token limit on chunk {chunk_index}/{total_chunks}; the chunk may be truncated."
    ))
}

/// A verbatim context run this long in a chunk's output is suspicious; shorter
/// matches are ordinary terms the context is there to help with.
const MIN_CONTEXT_ECHO_CHARS: usize = 32;

/// How many characters of `text` belong to verbatim runs of `context` at
/// least `MIN_CONTEXT_ECHO_CHARS` long. The model may recite in the other
/// Chinese script, so both sides are compared in Simplified.
fn echoed_context_chars(text: &str, context: &str) -> AppResult<usize> {
    if context.trim().is_empty() {
        return Ok(0);
    }
    let context = to_simplified_chinese(context)?;
    let chars = to_simplified_chinese(text)?.chars().collect::<Vec<_>>();
    let mut echoed = 0;
    let mut counted_to = 0;
    for (start, window) in chars.windows(MIN_CONTEXT_ECHO_CHARS).enumerate() {
        if context.contains(&window.iter().collect::<String>()) {
            let end = start + MIN_CONTEXT_ECHO_CHARS;
            echoed += end - counted_to.max(start);
            counted_to = end;
        }
    }
    Ok(echoed)
}

/// Settles a chunk's decode, replacing it with `decode_without_context` when
/// the model recited the context instead of transcribing. With a forced
/// language it does this over noise or silence, because it cannot answer
/// "no speech". A long context then runs into the token limit; a shorter one
/// ends normally and would land in the transcript.
fn settled_chunk_result_with_context(
    result: StreamingTranscribeResult,
    context: &str,
    decode_without_context: impl FnOnce() -> AppResult<StreamingTranscribeResult>,
    cancel: &CancellationToken,
    chunk_index: usize,
    total_chunks: usize,
) -> AppResult<QwenTranscribeResult> {
    let raw_output = &result.transcription.raw_output;
    let echoed = echoed_context_chars(raw_output, context)?;
    let truncated = result.status == StreamingStatus::ReachedTokenLimit
        && strip_repetition_loop(raw_output).is_none();
    let suspect = truncated || (result.status == StreamingStatus::Completed && echoed > 0);
    if context.trim().is_empty() || !suspect {
        return settled_chunk_result(result, cancel, chunk_index, total_chunks);
    }

    let retried = decode_without_context()?;
    // Someone may really be reading the context aloud. The retry then comes
    // out about as long, and the first decode has the better spelling.
    let was_spoken = !truncated
        && retried.status != StreamingStatus::StoppedByCallback
        && retried.transcription.raw_output.chars().count() + echoed / 2
            >= raw_output.chars().count();
    if was_spoken {
        return settled_chunk_result(result, cancel, chunk_index, total_chunks);
    }
    eprintln!("Qwen3-ASR retried chunk {chunk_index}/{total_chunks} without context");
    settled_chunk_result(retried, cancel, chunk_index, total_chunks)
}

fn decode_chunk_without_context(
    engine: &AsrInference,
    samples: &[f32],
    language: Option<&str>,
    cancel: &CancellationToken,
    chunk_index: usize,
    total_chunks: usize,
) -> AppResult<StreamingTranscribeResult> {
    engine
        .transcribe_samples_with_context_streaming(samples, "", language, |_| {
            if cancel.load(Ordering::Acquire) {
                StreamingControl::Stop
            } else {
                StreamingControl::Continue
            }
        })
        .map_err(|error| {
            AppError::Transcription(format!(
                "Qwen3-ASR failed to transcribe chunk {chunk_index}/{total_chunks}: {error}"
            ))
        })
}

/// Resolves how a chunk's decode ended. A decode that used up its tokens
/// because the model looped on one phrase (common over music or silence)
/// keeps the text before the loop; any other cutoff is real truncation.
fn settled_chunk_result(
    result: StreamingTranscribeResult,
    cancel: &CancellationToken,
    chunk_index: usize,
    total_chunks: usize,
) -> AppResult<QwenTranscribeResult> {
    match result.status {
        StreamingStatus::Completed => Ok(result.transcription),
        StreamingStatus::StoppedByCallback => {
            check_cancelled(cancel)?;
            Err(unexpected_stop_error(chunk_index, total_chunks))
        }
        StreamingStatus::ReachedTokenLimit => {
            let mut transcription = result.transcription;
            // `text` can be empty when the loop runs straight after the
            // language tag, so only `raw_output` decides whether it looped.
            let Some(raw_output) = strip_repetition_loop(&transcription.raw_output) else {
                return Err(token_limit_error(chunk_index, total_chunks));
            };
            eprintln!(
                "Qwen3-ASR looped on chunk {chunk_index}/{total_chunks}; dropped the repeated tail"
            );
            if let Some(text) = strip_repetition_loop(&transcription.text) {
                transcription.text = text;
            }
            transcription.raw_output = raw_output;
            Ok(transcription)
        }
    }
}

const MIN_LOOP_REPEATS: usize = 4;
const MAX_LOOP_UNIT_CHARS: usize = 64;

/// Cuts a tail that repeats one unit at least `MIN_LOOP_REPEATS` times down to
/// a single copy, or drops it when the unit holds no letters (`…。…。`).
/// Returns `None` when the text does not end in such a loop.
fn strip_repetition_loop(text: &str) -> Option<String> {
    let chars = text
        .trim_end()
        .trim_end_matches(char::REPLACEMENT_CHARACTER)
        .chars()
        .collect::<Vec<_>>();
    let (start, unit_len) = (1..=MAX_LOOP_UNIT_CHARS.min(chars.len() / MIN_LOOP_REPEATS))
        .map(|unit_len| (periodic_tail_start(&chars, unit_len), unit_len))
        .filter(|&(start, unit_len)| chars.len() - start >= unit_len * MIN_LOOP_REPEATS)
        .min_by_key(|&(start, _)| start)?;
    let unit = &chars[start..start + unit_len];
    let keep = if unit.iter().any(|c| c.is_alphanumeric()) {
        start + unit_len
    } else {
        start
    };
    Some(
        chars[..keep]
            .iter()
            .collect::<String>()
            .trim_end()
            .to_string(),
    )
}

/// Where the tail of `chars` starts repeating with period `unit_len`.
fn periodic_tail_start(chars: &[char], unit_len: usize) -> usize {
    let mut start = chars.len() - unit_len;
    while start > 0 && chars[start - 1] == chars[start - 1 + unit_len] {
        start -= 1;
    }
    start
}

fn unexpected_stop_error(chunk_index: usize, total_chunks: usize) -> AppError {
    AppError::Transcription(format!(
        "Qwen3-ASR streaming stopped unexpectedly on chunk {chunk_index}/{total_chunks}."
    ))
}

/// Transcribes one chunk, streaming partial text when the emitter wants it.
fn transcribe_chunk(
    stage: &mut AsrStage,
    engine: &AsrInference,
    normalized_samples: &[i16],
    context: &str,
    chunk_index: usize,
    chunk: AudioRange,
    cancel: &CancellationToken,
) -> AppResult<()> {
    check_cancelled(cancel)?;
    let total_chunks = stage.total_chunks;
    let confirmed_segment_count = stage.vad_estimated_segments.len();
    let before_percent = stage.percent_at(stage.processed_asr_work_ms);
    let before_eta_ms = stage.remaining_ms();
    let after_percent = stage.percent_at(
        stage
            .processed_asr_work_ms
            .saturating_add(chunk_work_ms(chunk)),
    );
    let message = format!("轉錄第 {chunk_index} / {total_chunks} 個有聲片段");
    stage.emit(
        chunk_index,
        chunk,
        before_percent,
        before_eta_ms,
        &message,
        Some(confirmed_segment_count),
        Some(Vec::new()),
    );

    let asr_chunk_started = Instant::now();
    let chunk_samples = normalized_samples[chunk.start_sample..chunk.end_sample].to_vec();
    let chunk_samples_f32 = normalized_i16_to_f32(&chunk_samples);
    let asr_language = stage.asr_language.as_deref();
    let raw_result = if stage.app.streams_partial_transcript() {
        let stage = &*stage;
        let mut last_streamed_source_text = String::new();
        let mut last_stream_emit = None::<Instant>;
        let mut stream_error = None;
        let streaming_result = engine
            .transcribe_samples_with_context_streaming(
                &chunk_samples_f32,
                context,
                asr_language,
                |partial| {
                    if cancel.load(Ordering::Acquire) {
                        return StreamingControl::Stop;
                    }

                    let partial_text = if stage.language_forced {
                        truncate_repeated_language_turn(partial.text.trim())
                    } else if let Some(text) = parse_auto_asr_text(&partial.raw_output) {
                        text
                    } else {
                        return StreamingControl::Continue;
                    };
                    let partial_text = collapse_spaced_acronyms(partial_text);
                    if partial_text.trim().is_empty() || partial_text == last_streamed_source_text {
                        return StreamingControl::Continue;
                    }
                    if last_stream_emit
                        .is_some_and(|last| last.elapsed().as_millis() < STREAM_UPDATE_INTERVAL_MS)
                    {
                        return StreamingControl::Continue;
                    }

                    let source_text = partial_text.clone();
                    let partial_text = match stage.output_converter.convert(&partial_text) {
                        Ok(text) => text,
                        Err(error) => {
                            stream_error = Some(error);
                            return StreamingControl::Stop;
                        }
                    };
                    let partial_segments = build_approximate_segments_with_offset(
                        &partial_text,
                        chunk.duration_ms(),
                        chunk.start_ms(),
                        stage.segment_by_punctuation,
                        punctuation_profile_for_chunk(
                            asr_language,
                            Some(partial.language.as_str()),
                        ),
                    );
                    let stream_percent = progress_between(
                        before_percent,
                        after_percent,
                        estimated_stream_progress_ratio(partial.generated_tokens),
                    );
                    stage.emit(
                        chunk_index,
                        chunk,
                        stream_percent,
                        stage.remaining_ms_within(
                            chunk_work_ms(chunk),
                            estimated_stream_progress_ratio(partial.generated_tokens),
                        ),
                        &message,
                        Some(confirmed_segment_count),
                        Some(partial_segments),
                    );
                    last_streamed_source_text = source_text;
                    last_stream_emit = Some(Instant::now());
                    StreamingControl::Continue
                },
            )
            .map_err(|error| {
                AppError::Transcription(format!(
                    "Qwen3-ASR failed to transcribe chunk {chunk_index}/{total_chunks}: {error}"
                ))
            })?;
        if let Some(error) = stream_error {
            return Err(error);
        }
        streaming_result
    } else {
        engine
            .transcribe_samples_with_context_streaming(
                &chunk_samples_f32,
                context,
                asr_language,
                |_| StreamingControl::Continue,
            )
            .map_err(|error| {
                AppError::Transcription(format!(
                    "Qwen3-ASR failed to transcribe chunk {chunk_index}/{total_chunks}: {error}"
                ))
            })?
    };
    let raw_result = settled_chunk_result_with_context(
        raw_result,
        context,
        || {
            decode_chunk_without_context(
                engine,
                &chunk_samples_f32,
                asr_language,
                cancel,
                chunk_index,
                total_chunks,
            )
        },
        cancel,
        chunk_index,
        total_chunks,
    )?;
    check_cancelled(cancel)?;
    let asr_chunk_elapsed_ms = asr_chunk_started.elapsed().as_millis();
    stage.timings.asr_ms = stage.timings.asr_ms.saturating_add(asr_chunk_elapsed_ms);
    add_inference_timings(&mut stage.timings, &raw_result.timings);
    stage.timings.asr_chunk_count = stage.timings.asr_chunk_count.saturating_add(1);

    stage.finish_chunk(chunk_index, chunk, &raw_result)
}

/// Transcribes every chunk with continuous batching over `slots` rows.
/// Chunks finish out of order, so finished results wait until every earlier
/// chunk is in and then join the transcript in order.
fn transcribe_chunks_continuous(
    stage: &mut AsrStage,
    engine: &AsrInference,
    normalized_samples: &[i16],
    context: &str,
    chunks: &[AudioRange],
    slots: usize,
    cancel: &CancellationToken,
) -> AppResult<()> {
    check_cancelled(cancel)?;
    let total_chunks = stage.total_chunks;
    let asr_started = Instant::now();
    let mut finished: BTreeMap<usize, QwenTranscribeResult> = BTreeMap::new();
    let mut next_in_order = 0usize;
    let mut failure = None::<AppError>;
    let mut last_emit = None::<Instant>;
    let mut in_flight_rows: Vec<RowProgress> = Vec::new();
    let asr_language = stage.asr_language.clone();
    let chunk_samples = |index: usize| {
        let chunk = chunks[index];
        normalized_i16_to_f32(&normalized_samples[chunk.start_sample..chunk.end_sample])
    };

    let timings = engine
        .transcribe_samples_continuous(
            chunks.len(),
            slots,
            chunk_samples,
            context,
            asr_language.as_deref(),
            |event| {
                if cancel.load(Ordering::Acquire) {
                    return StreamingControl::Stop;
                }
                match event {
                    ContinuousEvent::Finished { index, result } => {
                        in_flight_rows.retain(|row| row.index != index);
                        let settled = settled_chunk_result_with_context(
                            result,
                            context,
                            || {
                                decode_chunk_without_context(
                                    engine,
                                    &chunk_samples(index),
                                    asr_language.as_deref(),
                                    cancel,
                                    index + 1,
                                    total_chunks,
                                )
                            },
                            cancel,
                            index + 1,
                            total_chunks,
                        )
                        .and_then(|transcription| {
                            finished.insert(index, transcription);
                            while let Some(transcription) = finished.remove(&next_in_order) {
                                stage.unflushed_asr_work_ms =
                                    unflushed_work_ms(chunks, &finished, &in_flight_rows);
                                stage.finish_chunk(
                                    next_in_order + 1,
                                    chunks[next_in_order],
                                    &transcription,
                                )?;
                                next_in_order += 1;
                            }
                            stage.unflushed_asr_work_ms =
                                unflushed_work_ms(chunks, &finished, &in_flight_rows);
                            Ok(())
                        });
                        if let Err(error) = settled {
                            failure = Some(error);
                            return StreamingControl::Stop;
                        }
                    }
                    ContinuousEvent::Progress { in_flight } => {
                        in_flight_rows = in_flight.to_vec();
                        stage.unflushed_asr_work_ms =
                            unflushed_work_ms(chunks, &finished, &in_flight_rows);
                        if last_emit.is_some_and(|last| {
                            last.elapsed().as_millis() < STREAM_UPDATE_INTERVAL_MS
                        }) {
                            return StreamingControl::Continue;
                        }
                        let Some(&chunk) = chunks.get(next_in_order) else {
                            return StreamingControl::Continue;
                        };
                        stage.emit(
                            next_in_order + 1,
                            chunk,
                            stage.percent_at(stage.done_asr_work_ms()),
                            stage.remaining_ms(),
                            &format!("轉錄第 {} / {total_chunks} 個有聲片段", next_in_order + 1),
                            None,
                            None,
                        );
                        last_emit = Some(Instant::now());
                    }
                }
                StreamingControl::Continue
            },
        )
        .map_err(|error| {
            AppError::Transcription(format!("Qwen3-ASR failed to transcribe: {error}"))
        })?;
    if let Some(error) = failure {
        return Err(error);
    }
    check_cancelled(cancel)?;
    if next_in_order != chunks.len() {
        return Err(unexpected_stop_error(next_in_order + 1, total_chunks));
    }
    stage.timings.asr_ms = stage
        .timings
        .asr_ms
        .saturating_add(asr_started.elapsed().as_millis());
    add_inference_timings(&mut stage.timings, &timings);
    stage.timings.asr_chunk_count = stage.timings.asr_chunk_count.saturating_add(chunks.len());
    Ok(())
}

/// Work done on chunks not yet in the transcript: finished ones waiting for
/// an earlier chunk, plus the estimated share of each chunk still decoding.
fn unflushed_work_ms(
    chunks: &[AudioRange],
    finished: &BTreeMap<usize, QwenTranscribeResult>,
    in_flight: &[RowProgress],
) -> u64 {
    let waiting: u64 = finished
        .keys()
        .map(|&index| chunk_work_ms(chunks[index]))
        .sum();
    let decoding: f64 = in_flight
        .iter()
        .map(|row| {
            chunk_work_ms(chunks[row.index]) as f64
                * estimated_stream_progress_ratio(row.generated_tokens)
        })
        .sum();
    waiting.saturating_add(decoding as u64)
}

/// Word timings per chunk, or `None` for a chunk whose language the aligner
/// does not cover or whose prompt exceeds its context.
fn align_chunks(
    app: &dyn ProgressEmitter,
    progress_started: Instant,
    aligner: &ForcedAlignerInference,
    pending: &PendingTranscription,
    cancel: &CancellationToken,
) -> AppResult<Vec<Option<Vec<AlignedUnit>>>> {
    let started = Instant::now();
    let alignable: Vec<(usize, &PendingChunk, &'static str)> = pending
        .chunks
        .iter()
        .enumerate()
        .filter_map(|(index, chunk)| Some((index, chunk, chunk.alignment_language?)))
        .collect();
    let total_ms = alignable
        .iter()
        .map(|(_, chunk, _)| chunk.range.duration_ms())
        .sum::<u64>()
        .max(1);
    let mut processed_ms = 0u64;
    let mut alignments: Vec<Option<Vec<AlignedUnit>>> =
        pending.chunks.iter().map(|_| None).collect();

    // The ASR batch size already reflects this machine's memory.
    let batch_size = pending.timings.asr_batch_size.clamp(1, ALIGNMENT_BATCH);
    for batch in alignable.chunks(batch_size) {
        check_cancelled(cancel)?;
        let (_, last, _) = batch[batch.len() - 1];
        emit_chunk_progress(
            app,
            progress_started,
            &pending.audio_path,
            pending.file_index,
            pending.total_files,
            last.chunk_index,
            pending.total_chunks,
            last.range,
            processed_ms,
            pending.total_speech_ms,
            pending.skipped_silence_ms,
            progress_between(
                pending.range_start,
                pending.range_end,
                processed_ms as f64 / total_ms as f64,
            ),
            estimate_remaining_ms(started, processed_ms, total_ms),
            "aligningTimestamps",
            &format!(
                "對齊第 {} / {} 個片段的時間戳",
                last.chunk_index, pending.total_chunks
            ),
            None,
            None,
            Some(pending.timings.clone()),
        );
        let samples = batch
            .iter()
            .map(|(_, chunk, _)| {
                audio::read_normalized_i16_range(
                    pending.prepared_audio.inference_path(),
                    chunk.range.start_sample..chunk.range.end_sample,
                )
                .map(|samples| normalized_i16_to_f32(&samples))
            })
            .collect::<AppResult<Vec<_>>>()?;
        let inputs: Vec<AlignmentInput> = batch
            .iter()
            .zip(&samples)
            .map(|((_, chunk, language), samples)| AlignmentInput {
                samples,
                text: &chunk.raw_text,
                language,
            })
            .collect();
        for ((index, chunk, _), result) in batch.iter().zip(aligner.align_batch(&inputs)?) {
            alignments[*index] =
                forced_alignment_or_fallback(result, chunk.chunk_index, pending.total_chunks)?;
            processed_ms = processed_ms.saturating_add(chunk.range.duration_ms());
        }
    }
    release_mlx_cache("ForcedAligner chunks completed");
    Ok(alignments)
}

fn finalize_transcription_with_context(
    app: &dyn ProgressEmitter,
    progress_started: Instant,
    aligner: Option<&ForcedAlignerInference>,
    mut pending: PendingTranscription,
    cancel: &CancellationToken,
) -> AppResult<TranscriptionResult> {
    check_cancelled(cancel)?;
    let alignment_started = Instant::now();
    let vad_estimated_segments = pending.vad_estimated_segments.clone();
    let output_converter = OutputConverter::new(
        normalize_output_language(pending.options.language.as_deref()).as_deref(),
        &pending.options.context,
    )?;
    let total_alignment_audio_ms = pending
        .chunks
        .iter()
        .map(|chunk| chunk.range.duration_ms())
        .sum::<u64>();
    let mut segments = Vec::new();
    let mut words = Vec::new();
    let mut aligned_audio_ms = 0u64;
    let mut alignments = match aligner {
        Some(aligner) => align_chunks(app, progress_started, aligner, &pending, cancel)?,
        None => pending.chunks.iter().map(|_| None).collect(),
    }
    .into_iter();

    for chunk in pending.chunks {
        let aligned_units = alignments.next().expect("one alignment per chunk");
        let aligned_segments = if let (Some(aligned_units), Some(language)) =
            (aligned_units, chunk.alignment_language)
        {
            let aligned_segments = build_aligned_segments_with_offset(
                &chunk.raw_text,
                &aligned_units,
                language,
                &output_converter,
                chunk.range.start_ms(),
                chunk.range.duration_ms(),
                pending.options.segment_by_punctuation,
            )?;
            if pending.options.write_json && aligned_segments.is_some() {
                words.extend(aligned_words_with_offset(
                    &aligned_units,
                    &output_converter,
                    chunk.range.start_ms(),
                    chunk.range.duration_ms(),
                )?);
            }
            aligned_segments
        } else {
            None
        };

        if aligned_segments.is_some() {
            aligned_audio_ms = aligned_audio_ms.saturating_add(chunk.range.duration_ms());
        }

        segments.extend(aligned_segments.unwrap_or_else(|| {
            build_approximate_segments_with_offset(
                &chunk.output_text,
                chunk.range.duration_ms(),
                chunk.range.start_ms(),
                pending.options.segment_by_punctuation,
                chunk.punctuation_profile,
            )
        }));
    }

    pending.timings.alignment_ms = alignment_started.elapsed().as_millis();
    if pending.options.diarize_speakers {
        diarization::assign_speakers(&mut segments, &pending.speaker_turns);
    }
    let alignment_coverage = if total_alignment_audio_ms == 0 {
        0.0
    } else {
        (aligned_audio_ms as f64 / total_alignment_audio_ms as f64).clamp(0.0, 1.0)
    };
    let alignment_status = if aligner.is_none() || aligned_audio_ms == 0 {
        "approximate"
    } else if aligned_audio_ms >= total_alignment_audio_ms {
        "forced"
    } else {
        "partial"
    }
    .to_string();

    emit_progress_with_metrics(
        app,
        progress_started,
        "running",
        if pending.options.write_srt {
            "writingSrt"
        } else if pending.options.write_json {
            "writingJson"
        } else {
            "finalizing"
        },
        if pending.options.write_srt {
            "寫入 SRT 字幕"
        } else if pending.options.write_json {
            "寫入 JSON 逐字時間戳"
        } else {
            "整理轉錄結果"
        },
        Some(&pending.audio_path),
        Some(&pending.audio_path),
        pending.file_index,
        pending.total_files,
        pending.range_end,
        Some(0),
        Some(ProgressMetrics {
            chunk_index: Some(pending.total_chunks),
            total_chunks: Some(pending.total_chunks),
            chunk_start_ms: None,
            chunk_end_ms: None,
            processed_audio_ms: Some(pending.total_speech_ms),
            total_speech_ms: Some(pending.total_speech_ms),
            skipped_silence_ms: Some(pending.skipped_silence_ms),
            partial_segments_start: Some(0),
            partial_segments: Some(vad_estimated_segments),
            timings: Some(pending.timings.clone()),
        }),
    );

    let finalize_started = Instant::now();
    let text = pending.transcript_parts.join("\n");
    // Speaker-labeled paragraphs for the TXT file and the app; JSON keeps
    // the plain text with a speaker on each segment.
    let display_text = if pending.options.diarize_speakers {
        diarization::labeled_transcript(&segments, &pending.options.speaker_label)
    } else {
        text.clone()
    };
    check_cancelled(cancel)?;
    let audio_path = pending.audio_path.clone();
    let output_stem =
        if pending.options.write_txt || pending.options.write_srt || pending.options.write_json {
            Some(resolve_output_stem(&audio_path, &pending.options)?)
        } else {
            None
        };
    let txt_path = if pending.options.write_txt {
        Some(write_txt(
            &audio_path,
            &pending.options,
            output_stem.as_deref().expect("output stem is required"),
            &display_text,
        )?)
    } else {
        None
    };
    let srt_path = if pending.options.write_srt {
        Some(write_srt(
            &audio_path,
            &pending.options,
            output_stem.as_deref().expect("output stem is required"),
            &segments,
        )?)
    } else {
        None
    };
    pending.timings.finalize_ms = finalize_started.elapsed().as_millis();
    pending.timings.total_ms = pending
        .duration_ms
        .saturating_add(pending.timings.alignment_ms)
        .saturating_add(pending.timings.finalize_ms);

    let json_path = if pending.options.write_json {
        Some(write_json(
            &audio_path,
            &pending.options,
            output_stem.as_deref().expect("output stem is required"),
            pending.detected_language.as_deref(),
            &pending.language_source,
            &alignment_status,
            alignment_coverage,
            &text,
            &segments,
            &words,
            pending.timings.total_ms,
            &pending.timings,
        )?)
    } else {
        None
    };

    if json_path.is_some() {
        pending.timings.finalize_ms = finalize_started.elapsed().as_millis();
        pending.timings.total_ms = pending
            .duration_ms
            .saturating_add(pending.timings.alignment_ms)
            .saturating_add(pending.timings.finalize_ms);
        rewrite_json_payload(
            Path::new(json_path.as_deref().expect("JSON path is required")),
            &audio_path,
            pending.detected_language.as_deref(),
            &pending.language_source,
            &alignment_status,
            alignment_coverage,
            &text,
            &segments,
            &words,
            pending.timings.total_ms,
            &pending.timings,
        )?;
    }

    Ok(TranscriptionResult {
        audio_path,
        detected_language: pending.detected_language,
        language_source: pending.language_source,
        text: display_text,
        segments,
        words,
        alignment_status,
        alignment_coverage,
        txt_path,
        srt_path,
        json_path,
        duration_ms: pending.timings.total_ms,
        timings: pending.timings,
    })
}

fn total_chunk_work_ms(chunks: &[AudioRange]) -> u64 {
    chunks
        .iter()
        .map(|chunk| chunk_work_ms(*chunk))
        .sum::<u64>()
        .max(1)
}

fn chunk_work_ms(chunk: AudioRange) -> u64 {
    chunk.duration_ms().saturating_add(ASR_CHUNK_OVERHEAD_MS)
}

fn add_inference_timings(target: &mut TranscriptionTimings, source: &InferenceTimings) {
    target.asr_mel_ms = target.asr_mel_ms.saturating_add(source.mel_ms);
    target.asr_encoder_ms = target
        .asr_encoder_ms
        .saturating_add(source.audio_encoder_ms);
    target.asr_prompt_ms = target.asr_prompt_ms.saturating_add(source.prompt_ms);
    target.asr_prefill_ms = target.asr_prefill_ms.saturating_add(source.prefill_ms);
    target.asr_decode_ms = target.asr_decode_ms.saturating_add(source.decode_ms);
    target.asr_postprocess_ms = target
        .asr_postprocess_ms
        .saturating_add(source.postprocess_ms);
    target.asr_generated_tokens = target
        .asr_generated_tokens
        .saturating_add(source.generated_tokens);
}

fn forced_alignment_or_fallback(
    result: AppResult<Vec<AlignedUnit>>,
    chunk_index: usize,
    total_chunks: usize,
) -> AppResult<Option<Vec<AlignedUnit>>> {
    match result {
        Ok(units) => Ok(Some(units)),
        Err(AppError::ForcedAlignmentTooLong { .. }) => Ok(None),
        Err(error) => Err(AppError::Transcription(format!(
            "Qwen3 ForcedAligner failed on chunk {chunk_index}/{total_chunks}: {error}"
        ))),
    }
}

fn normalized_i16_to_f32(samples: &[i16]) -> Vec<f32> {
    const I16_SCALE: f32 = 32_768.0;
    samples
        .iter()
        .map(|&sample| sample as f32 / I16_SCALE)
        .collect()
}

fn normalize_output_language(language: Option<&str>) -> Option<String> {
    language
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("auto"))
        .map(str::to_string)
}

fn normalize_asr_language(output_language: Option<&str>) -> Option<String> {
    output_language
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("auto"))
        .map(|value| {
            if is_simplified_chinese_output_language(value) {
                CHINESE_ASR_LANGUAGE.to_string()
            } else {
                value.to_string()
            }
        })
}

fn most_common_language(languages: &[String]) -> Option<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for language in languages {
        let normalized = language.trim();
        if normalized.is_empty() {
            continue;
        }

        if let Some((_, count)) = counts
            .iter_mut()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(normalized))
        {
            *count = count.saturating_add(1);
        } else {
            counts.push((normalized.to_string(), 1));
        }
    }

    counts
        .into_iter()
        .fold(None, |best, candidate| match best {
            None => Some(candidate),
            Some((_, best_count)) if candidate.1 > best_count => Some(candidate),
            Some(best) => Some(best),
        })
        .map(|(language, _)| language)
}

fn should_use_forced_aligner(options: &TranscribeOptions) -> bool {
    if !options.write_srt && !options.write_json {
        return false;
    }

    let output_language = normalize_output_language(options.language.as_deref());
    let asr_language = normalize_asr_language(output_language.as_deref());
    match asr_language.as_deref() {
        None => true,
        Some(language) => alignment_language(Some(language), "").is_some(),
    }
}

fn normalize_asr_text(result: &QwenTranscribeResult, language_forced: bool) -> String {
    let text = if language_forced {
        truncate_repeated_language_turn(result.text.trim())
    } else {
        parse_auto_asr_text(&result.raw_output).unwrap_or_else(|| result.text.trim())
    };

    collapse_spaced_acronyms(text)
}

/// The context as the model should read it. The model writes Chinese in
/// Simplified characters, so Traditional terms are matched less reliably.
/// Other languages keep theirs: Japanese kanji must not be simplified.
fn context_for_model(context: &str, asr_language: Option<&str>) -> AppResult<String> {
    if asr_language.is_some_and(|language| language.eq_ignore_ascii_case(CHINESE_ASR_LANGUAGE)) {
        to_simplified_chinese(context)
    } else {
        Ok(context.to_string())
    }
}

/// Converts the model's text to the output language's script.
struct OutputConverter {
    to_traditional: bool,
    /// Context terms, longest first, as (Simplified, the user's spelling).
    /// Simplified to Traditional is ambiguous, so OpenCC alone can misspell
    /// names; these keep the spelling the user typed.
    terms: Vec<(Vec<char>, Vec<char>)>,
}

impl OutputConverter {
    fn new(output_language: Option<&str>, context: &str) -> AppResult<Self> {
        let to_traditional = should_convert_to_traditional_chinese(output_language);
        let mut terms = Vec::new();
        if to_traditional {
            for term in context.split(|c: char| !c.is_alphanumeric()) {
                let original = term.chars().collect::<Vec<_>>();
                let simplified = to_simplified_chinese(term)?.chars().collect::<Vec<_>>();
                // One character is too ambiguous to tie to a term.
                if original.len() >= 2 && !term.is_ascii() && simplified.len() == original.len() {
                    terms.push((simplified, original));
                }
            }
            terms.sort_by_key(|(simplified, _)| std::cmp::Reverse(simplified.len()));
        }
        Ok(Self {
            to_traditional,
            terms,
        })
    }

    fn convert(&self, text: &str) -> AppResult<String> {
        if !self.to_traditional || text.is_empty() {
            return Ok(text.to_string());
        }
        let converted = s2tw_converter()?.convert(text);
        if self.terms.is_empty() {
            return Ok(converted);
        }
        let mut output = converted.chars().collect::<Vec<_>>();
        let simplified = to_simplified_chinese(text)?.chars().collect::<Vec<_>>();
        if simplified.len() != output.len() {
            return Ok(converted);
        }
        let mut restored = vec![false; output.len()];
        for (term, original) in &self.terms {
            for start in 0..(simplified.len() + 1).saturating_sub(term.len()) {
                let range = start..start + term.len();
                if simplified[range.clone()] == term[..] && !restored[range.clone()].contains(&true)
                {
                    output[range.clone()].copy_from_slice(original);
                    restored[range].fill(true);
                }
            }
        }
        Ok(output.into_iter().collect())
    }

    /// Converts aligned units as one text, so a term spread over several
    /// units is still recognized.
    fn convert_units(&self, units: &[AlignedUnit]) -> AppResult<Vec<String>> {
        let joined = units
            .iter()
            .map(|unit| unit.text.as_str())
            .collect::<String>();
        let converted = self.convert(&joined)?;
        if converted.chars().count() != joined.chars().count() {
            return units.iter().map(|unit| self.convert(&unit.text)).collect();
        }
        let mut chars = converted.chars();
        Ok(units
            .iter()
            .map(|unit| chars.by_ref().take(unit.text.chars().count()).collect())
            .collect())
    }
}

fn should_convert_to_traditional_chinese(language: Option<&str>) -> bool {
    language.is_some_and(|value| {
        value
            .trim()
            .eq_ignore_ascii_case(TRADITIONAL_CHINESE_LANGUAGE)
    })
}

fn is_simplified_chinese_output_language(language: &str) -> bool {
    language
        .trim()
        .eq_ignore_ascii_case(SIMPLIFIED_CHINESE_LANGUAGE)
}

fn to_simplified_chinese(text: &str) -> AppResult<String> {
    Ok(opencc_converter(&T2S_CONVERTER, BuiltinConfig::T2s)?.convert(text))
}

fn s2tw_converter() -> AppResult<&'static OpenCC> {
    opencc_converter(&S2TW_CONVERTER, BuiltinConfig::S2tw)
}

fn opencc_converter(
    cell: &'static OnceLock<OpenCC>,
    config: BuiltinConfig,
) -> AppResult<&'static OpenCC> {
    if let Some(converter) = cell.get() {
        return Ok(converter);
    }

    let converter = OpenCC::from_config(config).map_err(|error| {
        AppError::Transcription(format!("OpenCC converter initialization failed: {error}"))
    })?;
    Ok(cell.get_or_init(|| converter))
}

fn parse_auto_asr_text(raw: &str) -> Option<&str> {
    let rest = raw.trim().strip_prefix("language ")?;
    if let Some((_, text)) = rest.split_once("<asr_text>") {
        return Some(truncate_repeated_language_turn(text.trim()));
    }

    for language in ASR_LANGUAGES {
        if let Some(text) = rest.strip_prefix(language) {
            return Some(truncate_repeated_language_turn(text.trim()));
        }
    }
    None
}

/// The model sometimes skips EOS after a transcript and starts another
/// `language <Name>` turn that repeats the tail. Cut the text there. A marker
/// only counts after punctuation, a line break, or non-ASCII text, so speech
/// like "my second language English" stays intact.
fn truncate_repeated_language_turn(text: &str) -> &str {
    const MARKER: &str = "language ";
    let mut search_from = 0;
    while let Some(offset) = text[search_from..].find(MARKER) {
        let start = search_from + offset;
        let rest = &text[start + MARKER.len()..];
        let names_language = ASR_LANGUAGES
            .iter()
            .any(|language| rest.starts_with(language));
        let after_boundary = text[..start].chars().next_back().is_some_and(|previous| {
            previous == '\n' || !previous.is_ascii() || previous.is_ascii_punctuation()
        });
        if names_language && after_boundary {
            return text[..start].trim_end();
        }
        search_from = start + MARKER.len();
    }
    text
}

fn parse_auto_asr_language(raw: &str) -> Option<&'static str> {
    let rest = raw.trim().strip_prefix("language ")?;
    ASR_LANGUAGES
        .iter()
        .copied()
        .find(|language| rest.starts_with(language))
}

fn collapse_spaced_acronyms(text: &str) -> String {
    let chars = text.chars().collect::<Vec<_>>();
    let mut output = String::with_capacity(text.len());
    let mut index = 0;

    while index < chars.len() {
        if chars[index].is_ascii_uppercase() {
            let mut end = index + 1;
            while end + 1 < chars.len() && chars[end] == ' ' && chars[end + 1].is_ascii_uppercase()
            {
                end += 2;
            }

            if end > index + 1 {
                let mut letter_index = index;
                while letter_index < end {
                    output.push(chars[letter_index]);
                    letter_index += 2;
                }
                index = end;
                continue;
            }
        }

        output.push(chars[index]);
        index += 1;
    }

    output
}

#[cfg(test)]
fn build_approximate_segments(text: &str, audio_ms: u64) -> Vec<TranscriptSegment> {
    build_approximate_segments_with_offset(text, audio_ms, 0, true, PunctuationProfile::Chinese)
}

#[cfg(test)]
fn build_streaming_partial_segments(
    completed_segments: &[TranscriptSegment],
    partial_text: &str,
    chunk: AudioRange,
    segment_by_punctuation: bool,
    punctuation_profile: PunctuationProfile,
) -> Vec<TranscriptSegment> {
    let mut segments = completed_segments.to_vec();
    if !partial_text.trim().is_empty() {
        segments.extend(build_approximate_segments_with_offset(
            partial_text,
            chunk.duration_ms(),
            chunk.start_ms(),
            segment_by_punctuation,
            punctuation_profile,
        ));
    }
    segments
}

fn build_approximate_segments_with_offset(
    text: &str,
    audio_ms: u64,
    offset_ms: u64,
    segment_by_punctuation: bool,
    punctuation_profile: PunctuationProfile,
) -> Vec<TranscriptSegment> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }

    let audio_ms = audio_ms.max(1);
    let mut units = transcript_units(text, segment_by_punctuation, punctuation_profile);
    if units.is_empty() {
        return Vec::new();
    }
    units = limit_segment_count(units, audio_ms);

    let total_weight = units
        .iter()
        .map(|unit| weighted_char_count(unit))
        .sum::<usize>()
        .max(1);
    let mut cursor_ms = 0u64;
    let mut segments = Vec::with_capacity(units.len());

    for (index, unit) in units.iter().enumerate() {
        let remaining_segments = units.len() - index;
        let remaining_ms = audio_ms.saturating_sub(cursor_ms).max(1);
        let end_ms = if remaining_segments == 1 {
            audio_ms.max(cursor_ms + 1)
        } else {
            let dynamic_min = (remaining_ms / remaining_segments as u64).clamp(1, MIN_SEGMENT_MS);
            let reserved_ms = dynamic_min.saturating_mul((remaining_segments - 1) as u64);
            let max_duration = remaining_ms.saturating_sub(reserved_ms).max(1);
            let proportional = ((audio_ms as f64) * (weighted_char_count(unit) as f64)
                / (total_weight as f64))
                .round() as u64;
            cursor_ms + proportional.max(dynamic_min).min(max_duration)
        };

        segments.push(TranscriptSegment {
            start_ms: offset_ms.saturating_add(cursor_ms),
            end_ms: offset_ms.saturating_add(end_ms),
            text: unit.clone(),
            speaker: None,
        });
        cursor_ms = end_ms;
    }

    segments
}

fn alignment_language(forced: Option<&str>, detected: &str) -> Option<&'static str> {
    let language = forced.unwrap_or(detected).trim();
    if language.eq_ignore_ascii_case("Chinese") {
        Some("Chinese")
    } else if language.eq_ignore_ascii_case("English") {
        Some("English")
    } else if language.eq_ignore_ascii_case("Cantonese")
        || language.to_ascii_lowercase().starts_with("cantonese (")
    {
        Some("Cantonese")
    } else if language.eq_ignore_ascii_case("French") {
        Some("French")
    } else if language.eq_ignore_ascii_case("German") {
        Some("German")
    } else if language.eq_ignore_ascii_case("Italian") {
        Some("Italian")
    } else if language.eq_ignore_ascii_case("Japanese") {
        Some("Japanese")
    } else if language.eq_ignore_ascii_case("Korean") {
        Some("Korean")
    } else if language.eq_ignore_ascii_case("Portuguese") {
        Some("Portuguese")
    } else if language.eq_ignore_ascii_case("Russian") {
        Some("Russian")
    } else if language.eq_ignore_ascii_case("Spanish") {
        Some("Spanish")
    } else {
        None
    }
}

fn punctuation_profile(language: Option<&str>) -> PunctuationProfile {
    let Some(language) = language
        .map(str::trim)
        .filter(|language| !language.is_empty())
    else {
        return PunctuationProfile::General;
    };
    let language = language.to_ascii_lowercase();

    if matches!(language.as_str(), "arabic" | "persian" | "ar" | "fa") {
        PunctuationProfile::Arabic
    } else if matches!(language.as_str(), "hindi" | "hi") {
        PunctuationProfile::Indic
    } else if matches!(language.as_str(), "japanese" | "ja" | "jp") {
        PunctuationProfile::Japanese
    } else if matches!(language.as_str(), "korean" | "ko" | "kr") {
        PunctuationProfile::Korean
    } else if matches!(
        language.as_str(),
        "chinese"
            | "zh"
            | "chinese (simplified)"
            | "cantonese"
            | "anhui"
            | "dongbei"
            | "fujian"
            | "gansu"
            | "guizhou"
            | "hebei"
            | "henan"
            | "hubei"
            | "hunan"
            | "jiangxi"
            | "ningxia"
            | "shandong"
            | "shaanxi"
            | "shanxi"
            | "sichuan"
            | "tianjin"
            | "yunnan"
            | "zhejiang"
            | "wu language"
            | "minnan language"
    ) || language.starts_with("cantonese (")
    {
        PunctuationProfile::Chinese
    } else {
        PunctuationProfile::General
    }
}

fn punctuation_profile_for_chunk(
    forced_language: Option<&str>,
    detected_language: Option<&str>,
) -> PunctuationProfile {
    punctuation_profile(forced_language.or(detected_language))
}

fn build_aligned_segments_with_offset(
    text: &str,
    aligned_units: &[AlignedUnit],
    language: &str,
    output_converter: &OutputConverter,
    offset_ms: u64,
    audio_ms: u64,
    segment_by_punctuation: bool,
) -> AppResult<Option<Vec<TranscriptSegment>>> {
    let text_units = tokenize_alignment_units(text, language);
    if text_units.is_empty() || aligned_units.len() != text_units.len() {
        return Ok(None);
    }

    let phrase_texts = transcript_units(
        text,
        segment_by_punctuation,
        punctuation_profile(Some(language)),
    );
    if phrase_texts.is_empty() {
        return Ok(None);
    }

    let mut aligned_cursor = 0usize;
    let mut segments = Vec::with_capacity(phrase_texts.len());
    for phrase in phrase_texts {
        let phrase_unit_count = tokenize_alignment_units(&phrase, language).len();
        if phrase_unit_count == 0 {
            continue;
        }
        let aligned_end = aligned_cursor.saturating_add(phrase_unit_count);
        if aligned_end > aligned_units.len() {
            return Ok(None);
        }

        let first = &aligned_units[aligned_cursor];
        let last = &aligned_units[aligned_end - 1];
        let local_start = first.start_ms.min(audio_ms.saturating_sub(1));
        let local_end = last
            .end_ms
            .max(local_start.saturating_add(1))
            .min(audio_ms.max(1));
        let phrase = output_converter.convert(&phrase)?;
        segments.push(TranscriptSegment {
            start_ms: offset_ms.saturating_add(local_start),
            end_ms: offset_ms.saturating_add(local_end),
            text: phrase,
            speaker: None,
        });
        aligned_cursor = aligned_end;
    }

    if aligned_cursor != aligned_units.len() || segments.is_empty() {
        return Ok(None);
    }

    for index in 1..segments.len() {
        let previous_end = segments[index - 1].end_ms;
        if segments[index].start_ms < previous_end {
            segments[index].start_ms = previous_end;
        }
        if segments[index].end_ms <= segments[index].start_ms {
            segments[index].end_ms = segments[index].start_ms.saturating_add(1);
        }
    }

    Ok(Some(segments))
}

fn aligned_words_with_offset(
    aligned_units: &[AlignedUnit],
    output_converter: &OutputConverter,
    offset_ms: u64,
    audio_ms: u64,
) -> AppResult<Vec<TranscriptWord>> {
    let mut words = Vec::with_capacity(aligned_units.len());
    let texts = output_converter.convert_units(aligned_units)?;
    for (unit, text) in aligned_units.iter().zip(texts) {
        let local_start = unit.start_ms.min(audio_ms.saturating_sub(1));
        let local_end = unit
            .end_ms
            .max(local_start.saturating_add(1))
            .min(audio_ms.max(1));
        if text.trim().is_empty() {
            continue;
        }
        words.push(TranscriptWord {
            start_ms: offset_ms.saturating_add(local_start),
            end_ms: offset_ms.saturating_add(local_end),
            text,
        });
    }
    Ok(words)
}

fn format_duration_short(ms: u64) -> String {
    let total_seconds = (ms as f64 / 1000.0).round() as u64;
    if total_seconds < 60 {
        return format!("{total_seconds} 秒");
    }

    let minutes = total_seconds / 60;
    let seconds = total_seconds % 60;
    format!("{minutes} 分 {seconds:02} 秒")
}

fn split_transcript_units(text: &str, punctuation_profile: PunctuationProfile) -> Vec<String> {
    let mut units = Vec::new();

    if matches!(punctuation_profile, PunctuationProfile::General) {
        split_sentence_unit(text, punctuation_profile, &mut units);
    } else {
        let mut pending_sentence = String::new();
        let mut sentences = text.split_sentence_bounds().peekable();
        while let Some(sentence) = sentences.next() {
            pending_sentence.push_str(sentence);
            if sentences.peek().is_some_and(|next| {
                should_merge_sentence_boundary(sentence, next, punctuation_profile)
            }) {
                continue;
            }
            split_sentence_unit(&pending_sentence, punctuation_profile, &mut units);
            pending_sentence.clear();
        }
    }

    units
}

fn split_sentence_unit(
    text: &str,
    punctuation_profile: PunctuationProfile,
    units: &mut Vec<String>,
) {
    let mut current = String::new();
    let mut current_chars = 0usize;
    let mut closing_punctuation = Vec::new();
    let mut boundary_pending = false;

    for character in text.chars() {
        if matches!(character, '\n' | '\r') {
            push_segment_unit(units, &mut current, &mut current_chars);
            closing_punctuation.clear();
            boundary_pending = false;
            continue;
        }

        if character.is_whitespace() {
            if boundary_pending {
                push_segment_unit(units, &mut current, &mut current_chars);
                boundary_pending = false;
            } else if !current.ends_with(' ') && !current.is_empty() {
                current.push(' ');
            }
            continue;
        }

        if boundary_pending && !is_boundary_suffix(character, punctuation_profile) {
            push_segment_unit(units, &mut current, &mut current_chars);
            boundary_pending = false;
        }

        let is_inside_punctuation = !closing_punctuation.is_empty();
        current.push(character);
        current_chars += 1;

        if character == '"' {
            if closing_punctuation.last() == Some(&character) {
                closing_punctuation.pop();
            } else {
                closing_punctuation.push(character);
            }
        } else if let Some(expected_closing) = matching_closing_punctuation(character) {
            closing_punctuation.push(expected_closing);
        } else if closing_punctuation.last() == Some(&character) {
            closing_punctuation.pop();
        }

        let is_hard_boundary =
            is_phrase_boundary(character, punctuation_profile) && !is_inside_punctuation;
        let is_long_soft_boundary = is_soft_boundary(character, punctuation_profile)
            && !is_inside_punctuation
            && current_chars >= TARGET_SRT_CHARS;
        if is_hard_boundary || is_long_soft_boundary {
            boundary_pending = true;
        }
    }

    push_segment_unit(units, &mut current, &mut current_chars);
}

fn transcript_units(
    text: &str,
    segment_by_punctuation: bool,
    punctuation_profile: PunctuationProfile,
) -> Vec<String> {
    if segment_by_punctuation {
        split_transcript_units(text, punctuation_profile)
    } else {
        let text = text.trim();
        (!text.is_empty())
            .then(|| text.to_string())
            .into_iter()
            .collect()
    }
}

fn limit_segment_count(units: Vec<String>, audio_ms: u64) -> Vec<String> {
    let max_segments = usize::try_from(audio_ms).unwrap_or(usize::MAX).max(1);
    if units.len() <= max_segments {
        return units;
    }

    let total_units = units.len();
    let mut merged = vec![String::new(); max_segments];
    for (index, unit) in units.into_iter().enumerate() {
        let bucket = (index * max_segments) / total_units;
        merged[bucket].push_str(&unit);
    }

    merged
        .into_iter()
        .filter(|unit| !unit.trim().is_empty())
        .collect()
}

fn push_segment_unit(units: &mut Vec<String>, current: &mut String, current_chars: &mut usize) {
    let unit = current.trim();
    if !unit.is_empty() {
        units.push(unit.to_string());
    }
    current.clear();
    *current_chars = 0;
}

fn is_phrase_boundary(character: char, punctuation_profile: PunctuationProfile) -> bool {
    matches!(character, ';' | '；' | '؛')
        || matches!(punctuation_profile, PunctuationProfile::General)
            && matches!(character, '。' | '，' | '！' | '？' | '!' | '?')
        || matches!(punctuation_profile, PunctuationProfile::Chinese)
            && matches!(character, '，' | '、')
        || matches!(punctuation_profile, PunctuationProfile::Japanese) && character == '、'
}

fn is_soft_boundary(character: char, punctuation_profile: PunctuationProfile) -> bool {
    matches!(character, ',' | '：' | ':' | '،')
        || matches!(punctuation_profile, PunctuationProfile::General)
            && matches!(character, '.' | '、')
        || matches!(punctuation_profile, PunctuationProfile::Korean)
            && matches!(character, '，' | '、')
}

fn is_boundary_suffix(character: char, punctuation_profile: PunctuationProfile) -> bool {
    is_phrase_boundary(character, punctuation_profile) || is_closing_punctuation(character)
}

fn should_merge_sentence_boundary(
    sentence: &str,
    next: &str,
    punctuation_profile: PunctuationProfile,
) -> bool {
    matches!(punctuation_profile, PunctuationProfile::Korean)
        && sentence.chars().last().is_some_and(is_closing_punctuation)
        && next.chars().next().is_some_and(char::is_alphanumeric)
}

fn is_closing_punctuation(character: char) -> bool {
    matches!(
        character,
        '"' | ')'
            | ']'
            | '}'
            | '’'
            | '”'
            | '」'
            | '』'
            | '）'
            | '】'
            | '〕'
            | '］'
            | '｝'
            | '〉'
            | '》'
            | '〙'
            | '〗'
    )
}

fn matching_closing_punctuation(character: char) -> Option<char> {
    match character {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '‘' => Some('’'),
        '“' => Some('”'),
        '「' => Some('」'),
        '『' => Some('』'),
        '（' => Some('）'),
        '【' => Some('】'),
        '〔' => Some('〕'),
        '［' => Some('］'),
        '｛' => Some('｝'),
        '〈' => Some('〉'),
        '《' => Some('》'),
        '〘' => Some('〙'),
        '〖' => Some('〗'),
        _ => None,
    }
}

fn weighted_char_count(text: &str) -> usize {
    text.chars()
        .filter(|character| !character.is_whitespace())
        .count()
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_a_phrase_loop_to_one_copy() {
        assert_eq!(
            strip_repetition_loop("ごさ恥ずかしい。いや恥ずかしい。恥ずかしい。恥ずかしい。恥ずかしい。恥ずかしい。恥ず\u{FFFD}")
                .as_deref(),
            Some("ごさ恥ずかしい。いや恥ずかしい。")
        );
    }

    #[test]
    fn drops_a_loop_with_no_letters() {
        assert_eq!(
            strip_repetition_loop("language Japanese…。…。…。…。…。…。…").as_deref(),
            Some("language Japanese")
        );
        assert_eq!(
            strip_repetition_loop("…。…。…。…。…。").as_deref(),
            Some("")
        );
    }

    #[test]
    fn leaves_text_without_a_loop_unresolved() {
        assert_eq!(
            strip_repetition_loop("今日はいい天気ですね。散歩に行きましょう。"),
            None
        );
        assert_eq!(strip_repetition_loop("はい。はい。はい。"), None);
    }

    const CONTEXT: &str = "紅蘋果、黃香蕉、綠葡萄、紫葡萄、水蜜桃、哈密瓜、火龍果、百香果、奇異果、小番茄、大西瓜、甜柳丁";

    fn decoded(text: &str, status: StreamingStatus) -> StreamingTranscribeResult {
        StreamingTranscribeResult {
            transcription: QwenTranscribeResult {
                text: text.into(),
                language: "forced".into(),
                raw_output: text.into(),
                duration_seconds: 5.0,
                timings: Default::default(),
            },
            status,
        }
    }

    /// Settles `first`, with `retry` as what decoding without context gives.
    /// No `retry` means decoding again is a test failure.
    fn settle(
        first: StreamingTranscribeResult,
        context: &str,
        retry: Option<StreamingTranscribeResult>,
    ) -> AppResult<String> {
        settled_chunk_result_with_context(
            first,
            context,
            || Ok(retry.expect("unexpected retry")),
            &CancellationToken::default(),
            1,
            1,
        )
        .map(|result| result.text)
    }

    #[test]
    fn retries_a_truncated_chunk_without_context() {
        use StreamingStatus::{Completed, ReachedTokenLimit};
        let retried = settle(
            decoded(CONTEXT, ReachedTokenLimit),
            CONTEXT,
            Some(decoded("嗯。", Completed)),
        );
        assert_eq!(retried.unwrap(), "嗯。");

        assert!(settle(decoded(CONTEXT, ReachedTokenLimit), "", None).is_err());
        assert!(settle(
            decoded(CONTEXT, ReachedTokenLimit),
            CONTEXT,
            Some(decoded(CONTEXT, ReachedTokenLimit)),
        )
        .is_err());
    }

    #[test]
    fn drops_a_context_echo_that_ended_normally() {
        use StreamingStatus::Completed;
        let speech = "今天早上天氣很好，我們先去公園散步，然後到市場買菜，中午再回家一起煮飯。";
        let retried = settle(
            decoded(&format!("{speech}{CONTEXT}"), Completed),
            CONTEXT,
            Some(decoded(speech, Completed)),
        );
        assert_eq!(retried.unwrap(), speech);

        let simplified_echo = to_simplified_chinese(CONTEXT).unwrap();
        let retried = settle(
            decoded(&simplified_echo, Completed),
            CONTEXT,
            Some(decoded("嗯。", Completed)),
        );
        assert_eq!(retried.unwrap(), "嗯。");
    }

    #[test]
    fn keeps_context_terms_that_were_spoken() {
        use StreamingStatus::Completed;
        let term = "我買了紅蘋果、黃香蕉、綠葡萄。";
        assert_eq!(
            settle(decoded(term, Completed), CONTEXT, None).unwrap(),
            term
        );

        let misspelled = CONTEXT.replace('蜜', "密").replace('柳', "留");
        let read_aloud = settle(
            decoded(CONTEXT, Completed),
            CONTEXT,
            Some(decoded(&misspelled, Completed)),
        );
        assert_eq!(read_aloud.unwrap(), CONTEXT);
    }

    fn assert_roughly_eq(actual: f64, expected: f64) {
        let difference = (actual - expected).abs();
        assert!(
            difference < 0.000_001,
            "expected {actual} to be roughly {expected}, difference {difference}"
        );
    }

    #[test]
    fn orders_vad_asr_alignment_and_finalization_progress() {
        assert_roughly_eq(
            TRANSCRIPTION_WORK_START_PERCENT,
            MODEL_LOAD_PROGRESS_PERCENT,
        );
        assert_roughly_eq(VAD_PHASE_START, 0.0);
        assert_roughly_eq(VAD_PHASE_END - VAD_PHASE_START, 0.05);
        assert_roughly_eq(TRANSCRIBE_PHASE_START, VAD_PHASE_END);
        let asr_end = progress_between(0.0, 1.0, TRANSCRIBE_PHASE_END_WITH_ALIGNMENT);
        let alignment_start = progress_between(0.0, 1.0, ALIGN_PHASE_START);
        let alignment_end = progress_between(0.0, 1.0, ALIGN_PHASE_END);
        let no_alignment_end = progress_between(0.0, 1.0, TRANSCRIBE_PHASE_END_WITHOUT_ALIGNMENT);
        assert!(asr_end <= alignment_start);
        assert!(alignment_start <= alignment_end);
        assert!(alignment_end <= no_alignment_end);
    }

    #[test]
    fn weights_asr_progress_by_audio_duration_and_chunk_overhead() {
        let one_second = audio::ASR_SAMPLE_RATE as usize;
        let chunks = vec![
            AudioRange::new(0, one_second),
            AudioRange::new(one_second, one_second * 3),
        ];

        assert_eq!(chunk_work_ms(chunks[0]), 1_000 + ASR_CHUNK_OVERHEAD_MS);
        assert_eq!(chunk_work_ms(chunks[1]), 2_000 + ASR_CHUNK_OVERHEAD_MS);
        assert_eq!(
            total_chunk_work_ms(&chunks),
            3_000 + ASR_CHUNK_OVERHEAD_MS * 2
        );
    }

    #[test]
    fn streaming_progress_advances_monotonically_without_completing_the_chunk() {
        let token_counts = [0, 1, 4, 16, 64, 512];
        let ratios = token_counts.map(estimated_stream_progress_ratio);

        assert_eq!(ratios[0], 0.0);
        assert!(ratios.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(ratios[1] > 0.0);
        assert!(ratios
            .iter()
            .all(|ratio| *ratio <= STREAM_PROGRESS_MAX_RATIO));
        assert!(ratios.iter().all(|ratio| *ratio < 1.0));
        assert_roughly_eq(ratios[3], 0.45);
        assert!(ratios[5] < STREAM_PROGRESS_MAX_RATIO);
    }

    #[test]
    fn unflushed_work_counts_waiting_chunks_and_decoding_share() {
        let chunk = |start_ms: usize, end_ms: usize| AudioRange::new(start_ms * 16, end_ms * 16);
        let chunks = [chunk(0, 1_000), chunk(1_000, 3_000), chunk(3_000, 4_000)];
        let mut finished = BTreeMap::new();
        assert_eq!(unflushed_work_ms(&chunks, &finished, &[]), 0);

        finished.insert(
            1,
            QwenTranscribeResult {
                text: String::new(),
                language: String::new(),
                raw_output: String::new(),
                duration_seconds: 2.0,
                timings: InferenceTimings::default(),
            },
        );
        let waiting = chunk_work_ms(chunks[1]);
        assert_eq!(unflushed_work_ms(&chunks, &finished, &[]), waiting);

        let decoding = [RowProgress {
            index: 2,
            generated_tokens: 8,
        }];
        let expected =
            waiting + (chunk_work_ms(chunks[2]) as f64 * estimated_stream_progress_ratio(8)) as u64;
        assert_eq!(unflushed_work_ms(&chunks, &finished, &decoding), expected);
    }

    #[test]
    fn estimates_eta_from_observed_asr_work() {
        assert_eq!(
            estimate_remaining_ms_from_elapsed(10_000, 25_000, 100_000),
            Some(30_000)
        );
        assert_eq!(estimate_remaining_ms_from_elapsed(10_000, 0, 100_000), None);
        assert_eq!(
            estimate_remaining_ms_from_elapsed(10_000, 100_000, 100_000),
            None
        );
    }

    #[test]
    fn reuses_only_the_same_asr_model_within_the_idle_ttl() {
        let cached = Path::new("/models/qwen3-asr-0.6b");
        let full = AsrPrecision::Full;

        assert!(should_reuse_cached_engine(
            cached,
            full,
            cached,
            full,
            ASR_ENGINE_IDLE_TTL - Duration::from_secs(1)
        ));
        assert!(!should_reuse_cached_engine(
            cached,
            full,
            Path::new("/models/qwen3-asr-1.7b"),
            full,
            Duration::ZERO
        ));
        assert!(!should_reuse_cached_engine(
            cached,
            full,
            cached,
            full,
            ASR_ENGINE_IDLE_TTL + Duration::from_secs(1)
        ));
    }

    #[test]
    fn does_not_reuse_a_cached_engine_with_a_different_precision() {
        let cached = Path::new("/models/qwen3-asr-0.6b");

        assert!(!should_reuse_cached_engine(
            cached,
            AsrPrecision::Full,
            cached,
            AsrPrecision::Int8,
            Duration::ZERO
        ));
        assert!(!should_reuse_cached_engine(
            cached,
            AsrPrecision::Int8,
            cached,
            AsrPrecision::Full,
            Duration::ZERO
        ));
    }

    #[test]
    fn stale_cache_generation_keeps_reaper_alive_for_newer_work() {
        assert_eq!(cache_reaper_action(41, 42), CacheReaperAction::KeepRunning);
        assert_eq!(
            cache_reaper_action(42, 42),
            CacheReaperAction::ExpireCurrent
        );
    }

    #[test]
    fn parses_auto_language_without_eating_text_prefix() {
        let raw = "language ChineseAI幫你股票賺了很多錢嗎？";

        assert_eq!(parse_auto_asr_text(raw), Some("AI幫你股票賺了很多錢嗎？"));
    }

    #[test]
    fn parses_auto_language_with_asr_text_marker() {
        let raw = "language Chinese<asr_text>AI幫你股票賺了很多錢嗎？";

        assert_eq!(parse_auto_asr_text(raw), Some("AI幫你股票賺了很多錢嗎？"));
    }

    #[test]
    fn drops_a_repeated_language_turn_after_the_text() {
        let raw = "language Chinese理你，OK。\nlanguage Chinese理你，OK。";

        assert_eq!(parse_auto_asr_text(raw), Some("理你，OK。"));
        assert_eq!(
            truncate_repeated_language_turn("拜拜。language Chinese歡迎給我五星評價"),
            "拜拜。"
        );
        assert_eq!(
            truncate_repeated_language_turn("理你language Chinese理你"),
            "理你"
        );
    }

    #[test]
    fn keeps_spoken_mentions_of_a_language() {
        let text = "My second language English is better than my third.";

        assert_eq!(truncate_repeated_language_turn(text), text);
    }

    #[test]
    fn tracks_all_qwen_asr_languages_and_dialects() {
        assert_eq!(ASR_LANGUAGES.len(), 52);
    }

    #[test]
    fn parses_auto_dialect_with_asr_text_marker() {
        let raw = "language Cantonese (Hong Kong accent)<asr_text>今日天氣很好。";

        assert_eq!(parse_auto_asr_text(raw), Some("今日天氣很好。"));
    }

    #[test]
    fn parses_every_auto_language_without_marker() {
        for language in ASR_LANGUAGES {
            let raw = format!("language {language}轉錄文字");

            assert_eq!(
                parse_auto_asr_text(&raw),
                Some("轉錄文字"),
                "failed to parse {language}"
            );
        }
    }

    #[test]
    fn collapses_spaced_acronyms() {
        assert_eq!(
            collapse_spaced_acronyms("A I客服和S A P系統"),
            "AI客服和SAP系統"
        );
    }

    #[test]
    fn detects_chinese_language_for_traditional_conversion() {
        assert!(should_convert_to_traditional_chinese(Some("Chinese")));
        assert!(should_convert_to_traditional_chinese(Some(" chinese ")));
        assert!(!should_convert_to_traditional_chinese(Some(
            "Chinese (Simplified)"
        )));
        assert!(!should_convert_to_traditional_chinese(Some("auto")));
        assert!(!should_convert_to_traditional_chinese(Some("English")));
        assert!(!should_convert_to_traditional_chinese(None));
    }

    #[test]
    fn preserves_official_language_hint_casing() {
        assert_eq!(
            normalize_output_language(Some(" Cantonese (Hong Kong accent) ")).as_deref(),
            Some("Cantonese (Hong Kong accent)")
        );
    }

    #[test]
    fn maps_simplified_chinese_output_to_official_asr_language() {
        assert_eq!(
            normalize_asr_language(Some("Chinese (Simplified)")).as_deref(),
            Some("Chinese")
        );
        assert_eq!(
            normalize_asr_language(Some(" Cantonese (Hong Kong accent) ")).as_deref(),
            Some("Cantonese (Hong Kong accent)")
        );
        assert_eq!(normalize_asr_language(None), None);
    }

    fn convert_output(text: &str, language: Option<&str>, context: &str) -> AppResult<String> {
        OutputConverter::new(language, context)?.convert(text)
    }

    #[test]
    fn simplifies_the_context_only_for_chinese_speech() {
        let context = "漢語轉換、東京";
        let simplified = context_for_model(context, Some("Chinese")).unwrap();
        assert_eq!(simplified, "汉语转换、东京");
        for language in [Some("Japanese"), None] {
            assert_eq!(context_for_model(context, language).unwrap(), context);
        }
    }

    #[test]
    fn output_keeps_the_context_spelling_of_ambiguous_terms() {
        let text = "请范小云和钟表师傅说明";
        assert_eq!(
            convert_output(text, Some("Chinese"), "鍾表師傅、范小雲").unwrap(),
            "請范小雲和鍾表師傅說明"
        );
        assert_eq!(
            convert_output(text, Some("Chinese (Simplified)"), "鍾表師傅、范小雲").unwrap(),
            text
        );
    }

    #[test]
    fn aligned_words_keep_the_context_spelling_across_units() {
        let units = ["请", "钟", "表", "师", "傅", "OK"].map(|text| AlignedUnit {
            text: text.into(),
            start_ms: 0,
            end_ms: 1,
        });
        let words = OutputConverter::new(Some("Chinese"), "鍾表師傅")
            .unwrap()
            .convert_units(&units)
            .unwrap();
        assert_eq!(words, ["請", "鍾", "表", "師", "傅", "OK"]);
    }

    #[test]
    fn converts_simplified_chinese_to_taiwan_traditional() {
        assert_eq!(
            convert_output("汉语转换", Some("Chinese"), "").unwrap(),
            "漢語轉換"
        );
    }

    #[test]
    fn skips_conversion_for_non_chinese_output_language() {
        assert_eq!(
            convert_output("汉语转换", Some("English"), "").unwrap(),
            "汉语转换"
        );
    }

    #[test]
    fn skips_conversion_for_simplified_chinese_output_language() {
        assert_eq!(
            convert_output("汉语转换", Some("Chinese (Simplified)"), "").unwrap(),
            "汉语转换"
        );
    }

    #[test]
    fn normalizes_auto_result_from_raw_output() {
        let result = QwenTranscribeResult {
            text: "I幫你股票賺了很多錢嗎？".into(),
            language: "ChineseA".into(),
            raw_output: "language ChineseA I幫你股票賺了很多錢嗎？".into(),
            duration_seconds: 1.0,
            timings: InferenceTimings::default(),
        };

        assert_eq!(
            normalize_asr_text(&result, false),
            "AI幫你股票賺了很多錢嗎？"
        );
    }

    #[test]
    fn splits_transcript_text_into_readable_units() {
        let units = split_transcript_units(
            "AI幫你股票賺了很多錢嗎？我們今天討論風險控管，還有資產配置。最後看實際案例。",
            PunctuationProfile::Chinese,
        );

        assert_eq!(
            units,
            vec![
                "AI幫你股票賺了很多錢嗎？",
                "我們今天討論風險控管，",
                "還有資產配置。",
                "最後看實際案例。"
            ]
        );
    }

    #[test]
    fn splits_short_japanese_text_at_ideographic_punctuation() {
        let units = split_transcript_units(
            "今日は晴れ、明日は雨。次は映画です！",
            PunctuationProfile::Japanese,
        );

        assert_eq!(units, vec!["今日は晴れ、", "明日は雨。", "次は映画です！"]);
    }

    #[test]
    fn keeps_japanese_title_punctuation_together() {
        let units = split_transcript_units(
            "映画『ちいかわ、人魚の島のひみつ』。公開が楽しみです。",
            PunctuationProfile::Japanese,
        );

        assert_eq!(
            units,
            vec!["映画『ちいかわ、人魚の島のひみつ』。", "公開が楽しみです。"]
        );
    }

    #[test]
    fn keeps_closing_and_repeated_punctuation_with_the_previous_unit() {
        let units = split_transcript_units(
            "「急いで！」次は何？！大丈夫。",
            PunctuationProfile::Japanese,
        );

        assert_eq!(units, vec!["「急いで！」", "次は何？！", "大丈夫。"]);
    }

    #[test]
    fn selects_language_specific_punctuation_profiles() {
        assert_eq!(
            punctuation_profile_for_chunk(Some("English"), Some("Japanese")),
            PunctuationProfile::General
        );
        assert_eq!(
            punctuation_profile_for_chunk(None, Some("Korean")),
            PunctuationProfile::Korean
        );
        assert_eq!(
            punctuation_profile_for_chunk(None, Some("Persian")),
            PunctuationProfile::Arabic
        );
        assert_eq!(
            punctuation_profile_for_chunk(None, Some("Hindi")),
            PunctuationProfile::Indic
        );
        assert_eq!(
            punctuation_profile_for_chunk(None, Some("Cantonese (Hong Kong accent)")),
            PunctuationProfile::Chinese
        );
    }

    #[test]
    fn splits_short_korean_sentences_at_periods() {
        let units = split_transcript_units("안녕하세요. 반갑습니다.", PunctuationProfile::Korean);

        assert_eq!(units, vec!["안녕하세요.", "반갑습니다."]);
    }

    #[test]
    fn keeps_korean_commas_and_decimal_points_inside_sentences() {
        let units = split_transcript_units(
            "사과, 배, 포도를 샀고 가격은 3.14원입니다. 다음 문장입니다.",
            PunctuationProfile::Korean,
        );

        assert_eq!(
            units,
            vec![
                "사과, 배, 포도를 샀고 가격은 3.14원입니다.",
                "다음 문장입니다."
            ]
        );
    }

    #[test]
    fn keeps_korean_closing_quotes_with_the_previous_sentence() {
        let units = split_transcript_units(
            "그가 “괜찮아요?”라고 물었습니다. 네.",
            PunctuationProfile::Korean,
        );

        assert_eq!(units, vec!["그가 “괜찮아요?”라고 물었습니다.", "네."]);
    }

    #[test]
    fn keeps_ideographic_commas_language_specific() {
        let text = "今日は晴れ、明日は雨。";

        assert_eq!(
            split_transcript_units(text, PunctuationProfile::Japanese),
            vec!["今日は晴れ、", "明日は雨。"]
        );
        assert_eq!(
            split_transcript_units(text, PunctuationProfile::Korean),
            vec![text]
        );
    }

    #[test]
    fn splits_arabic_and_indic_sentence_terminators() {
        assert_eq!(
            split_transcript_units("مرحبًا. كيف حالك؟ بخير.", PunctuationProfile::Arabic),
            vec!["مرحبًا.", "كيف حالك؟", "بخير."]
        );
        assert_eq!(
            split_transcript_units("यह पहला वाक्य है। यह दूसरा वाक्य है।", PunctuationProfile::Indic,),
            vec!["यह पहला वाक्य है।", "यह दूसरा वाक्य है।"]
        );
    }

    #[test]
    fn splits_english_only_at_punctuation_boundaries() {
        let text = "Interview Mr. Swallows. Give Mr. Swallows your full attention. Whatever Mr. Swallows says is good, and you're going to go along with it.";
        let units = split_transcript_units(text, PunctuationProfile::General);

        assert!(units.len() > 1);
        assert!(units
            .iter()
            .take(units.len() - 1)
            .all(|unit| unit
                .chars()
                .last()
                .is_some_and(|character| is_phrase_boundary(
                    character,
                    PunctuationProfile::General
                ) || is_soft_boundary(
                    character,
                    PunctuationProfile::General
                ))));
        assert_eq!(
            units
                .iter()
                .flat_map(|unit| tokenize_alignment_units(unit, "English"))
                .collect::<Vec<_>>(),
            tokenize_alignment_units(text, "English")
        );
    }

    #[test]
    fn keeps_short_latin_abbreviations_on_the_existing_general_profile() {
        let text = "Interview Mr. Swallows.";

        assert_eq!(
            split_transcript_units(text, PunctuationProfile::General),
            vec![text]
        );
    }

    #[test]
    fn keeps_long_unpunctuated_text_in_one_unit() {
        let text = "This deliberately long transcript has no punctuation and must remain a single subtitle unit even after passing the former seventy two character limit";

        assert_eq!(
            split_transcript_units(text, PunctuationProfile::General),
            vec![text]
        );
    }

    #[test]
    fn keeps_punctuation_in_one_unit_when_segmentation_is_disabled() {
        let text = "第一句，第二句。Third sentence!";

        assert_eq!(
            transcript_units(text, false, PunctuationProfile::Japanese),
            vec![text]
        );
    }

    #[test]
    fn falls_back_when_forced_alignment_exceeds_model_context() {
        let result = forced_alignment_or_fallback(
            Err(AppError::ForcedAlignmentTooLong {
                tokens: 9_209,
                max_tokens: 8_192,
            }),
            1,
            1,
        )
        .unwrap();

        assert!(result.is_none());
    }

    #[test]
    fn preserves_other_forced_alignment_errors() {
        let error = forced_alignment_or_fallback(
            Err(AppError::Transcription("inference failed".into())),
            2,
            3,
        )
        .unwrap_err();

        assert!(error.to_string().contains("chunk 2/3"));
        assert!(error.to_string().contains("inference failed"));
    }

    #[test]
    fn preserves_complete_words_for_forced_alignment() {
        let text = "No, I completely understand. I've been trying to get this interview for nearly six months now, so I'm gonna make sure I use this one hour to the full. Make sure you only film Mr. Swallow's left side, not his right.";
        let text_units = tokenize_alignment_units(text, "English");
        let aligned = text_units
            .iter()
            .enumerate()
            .map(|(index, word)| AlignedUnit {
                text: word.clone(),
                start_ms: index as u64 * 100,
                end_ms: index as u64 * 100 + 80,
            })
            .collect::<Vec<_>>();

        let segments = build_aligned_segments_with_offset(
            text,
            &aligned,
            "English",
            &OutputConverter::new(Some("English"), "").unwrap(),
            0,
            aligned.len() as u64 * 100,
            true,
        )
        .unwrap()
        .expect("punctuation-based splitting should preserve alignment units");

        assert_eq!(
            segments
                .iter()
                .flat_map(|segment| tokenize_alignment_units(&segment.text, "English"))
                .collect::<Vec<_>>(),
            text_units
        );
    }

    #[test]
    fn preserves_japanese_punctuation_splits_for_forced_alignment() {
        let text = "今日は晴れ、明日は雨。";
        let text_units = tokenize_alignment_units(text, "Japanese");
        let aligned = text_units
            .iter()
            .enumerate()
            .map(|(index, character)| AlignedUnit {
                text: character.clone(),
                start_ms: index as u64 * 100,
                end_ms: index as u64 * 100 + 80,
            })
            .collect::<Vec<_>>();

        let segments = build_aligned_segments_with_offset(
            text,
            &aligned,
            "Japanese",
            &OutputConverter::new(Some("Japanese"), "").unwrap(),
            0,
            aligned.len() as u64 * 100,
            true,
        )
        .unwrap()
        .expect("Japanese punctuation splitting should preserve alignment units");

        assert_eq!(
            segments
                .iter()
                .map(|segment| segment.text.as_str())
                .collect::<Vec<_>>(),
            vec!["今日は晴れ、", "明日は雨。"]
        );
        assert_eq!(
            segments
                .iter()
                .flat_map(|segment| tokenize_alignment_units(&segment.text, "Japanese"))
                .collect::<Vec<_>>(),
            text_units
        );
        assert!(segments
            .windows(2)
            .all(|pair| pair[0].end_ms <= pair[1].start_ms));
    }

    #[test]
    fn preserves_korean_sentence_splits_for_forced_alignment() {
        let text = "안녕하세요. 반갑습니다.";
        let text_units = tokenize_alignment_units(text, "Korean");
        let aligned = text_units
            .iter()
            .enumerate()
            .map(|(index, word)| AlignedUnit {
                text: word.clone(),
                start_ms: index as u64 * 500,
                end_ms: index as u64 * 500 + 400,
            })
            .collect::<Vec<_>>();

        let segments = build_aligned_segments_with_offset(
            text,
            &aligned,
            "Korean",
            &OutputConverter::new(Some("Korean"), "").unwrap(),
            0,
            aligned.len() as u64 * 500,
            true,
        )
        .unwrap()
        .expect("Korean sentence splitting should preserve alignment units");

        assert_eq!(
            segments
                .iter()
                .map(|segment| segment.text.as_str())
                .collect::<Vec<_>>(),
            vec!["안녕하세요.", "반갑습니다."]
        );
        assert!(segments
            .windows(2)
            .all(|pair| pair[0].end_ms <= pair[1].start_ms));
    }

    #[test]
    fn approximate_segments_cover_audio_with_monotonic_ranges() {
        let text = "AI幫你股票賺了很多錢嗎？我們今天討論風險控管，還有資產配置。最後看實際案例。";
        let segments = build_approximate_segments(text, 10_000);

        assert!(segments.len() > 1);
        assert_eq!(segments.first().map(|segment| segment.start_ms), Some(0));
        assert_eq!(segments.last().map(|segment| segment.end_ms), Some(10_000));

        for pair in segments.windows(2) {
            assert!(pair[0].end_ms > pair[0].start_ms);
            assert_eq!(pair[0].end_ms, pair[1].start_ms);
        }

        let rebuilt = segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect::<String>();
        assert_eq!(rebuilt, text);
    }

    #[test]
    fn approximate_segments_use_one_cue_when_segmentation_is_disabled() {
        let text = "第一句，第二句。Third sentence!";
        let segments = build_approximate_segments_with_offset(
            text,
            10_000,
            2_000,
            false,
            PunctuationProfile::General,
        );

        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].start_ms, 2_000);
        assert_eq!(segments[0].end_ms, 12_000);
        assert_eq!(segments[0].text, text);
    }

    #[test]
    fn approximate_segments_keep_vad_chunk_offsets() {
        let mut segments = build_approximate_segments_with_offset(
            "第一段。",
            1_000,
            0,
            true,
            PunctuationProfile::Chinese,
        );
        segments.extend(build_approximate_segments_with_offset(
            "第二段。",
            1_500,
            2_500,
            true,
            PunctuationProfile::Chinese,
        ));

        assert_eq!(segments.first().map(|segment| segment.start_ms), Some(0));
        assert_eq!(segments.first().map(|segment| segment.end_ms), Some(1_000));
        assert_eq!(segments.last().map(|segment| segment.start_ms), Some(2_500));
        assert_eq!(segments.last().map(|segment| segment.end_ms), Some(4_000));
    }

    #[test]
    fn streaming_partial_segments_replace_only_the_active_chunk() {
        let completed = vec![TranscriptSegment {
            start_ms: 0,
            end_ms: 1_000,
            text: "上一段。".into(),
            speaker: None,
        }];
        let chunk = AudioRange::new(
            audio::ASR_SAMPLE_RATE as usize * 2,
            audio::ASR_SAMPLE_RATE as usize * 5,
        );

        let segments = build_streaming_partial_segments(
            &completed,
            "正在串流。",
            chunk,
            true,
            PunctuationProfile::Chinese,
        );

        assert_eq!(segments[0].text, "上一段。");
        assert_eq!(segments[1].text, "正在串流。");
        assert_eq!(segments[1].start_ms, 2_000);
        assert_eq!(segments[1].end_ms, 5_000);
    }

    #[test]
    fn approximate_segments_keep_short_audio_ranges_valid() {
        let segments =
            build_approximate_segments("第一句。第二句。第三句。第四句。第五句。", 1_000);

        assert_eq!(segments.first().map(|segment| segment.start_ms), Some(0));
        assert_eq!(segments.last().map(|segment| segment.end_ms), Some(1_000));
        assert!(segments
            .iter()
            .all(|segment| segment.end_ms > segment.start_ms));
    }

    #[test]
    fn approximate_segments_merge_when_audio_is_too_short_for_unit_count() {
        let segments = build_approximate_segments("第一句。第二句。第三句。第四句。第五句。", 3);

        assert_eq!(segments.len(), 3);
        assert_eq!(segments.first().map(|segment| segment.start_ms), Some(0));
        assert_eq!(segments.last().map(|segment| segment.end_ms), Some(3));
        assert!(segments
            .iter()
            .all(|segment| segment.end_ms > segment.start_ms));
    }

    #[test]
    fn groups_forced_alignment_units_into_readable_subtitle_cues() {
        let aligned = vec![
            AlignedUnit {
                text: "第".into(),
                start_ms: 80,
                end_ms: 160,
            },
            AlignedUnit {
                text: "一".into(),
                start_ms: 160,
                end_ms: 240,
            },
            AlignedUnit {
                text: "句".into(),
                start_ms: 240,
                end_ms: 400,
            },
            AlignedUnit {
                text: "第".into(),
                start_ms: 560,
                end_ms: 640,
            },
            AlignedUnit {
                text: "二".into(),
                start_ms: 640,
                end_ms: 720,
            },
            AlignedUnit {
                text: "句".into(),
                start_ms: 720,
                end_ms: 880,
            },
        ];

        let segments = build_aligned_segments_with_offset(
            "第一句，第二句。",
            &aligned,
            "Chinese",
            &OutputConverter::new(Some("Chinese"), "").unwrap(),
            1_000,
            1_000,
            true,
        )
        .unwrap()
        .unwrap();

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].text, "第一句，");
        assert_eq!(segments[0].start_ms, 1_080);
        assert_eq!(segments[0].end_ms, 1_400);
        assert_eq!(segments[1].text, "第二句。");
        assert_eq!(segments[1].start_ms, 1_560);
        assert_eq!(segments[1].end_ms, 1_880);
    }

    #[test]
    fn forced_alignment_uses_one_cue_when_segmentation_is_disabled() {
        let text = "第一句，第二句。";
        let aligned = tokenize_alignment_units(text, "Chinese")
            .into_iter()
            .enumerate()
            .map(|(index, unit)| AlignedUnit {
                text: unit,
                start_ms: index as u64 * 100,
                end_ms: index as u64 * 100 + 80,
            })
            .collect::<Vec<_>>();

        let segments = build_aligned_segments_with_offset(
            text,
            &aligned,
            "Chinese",
            &OutputConverter::new(Some("Chinese"), "").unwrap(),
            1_000,
            1_000,
            false,
        )
        .unwrap()
        .unwrap();

        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].text, text);
        assert_eq!(segments[0].start_ms, 1_000);
        assert_eq!(segments[0].end_ms, 1_580);
    }

    #[test]
    fn maps_only_officially_supported_forced_alignment_languages() {
        assert_eq!(
            alignment_language(Some("Chinese"), "forced"),
            Some("Chinese")
        );
        assert_eq!(
            alignment_language(Some("Cantonese (Hong Kong accent)"), "forced"),
            Some("Cantonese")
        );
        assert_eq!(alignment_language(None, "English"), Some("English"));
        assert_eq!(alignment_language(Some("Arabic"), "forced"), None);
    }

    #[test]
    fn resolves_auto_detected_language_before_transcript_prefix() {
        assert_eq!(
            parse_auto_asr_language("language ChineseAI幫你股票賺錢"),
            Some("Chinese")
        );
        assert_eq!(
            parse_auto_asr_language("language Cantonese (Hong Kong accent)<asr_text>今日天氣很好"),
            Some("Cantonese (Hong Kong accent)")
        );
    }

    #[test]
    fn loads_forced_aligner_only_for_supported_srt_languages() {
        let options = |language: &str, write_srt: bool| TranscribeOptions {
            model_id: "qwen3-asr-0.6b".into(),
            language: Some(language.into()),
            context: String::new(),
            write_txt: false,
            write_srt,
            write_json: false,
            segment_by_punctuation: true,
            auto_skip_non_speech: true,
            asr_precision: AsrPrecision::Full,
            diarize_speakers: false,
            speaker_label: "Speaker".into(),
            asr_batch_size_override: None,
            output_dir: None,
        };

        assert!(should_use_forced_aligner(&options("auto", true)));
        assert!(should_use_forced_aligner(&options("Chinese", true)));
        assert!(!should_use_forced_aligner(&options("Arabic", true)));
        assert!(!should_use_forced_aligner(&options("Chinese", false)));

        let json_options = |language: &str| TranscribeOptions {
            model_id: "qwen3-asr-0.6b".into(),
            language: Some(language.into()),
            context: String::new(),
            write_txt: false,
            write_srt: false,
            write_json: true,
            segment_by_punctuation: true,
            auto_skip_non_speech: true,
            asr_precision: AsrPrecision::Full,
            diarize_speakers: false,
            speaker_label: "Speaker".into(),
            asr_batch_size_override: None,
            output_dir: None,
        };

        assert!(should_use_forced_aligner(&json_options("auto")));
        assert!(should_use_forced_aligner(&json_options("English")));
        assert!(!should_use_forced_aligner(&json_options("Arabic")));
    }

    #[test]
    fn serializes_json_payload_with_word_timestamps() {
        let timings = TranscriptionTimings::default();
        let segments = vec![TranscriptSegment {
            start_ms: 0,
            end_ms: 500,
            text: "AI".into(),
            speaker: None,
        }];
        let words = vec![TranscriptWord {
            start_ms: 100,
            end_ms: 400,
            text: "AI".into(),
        }];
        let payload = TranscriptJsonPayload {
            schema_version: 1,
            audio_path: "recording.wav",
            detected_language: Some("English"),
            language_source: "detected",
            text: "AI",
            segments: &segments,
            words: &words,
            alignment_status: "forced",
            alignment_coverage: 1.0,
            duration_ms: 500,
            timings: &timings,
        };

        let value = serde_json::to_value(payload).unwrap();
        assert_eq!(value["schemaVersion"], 1);
        assert_eq!(value["detectedLanguage"], "English");
        assert_eq!(value["languageSource"], "detected");
        assert_eq!(value["alignmentStatus"], "forced");
        assert_eq!(value["alignmentCoverage"], 1.0);
        assert_eq!(value["words"][0]["startMs"], 100);
        assert_eq!(value["words"][0]["endMs"], 400);
    }

    #[test]
    fn chooses_the_first_language_when_counts_tie() {
        let languages = vec!["English".into(), "Chinese".into()];
        assert_eq!(most_common_language(&languages).as_deref(), Some("English"));
    }

    #[test]
    fn chooses_the_language_mode_for_auto_detection() {
        let languages = vec!["English".into(), "Chinese".into(), "Chinese".into()];
        assert_eq!(most_common_language(&languages).as_deref(), Some("Chinese"));
    }

    #[test]
    fn uses_a_stable_suffix_for_existing_output_stems() {
        let first = stable_path_suffix("/recordings/a.wav");
        assert_eq!(first, stable_path_suffix("/recordings/a.wav"));
        assert_ne!(first, stable_path_suffix("/recordings/b.wav"));
    }

    #[test]
    fn resolves_a_shared_suffix_when_output_stem_collides() {
        let directory =
            std::env::temp_dir().join(format!("qwenasr-output-stem-test-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("same.json"), "existing").unwrap();
        let hashed_stem = format!("same-{}", stable_path_suffix("/recordings/same.wav"));
        fs::write(directory.join(format!("{hashed_stem}.json")), "existing").unwrap();
        let options = TranscribeOptions {
            model_id: "qwen3-asr-0.6b".into(),
            language: Some("auto".into()),
            context: String::new(),
            write_txt: true,
            write_srt: true,
            write_json: true,
            segment_by_punctuation: true,
            auto_skip_non_speech: true,
            asr_precision: AsrPrecision::Full,
            diarize_speakers: false,
            speaker_label: "Speaker".into(),
            asr_batch_size_override: None,
            output_dir: Some(directory.to_string_lossy().into_owned()),
        };

        let stem = resolve_output_stem("/recordings/same.wav", &options).unwrap();
        assert_eq!(stem, format!("{hashed_stem}-2"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn cancellation_control_targets_only_the_registered_task() {
        let control = TranscriptionControl::default();
        let first = control.register("first").unwrap();
        let second = control.register("second").unwrap();

        assert!(control.cancel("first"));
        assert!(first.load(Ordering::Acquire));
        assert!(!second.load(Ordering::Acquire));
        assert!(!control.cancel("missing"));

        control.remove("first");
        assert!(!control.cancel("first"));
    }

    #[test]
    fn cancellation_control_rejects_duplicate_task_ids() {
        let control = TranscriptionControl::default();
        control.register("same-task").unwrap();

        assert!(control.register("same-task").is_err());
    }
}

fn write_srt(
    audio_path: &str,
    options: &TranscribeOptions,
    output_stem: &str,
    segments: &[TranscriptSegment],
) -> AppResult<String> {
    let path = output_path(audio_path, options, output_stem, "srt")?;
    fs::write(&path, srt::render(segments, &options.speaker_label))?;
    Ok(path.to_string_lossy().to_string())
}

fn write_txt(
    audio_path: &str,
    options: &TranscribeOptions,
    output_stem: &str,
    text: &str,
) -> AppResult<String> {
    let path = output_path(audio_path, options, output_stem, "txt")?;
    fs::write(&path, text)?;
    Ok(path.to_string_lossy().to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptJsonPayload<'a> {
    schema_version: u32,
    audio_path: &'a str,
    detected_language: Option<&'a str>,
    language_source: &'a str,
    text: &'a str,
    segments: &'a [TranscriptSegment],
    words: &'a [TranscriptWord],
    alignment_status: &'a str,
    alignment_coverage: f64,
    duration_ms: u128,
    timings: &'a TranscriptionTimings,
}

fn write_json(
    audio_path: &str,
    options: &TranscribeOptions,
    output_stem: &str,
    detected_language: Option<&str>,
    language_source: &str,
    alignment_status: &str,
    alignment_coverage: f64,
    text: &str,
    segments: &[TranscriptSegment],
    words: &[TranscriptWord],
    duration_ms: u128,
    timings: &TranscriptionTimings,
) -> AppResult<String> {
    let path = output_path(audio_path, options, output_stem, "json")?;
    rewrite_json_payload(
        &path,
        audio_path,
        detected_language,
        language_source,
        alignment_status,
        alignment_coverage,
        text,
        segments,
        words,
        duration_ms,
        timings,
    )?;
    Ok(path.to_string_lossy().to_string())
}

fn rewrite_json_payload(
    path: &Path,
    audio_path: &str,
    detected_language: Option<&str>,
    language_source: &str,
    alignment_status: &str,
    alignment_coverage: f64,
    text: &str,
    segments: &[TranscriptSegment],
    words: &[TranscriptWord],
    duration_ms: u128,
    timings: &TranscriptionTimings,
) -> AppResult<()> {
    let payload = TranscriptJsonPayload {
        schema_version: 1,
        audio_path,
        detected_language,
        language_source,
        text,
        segments,
        words,
        alignment_status,
        alignment_coverage,
        duration_ms,
        timings,
    };
    let json = serde_json::to_string_pretty(&payload)
        .map_err(|error| AppError::Io(format!("Could not serialize JSON transcript: {error}")))?;
    fs::write(&path, format!("{json}\n"))?;
    Ok(())
}

fn resolve_output_stem(audio_path: &str, options: &TranscribeOptions) -> AppResult<String> {
    let audio = Path::new(audio_path);
    let stem = audio
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("transcript");
    let directory = output_directory(audio_path, options)?;
    let extensions = ["txt", "srt", "json"];
    let collides = extensions
        .iter()
        .any(|extension| directory.join(format!("{stem}.{extension}")).exists());
    if !collides {
        return Ok(stem.to_string());
    }

    let suffix = stable_path_suffix(audio_path);
    let hashed_stem = format!("{stem}-{suffix}");
    if !output_stem_exists(&directory, &hashed_stem) {
        return Ok(hashed_stem);
    }

    for counter in 2u32.. {
        let candidate = format!("{hashed_stem}-{counter}");
        if !output_stem_exists(&directory, &candidate) {
            return Ok(candidate);
        }
    }

    unreachable!("output suffix counter overflowed")
}

fn output_stem_exists(directory: &Path, stem: &str) -> bool {
    ["txt", "srt", "json"]
        .iter()
        .any(|extension| directory.join(format!("{stem}.{extension}")).exists())
}

fn stable_path_suffix(audio_path: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in audio_path.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn output_path(
    audio_path: &str,
    options: &TranscribeOptions,
    output_stem: &str,
    extension: &str,
) -> AppResult<PathBuf> {
    let directory = output_directory(audio_path, options)?;
    fs::create_dir_all(&directory)?;
    Ok(directory.join(format!("{output_stem}.{extension}")))
}

fn output_directory(audio_path: &str, options: &TranscribeOptions) -> AppResult<PathBuf> {
    let audio = Path::new(audio_path);
    options
        .output_dir
        .as_deref()
        .map(PathBuf::from)
        .or_else(|| audio.parent().map(Path::to_path_buf))
        .ok_or_else(|| AppError::Io("Could not resolve output directory.".into()))
}
