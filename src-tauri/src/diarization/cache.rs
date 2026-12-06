//! Speaker cache and FIFO carried between Nemotron 3 chunks, ported from
//! speech-swift's `SortformerStateUpdater` (itself NeMo's `streaming_update`).
//! The model labels speakers by the order they appear in this cache, so
//! compression keeps each speaker's most distinctive frames rather than the
//! most recent ones.

pub const DIM: usize = 512;
pub const SPEAKERS: usize = 8;
pub const CACHE_LEN: usize = 264;
pub const FIFO_LEN: usize = 40;
const UPDATE_PERIOD: usize = 300;
const SILENCE_FRAMES_PER_SPEAKER: usize = 1;
const PRED_SCORE_THRESHOLD: f32 = 0.25;
const SCORES_BOOST_LATEST: f32 = 0.05;
const STRONG_BOOST_RATE: f32 = 0.75;
const WEAK_BOOST_RATE: f32 = 1.5;
const MIN_POS_SCORES_RATE: f32 = 0.5;

pub struct SpeakerCache {
    silence: Vec<f32>,
    /// `[cache_len, DIM]` embeddings and, once the cache first overflows,
    /// their `[cache_len, SPEAKERS]` predictions.
    cache: Vec<f32>,
    cache_preds: Option<Vec<f32>>,
    fifo: Vec<f32>,
    fifo_preds: Vec<f32>,
}

impl SpeakerCache {
    pub fn new(learned_silence: Vec<f32>) -> Self {
        assert_eq!(learned_silence.len(), DIM);
        Self {
            silence: learned_silence,
            cache: Vec::new(),
            cache_preds: None,
            fifo: Vec::new(),
            fifo_preds: Vec::new(),
        }
    }

    pub fn cache_rows(&self) -> usize {
        self.cache.len() / DIM
    }

    pub fn fifo_rows(&self) -> usize {
        self.fifo.len() / DIM
    }

    /// Writes `[cache | fifo]` into the front of `packed`, returning rows written.
    pub fn pack_into(&self, packed: &mut [f32]) -> usize {
        packed[..self.cache.len()].copy_from_slice(&self.cache);
        packed[self.cache.len()..self.cache.len() + self.fifo.len()].copy_from_slice(&self.fifo);
        self.cache_rows() + self.fifo_rows()
    }

    /// Folds one chunk in. `chunk` holds the chunk's embeddings (core then
    /// right context); `preds` are the head's 80 ms probabilities over
    /// `[cache | fifo | chunk]` as packed before this call.
    pub fn update(&mut self, chunk: &[f32], preds: &[f32], right_context: usize) {
        let prev_cache = self.cache_rows();
        let prev_fifo = self.fifo_rows();
        if prev_fifo > 0 {
            self.fifo_preds =
                preds[prev_cache * SPEAKERS..(prev_cache + prev_fifo) * SPEAKERS].to_vec();
        }

        let core = (chunk.len() / DIM).saturating_sub(right_context);
        let chunk_start = prev_cache + prev_fifo;
        self.fifo.extend_from_slice(&chunk[..core * DIM]);
        self.fifo_preds
            .extend_from_slice(&preds[chunk_start * SPEAKERS..(chunk_start + core) * SPEAKERS]);

        let context = core + prev_fifo;
        if context <= FIFO_LEN {
            return;
        }
        let pop = UPDATE_PERIOD.max(context - FIFO_LEN).min(context);
        let pop_embs: Vec<f32> = self.fifo.drain(..pop * DIM).collect();
        let pop_preds: Vec<f32> = self.fifo_preds.drain(..pop * SPEAKERS).collect();
        self.cache.extend_from_slice(&pop_embs);
        if let Some(cache_preds) = &mut self.cache_preds {
            cache_preds.extend_from_slice(&pop_preds);
        }
        if self.cache_rows() > CACHE_LEN {
            if self.cache_preds.is_none() {
                let mut backfill = preds[..prev_cache * SPEAKERS].to_vec();
                backfill.extend_from_slice(&pop_preds);
                self.cache_preds = Some(backfill);
            }
            self.compress();
        }
    }

    fn compress(&mut self) {
        let preds = self
            .cache_preds
            .as_ref()
            .expect("compression needs predictions");
        let rows = self.cache_rows();
        let per_speaker = CACHE_LEN / SPEAKERS - SILENCE_FRAMES_PER_SPEAKER;
        let strong = (per_speaker as f32 * STRONG_BOOST_RATE) as usize;
        let weak = (per_speaker as f32 * WEAK_BOOST_RATE) as usize;
        let min_pos = (per_speaker as f32 * MIN_POS_SCORES_RATE) as usize;

        let mut scores = log_pred_scores(preds);
        disable_low_scores(preds, &mut scores, min_pos);
        for score in &mut scores[CACHE_LEN.min(rows) * SPEAKERS..] {
            *score += SCORES_BOOST_LATEST;
        }
        boost_top_k(&mut scores, strong, 2.0);
        boost_top_k(&mut scores, weak, 1.0);
        // Reserved silence slots always make the cut.
        scores.extend(std::iter::repeat_n(
            f32::INFINITY,
            SILENCE_FRAMES_PER_SPEAKER * SPEAKERS,
        ));

        let mut new_cache = vec![0f32; CACHE_LEN * DIM];
        let mut new_preds = vec![0f32; CACHE_LEN * SPEAKERS];
        for (slot, frame) in top_k_frames(&scores, rows, CACHE_LEN)
            .into_iter()
            .enumerate()
        {
            let target = &mut new_cache[slot * DIM..(slot + 1) * DIM];
            match frame {
                Some(frame) => {
                    target.copy_from_slice(&self.cache[frame * DIM..(frame + 1) * DIM]);
                    new_preds[slot * SPEAKERS..(slot + 1) * SPEAKERS]
                        .copy_from_slice(&preds[frame * SPEAKERS..(frame + 1) * SPEAKERS]);
                }
                None => target.copy_from_slice(&self.silence),
            }
        }
        self.cache = new_cache;
        self.cache_preds = Some(new_preds);
    }
}

/// `ln p + Σ_{j≠i} ln(1 − p_j) + ln 2`, with the clipping NeMo applies.
fn log_pred_scores(preds: &[f32]) -> Vec<f32> {
    let mut scores = Vec::with_capacity(preds.len());
    for frame in preds.chunks_exact(SPEAKERS) {
        let log_1m: [f32; SPEAKERS] =
            std::array::from_fn(|s| (-frame[s].clamp(0.0, 1.0 - PRED_SCORE_THRESHOLD)).ln_1p());
        let sum: f32 = log_1m.iter().sum();
        for s in 0..SPEAKERS {
            scores.push(frame[s].max(PRED_SCORE_THRESHOLD).ln() - log_1m[s] + 2f32.ln() + sum);
        }
    }
    scores
}

/// Drops non-speech frames, and weak frames of speakers that already have
/// enough confident ones.
fn disable_low_scores(preds: &[f32], scores: &mut [f32], min_pos: usize) {
    let mut positive = [0usize; SPEAKERS];
    for (i, (&p, &score)) in preds.iter().zip(scores.iter()).enumerate() {
        if p > 0.5 && score > 0.0 {
            positive[i % SPEAKERS] += 1;
        }
    }
    for (i, (&p, score)) in preds.iter().zip(scores.iter_mut()).enumerate() {
        if p <= 0.5 || (*score <= 0.0 && positive[i % SPEAKERS] >= min_pos) {
            *score = f32::NEG_INFINITY;
        }
    }
}

/// Adds `scale · ln 2` to each speaker's top `k` finite scores; ties keep
/// the earlier frame.
fn boost_top_k(scores: &mut [f32], k: usize, scale: f32) {
    let frames = scores.len() / SPEAKERS;
    for speaker in 0..SPEAKERS {
        let mut ranked: Vec<usize> = (0..frames)
            .filter(|&f| scores[f * SPEAKERS + speaker] != f32::NEG_INFINITY)
            .collect();
        ranked.sort_by(|&a, &b| {
            scores[b * SPEAKERS + speaker]
                .total_cmp(&scores[a * SPEAKERS + speaker])
                .then(a.cmp(&b))
        });
        for &frame in ranked.iter().take(k) {
            scores[frame * SPEAKERS + speaker] += scale * 2f32.ln();
        }
    }
}

/// NeMo's `_get_topk_indices`: the top `k` entries of the speaker-major
/// flattened scores, kept in speaker-major order. `None` marks a slot to fill
/// with the silence embedding (a disabled score or a reserved silence frame).
fn top_k_frames(scores: &[f32], real_frames: usize, k: usize) -> Vec<Option<usize>> {
    let frames = scores.len() / SPEAKERS;
    let mut entries: Vec<(f32, usize)> = (0..SPEAKERS)
        .flat_map(|s| (0..frames).map(move |f| (s, f)))
        .map(|(s, f)| (scores[f * SPEAKERS + s], s * frames + f))
        .collect();
    entries.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut picked: Vec<Option<usize>> = entries
        .into_iter()
        .take(k)
        .map(|(score, index)| (score != f32::NEG_INFINITY).then_some(index))
        .collect();
    picked.resize(k, None);
    // Disabled entries sort last, as NeMo's sentinel index does.
    picked.sort_by_key(|index| index.unwrap_or(usize::MAX));
    picked
        .into_iter()
        .map(|index| {
            index
                .map(|i| i % frames)
                .filter(|&frame| frame < real_frames)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_k_keeps_speaker_major_order_and_marks_silence_slots() {
        // Two real frames plus one reserved silence frame per speaker.
        let mut scores = vec![f32::NEG_INFINITY; 3 * SPEAKERS];
        scores[0 * SPEAKERS + 1] = 2.0; // frame 0, speaker 1
        scores[1 * SPEAKERS + 0] = 1.0; // frame 1, speaker 0
        for s in 0..SPEAKERS {
            scores[2 * SPEAKERS + s] = f32::INFINITY;
        }
        let picked = top_k_frames(&scores, 2, SPEAKERS + 2);
        // Speaker 0: frame 1 then its silence slot; speaker 1: frame 0 then
        // silence; speakers 2-7: silence only.
        let mut expected = vec![Some(1), None, Some(0)];
        expected.resize(SPEAKERS + 2, None);
        assert_eq!(picked, expected);
    }

    #[test]
    fn first_full_chunk_moves_all_but_the_fifo_into_a_compressed_cache() {
        let mut cache = SpeakerCache::new(vec![0.5; DIM]);
        let rows = 340 + 40;
        let chunk: Vec<f32> = (0..rows * DIM).map(|i| (i / DIM) as f32).collect();
        let mut preds = vec![0f32; 684 * SPEAKERS];
        for f in 0..rows {
            preds[f * SPEAKERS + (f / 100) % 2] = 0.9;
        }
        cache.update(&chunk, &preds, 40);
        assert_eq!(cache.fifo_rows(), FIFO_LEN);
        assert_eq!(cache.cache_rows(), CACHE_LEN);
        // FIFO holds the last 40 core frames.
        assert_eq!(cache.fifo[0], 300.0);
    }
}
