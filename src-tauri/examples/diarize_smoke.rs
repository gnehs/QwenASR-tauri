//! Prints RTTM speaker turns for a 16 kHz mono WAV:
//! `diarize_smoke <wav> <nemotron3 bundle dir>`.
use std::time::Instant;

use qwenasr_tauri_lib::benchmark::Diarizer;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [wav, dir] = args.as_slice() else {
        return Err("Usage: diarize_smoke <wav> <model dir>".into());
    };
    let mut reader = hound::WavReader::open(wav)?;
    let spec = reader.spec();
    if spec.sample_rate != 16_000 || spec.channels != 1 {
        return Err("expected 16 kHz mono".into());
    }
    let samples: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| s.map(|v| v as f32 / 32768.0))
        .collect::<Result<_, _>>()?;
    let started = Instant::now();
    let diarizer = Diarizer::load(dir.as_ref())?;
    let loaded = started.elapsed();
    let turns = diarizer.diarize(samples.len(), |r| Ok(samples[r].to_vec()), |_| Ok(()))?;
    let name = std::path::Path::new(wav)
        .file_stem()
        .unwrap()
        .to_string_lossy();
    for t in &turns {
        println!(
            "SPEAKER {name} 1 {:.3} {:.3} <NA> <NA> speaker_{} <NA> <NA>",
            t.start_ms as f64 / 1000.0,
            (t.end_ms - t.start_ms) as f64 / 1000.0,
            t.speaker
        );
    }
    eprintln!(
        "load {:.2}s, diarize {:.2}s, {} turns",
        loaded.as_secs_f64(),
        (started.elapsed() - loaded).as_secs_f64(),
        turns.len()
    );
    Ok(())
}
