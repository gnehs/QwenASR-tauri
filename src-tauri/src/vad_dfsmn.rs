//! FireRedVAD's DFSMN network, evaluated directly on the CPU.
//!
//! The network is a stack of dense layers and FSMN memory blocks. A memory
//! block is a per-channel FIR filter over the 19 previous frames, the current
//! frame and the 20 following frames. tract lowers that depthwise Conv1d through
//! a generic im2col path that costs far more than the arithmetic, so the filter
//! runs here as a plain loop over contiguous channels and the dense layers as
//! sgemm calls. Weights still come from the bundled ONNX file.

use std::collections::HashMap;

use tract_onnx::pb::{tensor_proto::DataType, ModelProto, TensorProto};
use tract_onnx::prelude::Framework;

use crate::error::{AppError, AppResult};

const INPUT_DIM: usize = 80;
const HIDDEN_DIM: usize = 256;
const MEMORY_DIM: usize = 128;
const TAPS: usize = 20;
const BLOCK_COUNT: usize = 7;

pub struct Dfsmn {
    input: Dense,
    hidden: Dense,
    first_memory: Memory,
    blocks: Vec<Block>,
    output_hidden: Dense,
    output: Dense,
}

struct Block {
    expand: Dense,
    project: Dense,
    memory: Memory,
}

struct Dense {
    /// Row-major `[inputs][outputs]`, as stored by the ONNX MatMul.
    weight: Vec<f32>,
    bias: Option<Vec<f32>>,
    inputs: usize,
    outputs: usize,
}

struct Memory {
    /// Tap-major `[TAPS][MEMORY_DIM]`, so each tap scales a contiguous frame.
    lookback: Vec<f32>,
    lookahead: Vec<f32>,
}

impl Dfsmn {
    pub fn from_onnx(bytes: &[u8]) -> AppResult<Self> {
        let proto = tract_onnx::onnx()
            .proto_model_for_read(&mut &*bytes)
            .map_err(|error| model_error(format!("ONNX parse failed: {error}")))?;
        let mut weights = Weights::new(&proto)?;

        let input = weights.dense(INPUT_DIM, HIDDEN_DIM, Some("dfsmn.fc1.0.bias"))?;
        let hidden = weights.dense(HIDDEN_DIM, MEMORY_DIM, Some("dfsmn.fc2.0.bias"))?;
        let first_memory = weights.memory("dfsmn.fsmn1")?;
        let blocks = (0..BLOCK_COUNT)
            .map(|index| {
                Ok(Block {
                    expand: weights.dense(
                        MEMORY_DIM,
                        HIDDEN_DIM,
                        Some(&format!("dfsmn.fsmns.{index}.fc1.0.bias")),
                    )?,
                    project: weights.dense(HIDDEN_DIM, MEMORY_DIM, None)?,
                    memory: weights.memory(&format!("dfsmn.fsmns.{index}.fsmn"))?,
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        let output_hidden = weights.dense(MEMORY_DIM, HIDDEN_DIM, Some("dfsmn.dnns.0.bias"))?;
        let output = weights.dense(HIDDEN_DIM, 1, Some("out.bias"))?;
        weights.expect_all_matmuls_used()?;

        Ok(Self {
            input,
            hidden,
            first_memory,
            blocks,
            output_hidden,
            output,
        })
    }

    /// Speech probability per frame for `features`, laid out `[frames][80]`.
    pub fn speech_probabilities(&self, features: &[f32], frames: usize) -> Vec<f32> {
        debug_assert_eq!(features.len(), frames * INPUT_DIM);
        let hidden = self.input.forward(features, frames, true);
        let projected = self.hidden.forward(&hidden, frames, true);
        let mut memory = self.first_memory.forward(&projected, frames);

        for block in &self.blocks {
            let expanded = block.expand.forward(&memory, frames, true);
            let projected = block.project.forward(&expanded, frames, false);
            let filtered = block.memory.forward(&projected, frames);
            for (memory, filtered) in memory.iter_mut().zip(&filtered) {
                *memory += filtered;
            }
        }

        let hidden = self.output_hidden.forward(&memory, frames, true);
        let mut logits = self.output.forward(&hidden, frames, false);
        for logit in &mut logits {
            *logit = 1.0 / (1.0 + (-*logit).exp());
        }
        logits
    }
}

impl Dense {
    fn forward(&self, input: &[f32], rows: usize, relu: bool) -> Vec<f32> {
        let mut output = match &self.bias {
            Some(bias) => bias.repeat(rows),
            None => vec![0.0; rows * self.outputs],
        };
        // SAFETY: `input` holds `rows * inputs`, `weight` holds
        // `inputs * outputs` and `output` holds `rows * outputs` row-major f32s,
        // matching the strides passed here.
        unsafe {
            matrixmultiply::sgemm(
                rows,
                self.inputs,
                self.outputs,
                1.0,
                input.as_ptr(),
                self.inputs as isize,
                1,
                self.weight.as_ptr(),
                self.outputs as isize,
                1,
                1.0,
                output.as_mut_ptr(),
                self.outputs as isize,
                1,
            );
        }
        if relu {
            for value in &mut output {
                *value = value.max(0.0);
            }
        }
        output
    }
}

impl Memory {
    /// `x + lookback(x) + lookahead(x)`, with zeros beyond either end.
    fn forward(&self, input: &[f32], frames: usize) -> Vec<f32> {
        let mut output = input.to_vec();
        for (frame, output) in output.chunks_exact_mut(MEMORY_DIM).enumerate() {
            for tap in 0..TAPS {
                if let Some(source) = (frame + tap).checked_sub(TAPS - 1) {
                    accumulate(output, &self.lookback, &input[source * MEMORY_DIM..], tap);
                }
                let source = frame + 1 + tap;
                if source < frames {
                    accumulate(output, &self.lookahead, &input[source * MEMORY_DIM..], tap);
                }
            }
        }
        output
    }
}

fn accumulate(output: &mut [f32], filter: &[f32], source: &[f32], tap: usize) {
    let filter = &filter[tap * MEMORY_DIM..(tap + 1) * MEMORY_DIM];
    for ((output, &weight), &value) in output.iter_mut().zip(filter).zip(&source[..MEMORY_DIM]) {
        *output += weight * value;
    }
}

/// The exported graph names its biases and filters but not its MatMul
/// weights, so those are taken in graph order and checked by shape.
struct Weights<'a> {
    tensors: HashMap<&'a str, &'a TensorProto>,
    matmul_weights: std::vec::IntoIter<&'a str>,
}

impl<'a> Weights<'a> {
    fn new(proto: &'a ModelProto) -> AppResult<Self> {
        let graph = proto
            .graph
            .as_ref()
            .ok_or_else(|| model_error("ONNX file has no graph".into()))?;
        let tensors: HashMap<_, _> = graph
            .initializer
            .iter()
            .map(|tensor| (tensor.name.as_str(), tensor))
            .collect();
        let matmul_weights = graph
            .node
            .iter()
            .filter(|node| node.op_type == "MatMul")
            .filter_map(|node| node.input.get(1))
            .filter(|name| tensors.contains_key(name.as_str()))
            .map(String::as_str)
            .collect::<Vec<_>>()
            .into_iter();
        Ok(Self {
            tensors,
            matmul_weights,
        })
    }

    fn dense(&mut self, inputs: usize, outputs: usize, bias: Option<&str>) -> AppResult<Dense> {
        let name = self
            .matmul_weights
            .next()
            .ok_or_else(|| model_error("ONNX graph has fewer MatMul layers than DFSMN".into()))?;
        Ok(Dense {
            weight: self.tensor(name, &[inputs, outputs])?,
            bias: bias.map(|name| self.tensor(name, &[outputs])).transpose()?,
            inputs,
            outputs,
        })
    }

    fn memory(&self, prefix: &str) -> AppResult<Memory> {
        Ok(Memory {
            lookback: self.filter(&format!("{prefix}.lookback_filter.weight"))?,
            lookahead: self.filter(&format!("{prefix}.lookahead_filter.weight"))?,
        })
    }

    /// Conv1d weight `[channels][1][taps]`, transposed to `[taps][channels]`.
    fn filter(&self, name: &str) -> AppResult<Vec<f32>> {
        let weight = self.tensor(name, &[MEMORY_DIM, 1, TAPS])?;
        Ok((0..TAPS)
            .flat_map(|tap| (0..MEMORY_DIM).map(move |channel| (tap, channel)))
            .map(|(tap, channel)| weight[channel * TAPS + tap])
            .collect())
    }

    fn tensor(&self, name: &str, shape: &[usize]) -> AppResult<Vec<f32>> {
        let tensor = self
            .tensors
            .get(name)
            .ok_or_else(|| model_error(format!("missing weight {name}")))?;
        let dims: Vec<usize> = tensor.dims.iter().map(|&dim| dim as usize).collect();
        if dims != shape {
            return Err(model_error(format!(
                "weight {name} has shape {dims:?}, expected {shape:?}"
            )));
        }
        if tensor.data_type != DataType::Float as i32 {
            return Err(model_error(format!("weight {name} is not float32")));
        }
        let values: Vec<f32> = if tensor.raw_data.is_empty() {
            tensor.float_data.clone()
        } else {
            tensor
                .raw_data
                .chunks_exact(4)
                .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
                .collect()
        };
        if values.len() != shape.iter().product::<usize>() {
            return Err(model_error(format!("weight {name} has the wrong length")));
        }
        Ok(values)
    }

    fn expect_all_matmuls_used(&mut self) -> AppResult<()> {
        match self.matmul_weights.next() {
            None => Ok(()),
            Some(name) => Err(model_error(format!("unused MatMul weight {name}"))),
        }
    }
}

fn model_error(message: String) -> AppError {
    AppError::Transcription(format!("FireRedVAD load failed: {message}"))
}
