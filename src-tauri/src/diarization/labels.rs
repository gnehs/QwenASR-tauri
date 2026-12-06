use super::SpeakerTurn;
use crate::models::TranscriptSegment;

/// A segment with no overlapping turn takes the nearest turn within this gap.
const NEAREST_TURN_MS: u64 = 1_000;

/// Gives each segment the speaker whose turns overlap it most, then numbers
/// the speakers that ended up used from 1 by first appearance.
pub fn assign_speakers(segments: &mut [TranscriptSegment], turns: &[SpeakerTurn]) {
    for segment in segments.iter_mut() {
        segment.speaker = speaker_for(segment.start_ms, segment.end_ms, turns);
    }
    let mut order: Vec<usize> = Vec::new();
    for segment in segments.iter_mut() {
        if let Some(raw) = segment.speaker {
            let index = order.iter().position(|&s| s == raw).unwrap_or_else(|| {
                order.push(raw);
                order.len() - 1
            });
            segment.speaker = Some(index + 1);
        }
    }
}

fn speaker_for(start: u64, end: u64, turns: &[SpeakerTurn]) -> Option<usize> {
    let mut overlap: Vec<(usize, u64)> = Vec::new();
    for turn in turns {
        let shared = end
            .min(turn.end_ms)
            .saturating_sub(start.max(turn.start_ms));
        if shared > 0 {
            match overlap.iter_mut().find(|(s, _)| *s == turn.speaker) {
                Some((_, total)) => *total += shared,
                None => overlap.push((turn.speaker, shared)),
            }
        }
    }
    if let Some(&(speaker, _)) = overlap.iter().max_by_key(|(_, total)| *total) {
        return Some(speaker);
    }
    turns
        .iter()
        .map(|turn| {
            let gap = turn
                .start_ms
                .saturating_sub(end)
                .max(start.saturating_sub(turn.end_ms));
            (gap, turn.speaker)
        })
        .filter(|&(gap, _)| gap <= NEAREST_TURN_MS)
        .min_by_key(|&(gap, _)| gap)
        .map(|(_, speaker)| speaker)
}

/// `"Speaker 2: "`, or `"說話者 2："` for a label in a CJK script.
pub fn speaker_prefix(label: &str, speaker: usize) -> String {
    let colon = if label.is_ascii() { ": " } else { "：" };
    format!("{label} {speaker}{colon}")
}

/// Plain-text transcript with one paragraph per speaker turn.
pub fn labeled_transcript(segments: &[TranscriptSegment], label: &str) -> String {
    let mut paragraphs: Vec<(Option<usize>, String)> = Vec::new();
    for segment in segments {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        match paragraphs.last_mut() {
            Some((speaker, body)) if *speaker == segment.speaker => {
                if needs_space(body, text) {
                    body.push(' ');
                }
                body.push_str(text);
            }
            _ => paragraphs.push((segment.speaker, text.to_string())),
        }
    }
    paragraphs
        .into_iter()
        .map(|(speaker, body)| match speaker {
            Some(speaker) => format!("{}{body}", speaker_prefix(label, speaker)),
            None => body,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Space between joined segments only where both sides are Latin-script text.
fn needs_space(before: &str, after: &str) -> bool {
    let last = before.chars().next_back();
    let first = after.chars().next();
    matches!((last, first), (Some(a), Some(b)) if !is_cjk(a) && !is_cjk(b))
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xFF00..=0xFFEF)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: u64, end: u64, text: &str) -> TranscriptSegment {
        TranscriptSegment {
            start_ms: start,
            end_ms: end,
            text: text.into(),
            speaker: None,
        }
    }

    fn turn(start: u64, end: u64, speaker: usize) -> SpeakerTurn {
        SpeakerTurn {
            start_ms: start,
            end_ms: end,
            speaker,
        }
    }

    #[test]
    fn segments_take_the_most_overlapping_speaker_renumbered_by_appearance() {
        let mut segments = vec![
            seg(0, 1_000, "a"),
            seg(1_000, 2_000, "b"),
            seg(5_000, 5_500, "c"),
            seg(9_000, 9_500, "d"),
        ];
        let turns = [
            turn(0, 1_300, 3),
            turn(1_200, 2_000, 0),
            turn(5_800, 6_000, 3),
        ];
        assign_speakers(&mut segments, &turns);
        let speakers: Vec<_> = segments.iter().map(|s| s.speaker).collect();
        // "c" has no overlap but a turn 300 ms later; "d" is too far from any.
        assert_eq!(speakers, vec![Some(1), Some(2), Some(1), None]);
    }

    #[test]
    fn transcript_groups_consecutive_segments_per_speaker() {
        let mut segments = vec![
            seg(0, 1, "你好。"),
            seg(1, 2, "請問"),
            seg(2, 3, "Thanks,"),
            seg(3, 4, "bye."),
        ];
        segments[0].speaker = Some(1);
        segments[1].speaker = Some(1);
        segments[2].speaker = Some(2);
        segments[3].speaker = Some(2);
        assert_eq!(
            labeled_transcript(&segments, "說話者"),
            "說話者 1：你好。請問\n\n說話者 2：Thanks, bye."
        );
        assert_eq!(speaker_prefix("Speaker", 3), "Speaker 3: ");
    }
}
