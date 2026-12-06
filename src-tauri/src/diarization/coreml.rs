use std::cell::RefCell;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;

use block2::StackBlock;

use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::AnyThread;
use objc2_core_ml::{
    MLComputeUnits, MLDictionaryFeatureProvider, MLFeatureProvider, MLFeatureValue, MLModel,
    MLModelConfiguration, MLMultiArray, MLMultiArrayDataType,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};

use crate::error::{AppError, AppResult};

/// The two compiled graphs of the Nemotron 3 Core ML export. They run on the
/// CPU, leaving the GPU to the ASR model.
pub struct Graphs {
    preencoder: Retained<MLModel>,
    head: Retained<MLModel>,
}

pub struct HeadOutput {
    /// `[684 * 8, 8]` speaker probabilities at 10 ms.
    pub high: Vec<f32>,
    /// `[684, 8]` speaker probabilities at 80 ms.
    pub low: Vec<f32>,
}

impl Graphs {
    pub fn load(dir: &Path) -> AppResult<Self> {
        let configuration = unsafe { MLModelConfiguration::new() };
        // CPU only: loads in well under a second and runs faster end to end
        // than the Neural Engine, whose first load compiles for minutes.
        unsafe { configuration.setComputeUnits(MLComputeUnits::CPUOnly) };
        let load = |name: &str| -> AppResult<Retained<MLModel>> {
            let path = dir.join(name);
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            unsafe { MLModel::modelWithContentsOfURL_configuration_error(&url, &configuration) }
                .map_err(|error| ns_error("load", name, &error))
        };
        Ok(Self {
            preencoder: load("Nemotron3PreEncoder.mlmodelc")?,
            head: load("Nemotron3Head.mlmodelc")?,
        })
    }

    /// `[3040, 128]` log-mel frames to `[380, 512]` embeddings.
    pub fn preencode(&self, mel: &[f32]) -> AppResult<Vec<f32>> {
        autoreleasepool(|_| {
            let chunk = float_array(&[1, 3040, 128], mel)?;
            let output = predict(&self.preencoder, &[("chunk", &chunk)])?;
            read_output(&output, "chunk_embeddings")
        })
    }

    /// `[684, 512]` packed `[cache | fifo | chunk]` embeddings, of which the
    /// first `valid_rows` are real.
    pub fn head(&self, packed: &[f32], valid_rows: usize) -> AppResult<HeadOutput> {
        autoreleasepool(|_| {
            let embeddings = float_array(&[1, 684, 512], packed)?;
            let length = new_array(&[1], MLMultiArrayDataType::Int32)?;
            write_bytes(&length, |bytes| unsafe {
                bytes.cast::<i32>().write(valid_rows as i32)
            });
            let output = predict(
                &self.head,
                &[
                    ("packed_embeddings", &embeddings),
                    ("packed_length", &length),
                ],
            )?;
            Ok(HeadOutput {
                high: read_output(&output, "speaker_probabilities_10ms")?,
                low: read_output(&output, "speaker_probabilities_80ms")?,
            })
        })
    }
}

fn ns_error(action: &str, what: &str, error: &objc2_foundation::NSError) -> AppError {
    AppError::Transcription(format!(
        "Speaker diarization model could not {action} {what}: {}",
        error.localizedDescription()
    ))
}

fn new_array(shape: &[usize], kind: MLMultiArrayDataType) -> AppResult<Retained<MLMultiArray>> {
    let dims: Vec<Retained<NSNumber>> = shape.iter().map(|&d| NSNumber::new_usize(d)).collect();
    let shape = NSArray::from_retained_slice(&dims);
    unsafe { MLMultiArray::initWithShape_dataType_error(MLMultiArray::alloc(), &shape, kind) }
        .map_err(|error| ns_error("allocate", "an input array", &error))
}

fn float_array(shape: &[usize], values: &[f32]) -> AppResult<Retained<MLMultiArray>> {
    let array = new_array(shape, MLMultiArrayDataType::Float32)?;
    debug_assert_eq!(unsafe { array.count() } as usize, values.len());
    write_bytes(&array, |bytes| unsafe {
        bytes
            .cast::<f32>()
            .copy_from_nonoverlapping(NonNull::from(values).cast(), values.len())
    });
    Ok(array)
}

/// Fresh arrays are dense, so their bytes are written in logical order.
fn write_bytes(array: &MLMultiArray, write: impl Fn(NonNull<c_void>)) {
    let write = &write;
    let block = StackBlock::new(
        move |bytes: NonNull<c_void>, _size: isize, _strides: NonNull<NSArray<NSNumber>>| {
            write(bytes)
        },
    );
    unsafe { array.getMutableBytesWithHandler(&block) };
}

fn predict(
    model: &MLModel,
    inputs: &[(&str, &MLMultiArray)],
) -> AppResult<Retained<ProtocolObject<dyn MLFeatureProvider>>> {
    let keys: Vec<Retained<NSString>> = inputs
        .iter()
        .map(|(name, _)| NSString::from_str(name))
        .collect();
    let values: Vec<Retained<AnyObject>> = inputs
        .iter()
        .map(|(_, array)| {
            Retained::into_super(unsafe { MLFeatureValue::featureValueWithMultiArray(array) })
                .into()
        })
        .collect();
    let key_refs: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let dictionary = NSDictionary::from_retained_objects(&key_refs, &values);
    let provider = unsafe {
        MLDictionaryFeatureProvider::initWithDictionary_error(
            MLDictionaryFeatureProvider::alloc(),
            &dictionary,
        )
    }
    .map_err(|error| ns_error("prepare", "its inputs", &error))?;
    unsafe { model.predictionFromFeatures_error(ProtocolObject::from_ref(&*provider)) }
        .map_err(|error| ns_error("run", "a chunk", &error))
}

/// Copies a named output into a dense row-major `Vec<f32>`, honouring the
/// array's strides and element type.
fn read_output(output: &ProtocolObject<dyn MLFeatureProvider>, name: &str) -> AppResult<Vec<f32>> {
    let missing =
        || AppError::Transcription(format!("Speaker diarization model returned no {name}"));
    let value =
        unsafe { output.featureValueForName(&NSString::from_str(name)) }.ok_or_else(missing)?;
    let array = unsafe { value.multiArrayValue() }.ok_or_else(missing)?;
    let shape: Vec<usize> = unsafe { array.shape() }
        .iter()
        .map(|n| n.as_usize())
        .collect();
    let strides: Vec<usize> = unsafe { array.strides() }
        .iter()
        .map(|n| n.as_usize())
        .collect();
    let count: usize = shape.iter().product();
    let kind = unsafe { array.dataType() };
    if kind != MLMultiArrayDataType::Float32 && kind != MLMultiArrayDataType::Float16 {
        return Err(AppError::Transcription(format!(
            "Speaker diarization model returned unsupported {name} type {}",
            kind.0
        )));
    }
    let out = RefCell::new(Vec::with_capacity(count));
    let block = StackBlock::new(|bytes: NonNull<c_void>, _size: isize| {
        let read = |offset: usize| unsafe {
            if kind == MLMultiArrayDataType::Float32 {
                bytes.cast::<f32>().add(offset).read()
            } else {
                f16_to_f32(bytes.cast::<u16>().add(offset).read())
            }
        };
        let mut out = out.borrow_mut();
        let mut index = vec![0usize; shape.len()];
        for _ in 0..count {
            out.push(read(index.iter().zip(&strides).map(|(i, s)| i * s).sum()));
            for d in (0..shape.len()).rev() {
                index[d] += 1;
                if index[d] < shape[d] {
                    break;
                }
                index[d] = 0;
            }
        }
    });
    unsafe { array.getBytesWithHandler(&block) };
    Ok(out.into_inner())
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) as u32) << 31;
    let exponent = ((bits >> 10) & 0x1f) as u32;
    let mantissa = (bits & 0x3ff) as u32;
    let value = match exponent {
        0 if mantissa == 0 => sign,
        0 => {
            // Subnormal: renormalize.
            let shift = mantissa.leading_zeros() - 21;
            sign | ((113 - shift) << 23) | (((mantissa << shift) & 0x3ff) << 13)
        }
        0x1f => sign | 0x7f80_0000 | (mantissa << 13),
        _ => sign | ((exponent + 112) << 23) | (mantissa << 13),
    };
    f32::from_bits(value)
}

#[cfg(test)]
mod tests {
    use super::f16_to_f32;

    #[test]
    fn f16_conversion_covers_normal_subnormal_and_special_values() {
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0x3555), 0.333_251_95);
        assert_eq!(f16_to_f32(0x0001), 5.960_464_5e-8);
        assert_eq!(f16_to_f32(0x7c00), f32::INFINITY);
        assert_eq!(f16_to_f32(0x0000), 0.0);
    }
}
