//! Where each part of the text sits in time: real durations where audio
//! exists, estimates elsewhere (spec §9.3).

use std::collections::HashMap;

use speakit_app::{DocumentView, Envelope};

const DEFAULT_MS_PER_BYTE: f32 = 62.0;
/// Levels per second in an envelope.
const LEVELS_HZ: f32 = 50.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub segment: usize,
    pub sentence: usize,
    /// Byte range in the document's text.
    pub start: usize,
    pub end: usize,
    pub start_ms: f32,
    pub duration_ms: f32,
    /// Loudness, 0–255; `None` until the audio exists.
    pub levels: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timeline {
    pub spans: Vec<Span>,
}

impl Timeline {
    pub fn build(doc: &DocumentView, envelopes: &HashMap<usize, Envelope>) -> Self {
        let (mut known_ms, mut known_bytes) = (0.0, 0);
        for &(id, _, start, end, _) in &doc.segments {
            if let Some(env) = envelopes.get(&id) {
                known_ms += env.duration_ms as f32;
                known_bytes += end - start;
            }
        }
        let per_byte = if known_bytes >= 80 { known_ms / known_bytes as f32 } else { DEFAULT_MS_PER_BYTE };
        let mut at = 0.0;
        let spans = doc
            .segments
            .iter()
            .map(|&(segment, sentence, start, end, _)| {
                let env = envelopes.get(&segment);
                let duration_ms = env.map_or((end - start) as f32 * per_byte, |e| e.duration_ms as f32);
                let span =
                    Span { segment, sentence, start, end, start_ms: at, duration_ms, levels: env.map(|e| e.levels.clone()) };
                at += duration_ms;
                span
            })
            .collect();
        Self { spans }
    }

    pub fn duration_ms(&self) -> f32 {
        self.spans.last().map_or(0.0, |s| s.start_ms + s.duration_ms)
    }

    /// The span playing at `ms`; the last one after the end.
    pub fn at(&self, ms: f32) -> Option<&Span> {
        let next = self.spans.partition_point(|s| s.start_ms <= ms);
        self.spans.get(next.saturating_sub(1))
    }

    /// Loudness (0–1) at `ms`, or `None` where there is no audio yet.
    pub fn level(&self, ms: f32) -> Option<f32> {
        let span = self.at(ms)?;
        let levels = span.levels.as_ref()?;
        let i = ((ms - span.start_ms).max(0.0) / 1000.0 * LEVELS_HZ) as usize;
        if ms > span.start_ms + span.duration_ms {
            return Some(0.0);
        }
        Some(levels.get(i).or(levels.last()).copied().unwrap_or(0) as f32 / 255.0)
    }
}

impl Span {
    /// How much of the span's text has been spoken by `ms` (0–1). Engines
    /// report no word times, so the text is spread over the frames that have
    /// sound: pauses do not move the words along.
    pub fn text_fraction(&self, ms: f32) -> f32 {
        let f = ((ms - self.start_ms) / self.duration_ms.max(1.0)).clamp(0.0, 1.0);
        let Some(levels) = self.levels.as_ref().filter(|l| l.len() >= 4) else { return f };
        let upto = (f * levels.len() as f32) as usize;
        let voiced = |l: &[u8]| l.iter().filter(|v| **v > 18).count();
        match voiced(levels) {
            0 => f,
            all => voiced(&levels[..upto]) as f32 / all as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> DocumentView {
        DocumentView {
            session_id: 1,
            text: "One two. Three four.".into(),
            segments: vec![(0, 0, 0, 8, true), (1, 1, 9, 20, false)],
        }
    }

    fn envelope(segment: usize, duration_ms: u64, levels: Vec<u8>) -> Envelope {
        Envelope { session_id: 1, segment, duration_ms, levels }
    }

    #[test]
    fn spans_follow_each_other_and_use_real_lengths() {
        let t = Timeline::build(&doc(), &HashMap::from([(0, envelope(0, 1000, vec![255; 50]))]));
        assert_eq!(t.spans[1].start_ms, 1000.0);
        assert_eq!(t.duration_ms(), 1000.0 + 11.0 * DEFAULT_MS_PER_BYTE);
        assert_eq!(t.at(999.0).unwrap().segment, 0);
        assert_eq!(t.at(1000.0).unwrap().segment, 1);
        assert_eq!(t.at(1e9).unwrap().segment, 1);
        assert_eq!(t.level(500.0), Some(1.0));
        assert_eq!(t.level(1500.0), None);
        assert_eq!(Timeline::default().at(0.0), None);
    }

    #[test]
    fn pauses_do_not_move_the_words() {
        let levels = [vec![200; 25], vec![0; 25]].concat();
        let t = Timeline::build(&doc(), &HashMap::from([(0, envelope(0, 1000, levels))]));
        assert_eq!(t.spans[0].text_fraction(500.0), 1.0);
        assert_eq!(t.spans[0].text_fraction(900.0), 1.0);
        assert!((t.spans[0].text_fraction(250.0) - 0.48).abs() < 0.03);
    }
}
