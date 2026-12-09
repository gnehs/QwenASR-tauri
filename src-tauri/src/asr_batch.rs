use std::fs;
use std::path::Path;

use crate::models::AsrPrecision;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
// Measured peak on an M5 Pro with the 1.7B model: weights plus about 2 GB of
// fixed buffers plus about 160 MB per batched sequence.
const FIXED_BUFFER_BYTES: u64 = 5 * GIB / 2;
const PER_SEQUENCE_BYTES: u64 = 160 * MIB;
// MLX picks its matmul kernel by row count. Quantized decoders are slow from
// about B=5 to B=12 (qmv region); BF16 regresses at B=2 and peaks at B=16.
const QUANTIZED_BATCH_SIZES: &[usize] = &[32, 16, 1];
// On M5 GPUs, 1.7B int8 decodes 51 minutes of Mandarin (22 s chunks) in
// 10.2 s at B=48 versus 12.6 s at B=32; B=64 was no faster. English with
// 10 s chunks was unchanged. Not measured on GPUs without neural accelerators.
const NEURAL_ACCELERATOR_QUANTIZED_BATCH_SIZES: &[usize] = &[48, 32, 16, 1];
const FULL_BATCH_SIZES: &[usize] = &[16, 8, 1];

/// Chunks to decode together. Half of system memory is the budget because the
/// machine runs other apps. A file with fewer chunks than the chosen size runs
/// as one batch of all its chunks.
pub fn asr_batch_size(
    precision: AsrPrecision,
    weights_bytes: u64,
    total_memory_bytes: u64,
    neural_accelerators: bool,
    chunk_count: usize,
) -> usize {
    let budget = total_memory_bytes / 2;
    let capacity = budget
        .saturating_sub(weights_bytes)
        .saturating_sub(FIXED_BUFFER_BYTES)
        / PER_SEQUENCE_BYTES;
    let allowed = match precision {
        AsrPrecision::Full => FULL_BATCH_SIZES,
        AsrPrecision::Int8 | AsrPrecision::Int4 if neural_accelerators => {
            NEURAL_ACCELERATOR_QUANTIZED_BATCH_SIZES
        }
        AsrPrecision::Int8 | AsrPrecision::Int4 => QUANTIZED_BATCH_SIZES,
    };
    let batch_size = allowed
        .iter()
        .copied()
        .find(|&size| size as u64 <= capacity)
        .unwrap_or(1);
    batch_size.min(chunk_count).max(1)
}

/// Batch size for a model directory on this machine; 1 when either size is unknown.
pub fn asr_batch_size_for_model(
    model_dir: &Path,
    precision: AsrPrecision,
    chunk_count: usize,
) -> usize {
    let (Some(disk_bytes), Some(total_memory)) =
        (safetensors_bytes(model_dir), total_memory_bytes())
    else {
        return 1;
    };
    asr_batch_size(
        precision,
        loaded_weights_bytes(precision, disk_bytes),
        total_memory,
        qwen3_asr::backend::mlx::stream::gpu_has_neural_accelerators(),
        chunk_count,
    )
}

/// Affine quantization with group size 64 stores a BF16 scale and bias per
/// group, about half a bit per weight, so a `bits`-bit decoder loads at roughly
/// (bits + 0.5) / 16 of the BF16 checkpoint. The audio encoder and embeddings
/// stay BF16, so this runs low for 4-bit: 1.32 GB estimated versus 1.60 GB
/// measured for the 1.7B model (8-bit: 2.49 versus 2.46). The fixed-buffer
/// margin and the half-memory budget absorb that gap.
fn loaded_weights_bytes(precision: AsrPrecision, disk_bytes: u64) -> u64 {
    match precision.quantization_bits() {
        Some(bits) => disk_bytes.saturating_mul(2 * bits as u64 + 1) / 32,
        None => disk_bytes,
    }
}

fn safetensors_bytes(model_dir: &Path) -> Option<u64> {
    let total = fs::read_dir(model_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|ext| ext == "safetensors")
        })
        .filter_map(|entry| entry.metadata().ok())
        .map(|metadata| metadata.len())
        .sum::<u64>();
    (total > 0).then_some(total)
}

#[cfg(target_os = "macos")]
fn total_memory_bytes() -> Option<u64> {
    let mut memory: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: hw.memsize is a u64, and `size` tells the kernel the buffer's length.
    let status = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut memory as *mut u64).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && memory > 0).then_some(memory)
}

#[cfg(not(target_os = "macos"))]
fn total_memory_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;
    const DISK_1_7B: u64 = 4_698_521_512;
    const DISK_0_6B: u64 = 1_876_091_704;
    const MANY_CHUNKS: usize = 1_000;

    fn batch(precision: AsrPrecision, disk_bytes: u64, memory_gib: u64) -> usize {
        batch_on(false, precision, disk_bytes, memory_gib)
    }

    fn batch_on(
        neural_accelerators: bool,
        precision: AsrPrecision,
        disk_bytes: u64,
        memory_gib: u64,
    ) -> usize {
        asr_batch_size(
            precision,
            loaded_weights_bytes(precision, disk_bytes),
            memory_gib * GIB,
            neural_accelerators,
            MANY_CHUNKS,
        )
    }

    #[test]
    fn sizes_batches_from_system_memory() {
        assert_eq!(batch(AsrPrecision::Int8, DISK_1_7B, 16), 16);
        assert_eq!(batch(AsrPrecision::Int8, DISK_1_7B, 64), 32);
        assert_eq!(batch(AsrPrecision::Int8, DISK_0_6B, 8), 1);
        assert_eq!(batch(AsrPrecision::Full, DISK_1_7B, 64), 16);
    }

    #[test]
    fn neural_accelerators_allow_b48_for_quantized_models_with_memory() {
        assert_eq!(batch_on(true, AsrPrecision::Int8, DISK_1_7B, 64), 48);
        assert_eq!(batch_on(true, AsrPrecision::Int8, DISK_1_7B, 32), 48);
        assert_eq!(batch_on(true, AsrPrecision::Int8, DISK_1_7B, 24), 32);
        assert_eq!(batch_on(true, AsrPrecision::Int8, DISK_1_7B, 16), 16);
        assert_eq!(batch_on(true, AsrPrecision::Full, DISK_1_7B, 64), 16);
    }

    #[test]
    fn full_precision_never_uses_the_slow_small_batches() {
        for memory_gib in 1..=256 {
            for disk_bytes in [DISK_0_6B, DISK_1_7B] {
                let size = batch(AsrPrecision::Full, disk_bytes, memory_gib);
                assert!(
                    [1, 8, 16].contains(&size),
                    "{memory_gib} GiB chose B={size}"
                );
            }
        }
    }

    #[test]
    fn quantized_never_uses_the_qmv_range() {
        for memory_gib in 1..=256 {
            for (precision, nax) in [
                (AsrPrecision::Int8, false),
                (AsrPrecision::Int4, false),
                (AsrPrecision::Int8, true),
                (AsrPrecision::Int4, true),
            ] {
                let size = batch_on(nax, precision, DISK_1_7B, memory_gib);
                assert!(
                    [1, 16, 32, 48].contains(&size),
                    "{memory_gib} GiB chose B={size}"
                );
            }
        }
    }

    #[test]
    fn short_files_run_as_one_batch() {
        let weights = loaded_weights_bytes(AsrPrecision::Int8, DISK_1_7B);
        assert_eq!(
            asr_batch_size(AsrPrecision::Int8, weights, 64 * GIB, true, 5),
            5
        );
        assert_eq!(
            asr_batch_size(AsrPrecision::Full, DISK_1_7B, 64 * GIB, false, 3),
            3
        );
        assert_eq!(
            asr_batch_size(AsrPrecision::Int8, weights, 64 * GIB, false, 0),
            1
        );
    }

    #[test]
    fn falls_back_to_sequential_when_memory_is_too_small() {
        assert_eq!(
            asr_batch_size(AsrPrecision::Int8, 40 * GB, 64 * GIB, true, 52),
            1
        );
    }
}
