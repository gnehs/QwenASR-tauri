use std::{env, path::PathBuf, time::Instant};

use qwen3_asr::{
    audio,
    backend::mlx::memory,
    inference::{AsrInference, ContinuousEvent, InferenceTimings, StreamingControl},
    tensor::Device,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const SAMPLE_RATE: u32 = 16000;
const CHUNK_SECONDS: usize = 30;
const USAGE: &str = "Usage: batch_bench <audio_path> <model_dir> [--bits 8|4] [--batch N[,N...]] \
[--language Chinese] [--chunks K] [--repeat R] [--sort-oracle] [--no-seq]";

struct Args {
    audio_path: String,
    model_dir: PathBuf,
    bits: Option<i32>,
    batches: Vec<usize>,
    language: String,
    max_chunks: Option<usize>,
    repeat: usize,
    sort_oracle: bool,
    sequential: bool,
}

fn parse_args() -> Result<Args> {
    let raw = env::args().skip(1).collect::<Vec<_>>();
    let mut positional = Vec::new();
    let mut args = Args {
        audio_path: String::new(),
        model_dir: PathBuf::new(),
        bits: None,
        batches: vec![4],
        language: "Chinese".to_string(),
        max_chunks: None,
        repeat: 1,
        sort_oracle: false,
        sequential: true,
    };
    let mut iter = raw.into_iter();
    while let Some(arg) = iter.next() {
        let mut value = || {
            iter.next()
                .ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))
        };
        match arg.as_str() {
            "--bits" => args.bits = Some(value()?.parse()?),
            "--batch" => {
                args.batches = value()?
                    .split(',')
                    .map(str::parse)
                    .collect::<std::result::Result<_, _>>()?
            }
            "--language" => args.language = value()?,
            "--chunks" => args.max_chunks = Some(value()?.parse()?),
            "--repeat" => args.repeat = value()?.parse()?,
            "--sort-oracle" => args.sort_oracle = true,
            "--no-seq" => args.sequential = false,
            _ if arg.starts_with("--") => return Err(format!("unknown flag {arg}\n{USAGE}").into()),
            _ => positional.push(arg),
        }
    }
    let [audio_path, model_dir] = positional.as_slice() else {
        return Err(USAGE.into());
    };
    args.audio_path = audio_path.clone();
    args.model_dir = PathBuf::from(model_dir);
    Ok(args)
}

/// One mode's run over every chunk. Texts and token counts are in chunk order.
struct Run {
    label: String,
    texts: Vec<String>,
    tokens: Vec<usize>,
    encoder_ms: u128,
    prefill_ms: u128,
    decode_ms: u128,
    wall_ms: u128,
    decode_steps: usize,
    slot_steps: usize,
    peak_bytes: usize,
}

impl Run {
    fn new(label: String) -> Self {
        Run {
            label,
            texts: Vec::new(),
            tokens: Vec::new(),
            encoder_ms: 0,
            prefill_ms: 0,
            decode_ms: 0,
            wall_ms: 0,
            decode_steps: 0,
            slot_steps: 0,
            peak_bytes: 0,
        }
    }

    fn print(&self) {
        let useful: usize = self.tokens.iter().sum();
        let waste = self.slot_steps.saturating_sub(useful);
        println!(
            "RESULT {:<14} encoder={:>6}ms prefill={:>6}ms decode={:>7}ms wall={:>7}ms \
             tokens={:>5} steps={:>5} ms/step={:>6.2} tok/s={:>7.1} waste={:>5.1}% peak={:>6.2}GB",
            self.label,
            self.encoder_ms,
            self.prefill_ms,
            self.decode_ms,
            self.wall_ms,
            useful,
            self.decode_steps,
            self.decode_ms as f64 / self.decode_steps.max(1) as f64,
            useful as f64 / (self.decode_ms as f64 / 1000.0),
            100.0 * waste as f64 / useful.max(1) as f64,
            self.peak_bytes as f64 / 1e9,
        );
    }
}

fn encoder_ms(t: &InferenceTimings) -> u128 {
    t.mel_ms + t.audio_encoder_ms + t.prompt_ms
}

fn run_sequential(asr: &AsrInference, chunks: &[&[f32]], language: &str) -> Result<Run> {
    memory::reset_peak().map_err(|s| format!("reset_peak failed: {s}"))?;
    let started = Instant::now();
    let mut run = Run::new("sequential".to_string());
    for chunk in chunks {
        let result = asr.transcribe_samples_with_context(chunk, "", Some(language))?;
        run.encoder_ms += encoder_ms(&result.timings);
        run.prefill_ms += result.timings.prefill_ms;
        run.decode_ms += result.timings.decode_ms;
        run.decode_steps += result.timings.generated_tokens;
        run.slot_steps += result.timings.generated_tokens;
        run.tokens.push(result.timings.generated_tokens);
        run.texts.push(result.text);
    }
    run.wall_ms = started.elapsed().as_millis();
    run.peak_bytes = memory::stats()
        .map_err(|s| format!("stats failed: {s}"))?
        .peak;
    Ok(run)
}

/// Decodes chunks in `order` with `batch` continuous-batching slots and
/// reports results in chunk order.
fn run_batched(
    asr: &AsrInference,
    chunks: &[&[f32]],
    order: &[usize],
    batch: usize,
    language: &str,
    label: String,
) -> Result<Run> {
    memory::reset_peak().map_err(|s| format!("reset_peak failed: {s}"))?;
    let started = Instant::now();
    let mut texts = vec![String::new(); chunks.len()];
    let mut tokens = vec![0; chunks.len()];
    let mut steps = 0;
    let mut run = Run::new(label);
    let timings = asr.transcribe_samples_continuous(
        order.len(),
        batch,
        |position| chunks[order[position]].to_vec(),
        "",
        Some(language),
        |event| {
            match event {
                ContinuousEvent::Progress { .. } => steps += 1,
                ContinuousEvent::Finished { index, result } => {
                    let result = result.transcription;
                    tokens[order[index]] = result.timings.generated_tokens;
                    texts[order[index]] = result.text;
                }
            }
            StreamingControl::Continue
        },
    )?;
    run.decode_steps = steps;
    run.slot_steps = steps * batch;
    run.prefill_ms = timings.prefill_ms;
    run.decode_ms = timings.decode_ms;
    run.encoder_ms = encoder_ms(&timings);
    run.wall_ms = started.elapsed().as_millis();
    run.peak_bytes = memory::stats()
        .map_err(|s| format!("stats failed: {s}"))?
        .peak;
    run.texts = texts;
    run.tokens = tokens;
    Ok(run)
}

fn char_edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let substitute = previous[j] + usize::from(ca != cb);
            current[j + 1] = substitute.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        previous = current;
    }
    previous[b.len()]
}

fn compare(reference: &Run, candidate: &Run) {
    let mut matches = 0;
    let mut total_edits = 0;
    let mut total_chars = 0;
    for (index, (expected, actual)) in reference.texts.iter().zip(&candidate.texts).enumerate() {
        total_chars += expected.chars().count();
        if expected == actual {
            matches += 1;
            continue;
        }
        let edits = char_edit_distance(expected, actual);
        total_edits += edits;
        println!(
            "DIFF {} chunk={index} edits={edits} tokens={}->{}\n  seq:   {expected}\n  batch: {actual}",
            candidate.label, reference.tokens[index], candidate.tokens[index]
        );
    }
    println!(
        "MATCH {} exact={matches}/{} char_edits={total_edits}/{total_chars} ({:.3}%)",
        candidate.label,
        reference.texts.len(),
        100.0 * total_edits as f64 / total_chars.max(1) as f64
    );
}

fn main() -> Result<()> {
    let args = parse_args()?;
    qwen3_asr::backend::mlx::stream::init_mlx(true);

    let samples = audio::load_audio(&args.audio_path, SAMPLE_RATE)?;
    let chunk_len = SAMPLE_RATE as usize * CHUNK_SECONDS;
    let mut chunks: Vec<&[f32]> = samples.chunks(chunk_len).collect();
    if let Some(limit) = args.max_chunks {
        chunks.truncate(limit);
    }
    println!(
        "audio={:.1}s chunks={} bits={:?} batches={:?}",
        samples.len() as f64 / SAMPLE_RATE as f64,
        chunks.len(),
        args.bits,
        args.batches
    );

    let asr = AsrInference::load(&args.model_dir, Device::Gpu(0), args.bits)?;
    let weights = memory::stats().map_err(|s| format!("stats failed: {s}"))?;
    println!("loaded active={:.2}GB", weights.active as f64 / 1e9);

    // Compile kernels for both paths before anything is timed.
    asr.transcribe_samples_with_context(chunks[0], "", Some(&args.language))?;
    asr.transcribe_samples_continuous(
        2.min(chunks.len()),
        2,
        |index| chunks[index].to_vec(),
        "",
        Some(&args.language),
        |_| StreamingControl::Continue,
    )?;

    let in_order: Vec<usize> = (0..chunks.len()).collect();
    let mut reference: Option<Run> = None;
    for round in 0..args.repeat {
        println!("ROUND {round}");
        if args.sequential {
            let run = run_sequential(&asr, &chunks, &args.language)?;
            run.print();
            reference.get_or_insert(run);
        }
        for &batch in &args.batches {
            let run = run_batched(
                &asr,
                &chunks,
                &in_order,
                batch,
                &args.language,
                format!("batch{batch}"),
            )?;
            run.print();
            if round == 0 {
                if let Some(reference) = &reference {
                    compare(reference, &run);
                }
            }
            if args.sort_oracle {
                let Some(reference) = &reference else {
                    return Err("--sort-oracle needs the sequential run".into());
                };
                let mut sorted = in_order.clone();
                sorted.sort_by_key(|&i| reference.tokens[i]);
                let run = run_batched(
                    &asr,
                    &chunks,
                    &sorted,
                    batch,
                    &args.language,
                    format!("batch{batch}-sorted"),
                )?;
                run.print();
                if round == 0 {
                    compare(reference, &run);
                }
            }
        }
    }
    if let Some(reference) = &reference {
        println!("TOKENS {:?}", reference.tokens);
    }
    Ok(())
}
