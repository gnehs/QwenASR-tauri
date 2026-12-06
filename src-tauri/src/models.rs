use serde::{Deserialize, Serialize};

pub const FORCED_ALIGNER_MODEL_ID: &str = "qwen3-forced-aligner-0.6b";
pub const SPEAKER_DIARIZATION_MODEL_ID: &str = "nemotron-3-diarization";

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelRole {
    Transcription,
    ForcedAlignment,
    SpeakerDiarization,
}

#[derive(Clone, Copy)]
pub struct KnownModel {
    pub id: &'static str,
    pub title: &'static str,
    pub repo: &'static str,
    pub files: &'static [&'static str],
    pub description: &'static str,
    pub size_hint: &'static str,
    pub recommended: bool,
    pub role: ModelRole,
}

pub const KNOWN_MODELS: &[KnownModel] = &[
    KnownModel {
        id: "qwen3-asr-0.6b",
        title: "Qwen3-ASR 0.6B",
        repo: "Qwen/Qwen3-ASR-0.6B",
        files: &[
            "config.json",
            "model.safetensors",
            "vocab.json",
            "merges.txt",
            "tokenizer.json",
        ],
        description: "快速、適合大多數單次與批次轉錄工作。",
        size_hint: "~1.9 GB",
        recommended: false,
        role: ModelRole::Transcription,
    },
    KnownModel {
        id: "qwen3-asr-0.6b-ja-anime-galgame",
        title: "Qwen3-ASR 0.6B JA Anime/Galgame",
        repo: "jaykwok/Qwen3-ASR-0.6B-JA-Anime-Galgame",
        files: &[
            "config.json",
            "model.safetensors",
            "vocab.json",
            "merges.txt",
            "tokenizer.json",
        ],
        description: "針對日本動畫、Galgame 與視覺小說語音微調，適合日語角色對白轉錄。",
        size_hint: "~1.6 GB",
        recommended: false,
        role: ModelRole::Transcription,
    },
    KnownModel {
        id: "qwen3-asr-1.7b",
        title: "Qwen3-ASR 1.7B",
        repo: "Qwen/Qwen3-ASR-1.7B",
        files: &[
            "config.json",
            "model.safetensors.index.json",
            "model-00001-of-00002.safetensors",
            "model-00002-of-00002.safetensors",
            "vocab.json",
            "merges.txt",
            "tokenizer.json",
        ],
        description: "較高準確度，適合重要錄音或較複雜的聲學環境。",
        size_hint: "~4.7 GB",
        recommended: true,
        role: ModelRole::Transcription,
    },
    KnownModel {
        id: "qwen3-asr-1.7b-ja-anime-galgame",
        title: "Qwen3-ASR 1.7B JA Anime/Galgame",
        repo: "jaykwok/Qwen3-ASR-1.7B-JA-Anime-Galgame",
        files: &[
            "config.json",
            "model.safetensors",
            "vocab.json",
            "merges.txt",
            "tokenizer.json",
        ],
        description: "針對日本動畫、Galgame 與視覺小說語音微調，適合需要較高準確度的日語角色對白。",
        size_hint: "~4.1 GB",
        recommended: false,
        role: ModelRole::Transcription,
    },
    KnownModel {
        id: FORCED_ALIGNER_MODEL_ID,
        title: "Qwen3 ForcedAligner 0.6B",
        repo: "Qwen/Qwen3-ForcedAligner-0.6B",
        files: &[
            "config.json",
            "model.safetensors",
            "vocab.json",
            "merges.txt",
            "tokenizer.json",
        ],
        description: "對齊音訊與逐字稿，產生精準的字詞級字幕時間戳。",
        size_hint: "~1.8 GB",
        recommended: false,
        role: ModelRole::ForcedAlignment,
    },
    KnownModel {
        id: SPEAKER_DIARIZATION_MODEL_ID,
        title: "Nemotron 3 Diarization",
        repo: "aufklarer/Nemotron-3-Diarization-100M-CoreML-INT8",
        files: &[
            "config.json",
            "learnable_silence.f32",
            "Nemotron3PreEncoder.mlmodelc/coremldata.bin",
            "Nemotron3PreEncoder.mlmodelc/analytics/coremldata.bin",
            "Nemotron3PreEncoder.mlmodelc/metadata.json",
            "Nemotron3PreEncoder.mlmodelc/model.mil",
            "Nemotron3PreEncoder.mlmodelc/weights/weight.bin",
            "Nemotron3Head.mlmodelc/coremldata.bin",
            "Nemotron3Head.mlmodelc/analytics/coremldata.bin",
            "Nemotron3Head.mlmodelc/metadata.json",
            "Nemotron3Head.mlmodelc/model.mil",
            "Nemotron3Head.mlmodelc/weights/weight.bin",
        ],
        description: "辨識最多 8 位說話者，在逐字稿與字幕標示誰在說話。",
        size_hint: "~103 MB",
        recommended: false,
        role: ModelRole::SpeakerDiarization,
    },
];

pub fn find_known_model(id: &str) -> Option<KnownModel> {
    let normalized = id.to_lowercase();
    KNOWN_MODELS
        .iter()
        .copied()
        .find(|model| model.id == normalized)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    pub id: String,
    pub title: String,
    pub repo: String,
    pub description: String,
    pub size_hint: String,
    pub recommended: bool,
    pub role: ModelRole,
    pub installed: bool,
    pub path: String,
    pub files: Vec<String>,
    pub missing_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub model_id: String,
    pub state: String,
    pub current_file: Option<String>,
    pub file_index: usize,
    pub total_files: usize,
    pub file_bytes_completed: u64,
    pub file_total_bytes: u64,
    pub speed_bytes_per_sec: f64,
    pub percent: f64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegStatus {
    pub available: bool,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AsrPrecision {
    #[default]
    Full,
    Int8,
    Int4,
}

impl AsrPrecision {
    pub fn quantization_bits(self) -> Option<i32> {
        match self {
            Self::Full => None,
            Self::Int8 => Some(8),
            Self::Int4 => Some(4),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeOptions {
    pub model_id: String,
    pub language: Option<String>,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub write_txt: bool,
    pub write_srt: bool,
    #[serde(default)]
    pub write_json: bool,
    #[serde(default = "default_true")]
    pub segment_by_punctuation: bool,
    #[serde(default = "default_true")]
    pub auto_skip_non_speech: bool,
    #[serde(default)]
    pub asr_precision: AsrPrecision,
    /// Labels each segment with who spoke it, using the diarization model.
    #[serde(default)]
    pub diarize_speakers: bool,
    /// Localized word for "Speaker" in TXT and SRT labels, e.g. "說話者".
    #[serde(default = "default_speaker_label")]
    pub speaker_label: String,
    pub output_dir: Option<String>,
    /// Benchmark-only: forces how many VAD chunks decode together. The app
    /// always leaves it unset and sizes batches from system memory.
    #[serde(skip)]
    pub asr_batch_size_override: Option<usize>,
}

fn default_true() -> bool {
    true
}

fn default_speaker_label() -> String {
    "Speaker".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeFileRequest {
    pub task_id: String,
    pub audio_path: String,
    pub options: TranscribeOptions,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeBatchRequest {
    pub audio_paths: Vec<String>,
    pub options: TranscribeOptions,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// One-based speaker number, numbered by first appearance; set only
    /// when speaker diarization ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptWord {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionTimings {
    pub audio_prepare_ms: u128,
    pub vad_ms: u128,
    pub asr_ms: u128,
    pub asr_mel_ms: u128,
    pub asr_encoder_ms: u128,
    pub asr_prompt_ms: u128,
    pub asr_prefill_ms: u128,
    pub asr_decode_ms: u128,
    pub asr_postprocess_ms: u128,
    pub alignment_ms: u128,
    pub diarization_ms: u128,
    /// Time spent waiting for diarization after ASR finished; it runs
    /// alongside ASR, so this is all it adds to the total.
    pub diarization_wait_ms: u128,
    pub finalize_ms: u128,
    pub asr_chunk_count: usize,
    pub asr_batch_size: usize,
    pub asr_generated_tokens: usize,
    pub total_ms: u128,
}

impl Default for TranscriptionTimings {
    fn default() -> Self {
        Self {
            audio_prepare_ms: 0,
            vad_ms: 0,
            asr_ms: 0,
            asr_mel_ms: 0,
            asr_encoder_ms: 0,
            asr_prompt_ms: 0,
            asr_prefill_ms: 0,
            asr_decode_ms: 0,
            asr_postprocess_ms: 0,
            alignment_ms: 0,
            diarization_ms: 0,
            diarization_wait_ms: 0,
            finalize_ms: 0,
            asr_chunk_count: 0,
            asr_batch_size: 0,
            asr_generated_tokens: 0,
            total_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionResult {
    pub audio_path: String,
    pub detected_language: Option<String>,
    pub language_source: String,
    pub text: String,
    pub segments: Vec<TranscriptSegment>,
    pub words: Vec<TranscriptWord>,
    pub alignment_status: String,
    pub alignment_coverage: f64,
    pub txt_path: Option<String>,
    pub srt_path: Option<String>,
    pub json_path: Option<String>,
    pub duration_ms: u128,
    pub timings: TranscriptionTimings,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionProgress {
    pub state: String,
    pub phase: String,
    pub message: String,
    pub audio_path: Option<String>,
    pub current_file: Option<String>,
    pub file_index: usize,
    pub total_files: usize,
    pub percent: f64,
    pub elapsed_ms: u128,
    pub eta_ms: Option<u128>,
    pub chunk_index: Option<usize>,
    pub total_chunks: Option<usize>,
    pub chunk_start_ms: Option<u64>,
    pub chunk_end_ms: Option<u64>,
    pub processed_audio_ms: Option<u64>,
    pub total_speech_ms: Option<u64>,
    pub skipped_silence_ms: Option<u64>,
    pub partial_segments_start: Option<usize>,
    pub partial_segments: Option<Vec<TranscriptSegment>>,
    pub timings: Option<TranscriptionTimings>,
}

#[cfg(test)]
mod tests {
    use super::{find_known_model, AsrPrecision, ModelRole, TranscribeOptions};

    #[test]
    fn defaults_punctuation_segmentation_for_older_requests() {
        let options: TranscribeOptions = serde_json::from_str(
            r#"{"modelId":"qwen3-asr-0.6b","language":"auto","writeSrt":true,"outputDir":null}"#,
        )
        .unwrap();

        assert!(options.segment_by_punctuation);
        assert!(options.auto_skip_non_speech);
        assert_eq!(options.asr_precision, AsrPrecision::Full);
        assert!(options.context.is_empty());
        assert!(!options.write_txt);
        assert!(!options.write_json);
    }

    #[test]
    fn deserializes_int8_asr_precision() {
        let options: TranscribeOptions = serde_json::from_str(
            r#"{"modelId":"qwen3-asr-0.6b","language":"auto","writeSrt":true,"asrPrecision":"int8","outputDir":null}"#,
        )
        .unwrap();

        assert_eq!(options.asr_precision, AsrPrecision::Int8);
        assert_eq!(options.asr_precision.quantization_bits(), Some(8));
    }

    #[test]
    fn deserializes_int4_asr_precision() {
        let options: TranscribeOptions = serde_json::from_str(
            r#"{"modelId":"qwen3-asr-1.7b","language":"auto","writeSrt":true,"asrPrecision":"int4","outputDir":null}"#,
        )
        .unwrap();

        assert_eq!(options.asr_precision, AsrPrecision::Int4);
        assert_eq!(options.asr_precision.quantization_bits(), Some(4));
    }

    #[test]
    fn marks_only_the_1_7b_model_as_recommended() {
        assert!(find_known_model("qwen3-asr-1.7b").unwrap().recommended);
        assert!(!find_known_model("qwen3-asr-0.6b").unwrap().recommended);
    }

    #[test]
    fn deserializes_recognition_context() {
        let options: TranscribeOptions = serde_json::from_str(
            r#"{"modelId":"qwen3-asr-0.6b","language":"Chinese","context":"QwenASR、Tauri","writeSrt":false,"segmentByPunctuation":true,"autoSkipNonSpeech":false,"outputDir":null}"#,
        )
        .unwrap();

        assert_eq!(options.context, "QwenASR、Tauri");
        assert!(!options.auto_skip_non_speech);
    }

    #[test]
    fn includes_japanese_anime_galgame_models_for_transcription() {
        for model_id in [
            "qwen3-asr-0.6b-ja-anime-galgame",
            "qwen3-asr-1.7b-ja-anime-galgame",
        ] {
            let model = find_known_model(model_id).unwrap();

            assert!(matches!(model.role, ModelRole::Transcription));
            assert_eq!(
                model.files,
                [
                    "config.json",
                    "model.safetensors",
                    "vocab.json",
                    "merges.txt",
                    "tokenizer.json"
                ]
            );
            assert!(!model.files.iter().any(|file| {
                matches!(
                    *file,
                    "optimizer.pt" | "scheduler.pt" | "rng_state.pth" | "training_args.bin"
                )
            }));
        }
    }
}
