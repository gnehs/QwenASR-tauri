use std::env;

use qwenasr_tauri_lib::benchmark::{benchmark_transcribe_file, AsrPrecision, TranscribeOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let Some(audio_path) = args.first() else {
        return Err("Usage: pipeline_bench <audio_path> [model_id] [language|auto] [--no-stream] [--no-srt] [--no-skip] [--int8|--int4] [--batch N]".into());
    };
    let batch_flag = args.iter().position(|arg| arg == "--batch");
    let asr_batch_size_override = batch_flag
        .map(|index| {
            args.get(index + 1)
                .ok_or("--batch needs a value")?
                .parse::<usize>()
                .map_err(|error| format!("--batch: {error}"))
        })
        .transpose()?;
    let positional = args
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(index, arg)| {
            !arg.starts_with("--") && batch_flag.map(|flag| flag + 1) != Some(*index)
        })
        .map(|(_, arg)| arg)
        .collect::<Vec<_>>();
    let model_id = positional
        .first()
        .map(|value| value.to_string())
        .unwrap_or_else(|| "qwen3-asr-1.7b".to_string());
    let language = positional
        .get(1)
        .map(|value| value.to_string())
        .filter(|value| value != "auto");
    let stream = !args.iter().any(|arg| arg == "--no-stream");
    let write_srt = !args.iter().any(|arg| arg == "--no-srt");
    let output_dir = env::temp_dir().join("qwenasr-pipeline-bench");
    std::fs::create_dir_all(&output_dir)?;

    let options = TranscribeOptions {
        model_id,
        language,
        context: String::new(),
        write_txt: false,
        write_srt,
        write_json: false,
        segment_by_punctuation: true,
        auto_skip_non_speech: !args.iter().any(|arg| arg == "--no-skip"),
        asr_precision: if args.iter().any(|arg| arg == "--int4") {
            AsrPrecision::Int4
        } else if args.iter().any(|arg| arg == "--int8") {
            AsrPrecision::Int8
        } else {
            AsrPrecision::Full
        },
        diarize_speakers: args.iter().any(|arg| arg == "--diarize"),
        speaker_label: "Speaker".into(),
        output_dir: Some(output_dir.to_string_lossy().into_owned()),
        asr_batch_size_override,
    };
    let result = benchmark_transcribe_file(audio_path, options, stream)?;
    eprintln!("asr batch size: {}", result.timings.asr_batch_size);
    let timings = serde_json::to_value(&result.timings)?;
    println!("{}", serde_json::to_string_pretty(&timings)?);
    println!(
        "alignment: {} ({:.3})",
        result.alignment_status, result.alignment_coverage
    );
    println!("segments: {}", result.segments.len());
    println!("chars: {}", result.text.chars().count());
    if let Some(path) = result.srt_path {
        println!("srt: {path}");
    }
    let text_path = output_dir.join("last-text.txt");
    std::fs::write(&text_path, &result.text)?;
    println!("text: {}", text_path.display());
    Ok(())
}
