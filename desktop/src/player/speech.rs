//! The document as sentences and words, and which of them is being spoken.

use std::ops::Range;

use speakit_app::DocumentView;

use crate::timeline::Timeline;

#[derive(Clone, Debug, PartialEq)]
pub struct Sentence {
    pub id: usize,
    /// Bytes in the document's text.
    pub text: Range<usize>,
    /// Its segments, as indices into the document and the timeline.
    pub spans: Range<usize>,
    pub starts_paragraph: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speech {
    pub sentences: Vec<Sentence>,
}

/// What is being spoken: a sentence and, as an estimate, a word in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub sentence: usize,
    /// Bytes in the document's text; `None` before the first word.
    pub word: Option<Range<usize>>,
}

impl Speech {
    pub fn build(doc: &DocumentView) -> Self {
        let mut sentences: Vec<Sentence> = Vec::new();
        for (i, &(_, id, start, end, starts_paragraph)) in doc.segments.iter().enumerate() {
            match sentences.last_mut() {
                Some(s) if s.id == id => {
                    s.text.end = end;
                    s.spans.end = i + 1;
                }
                _ => sentences.push(Sentence { id, text: start..end, spans: i..i + 1, starts_paragraph }),
            }
        }
        Self { sentences }
    }

    /// The sentence that holds span `i`.
    pub fn sentence_of(&self, i: usize) -> Option<usize> {
        let next = self.sentences.partition_point(|s| s.spans.start <= i);
        next.checked_sub(1)
    }

    /// Start and end of a sentence in milliseconds.
    pub fn times(&self, sentence: usize, timeline: &Timeline) -> Option<(f32, f32)> {
        let spans = &self.sentences.get(sentence)?.spans;
        let (first, last) = (timeline.spans.get(spans.start)?, timeline.spans.get(spans.end - 1)?);
        Some((first.start_ms, last.start_ms + last.duration_ms))
    }

    pub fn spot(&self, doc: &DocumentView, timeline: &Timeline, ms: f32) -> Option<Spot> {
        let i = timeline.spans.partition_point(|s| s.start_ms <= ms).saturating_sub(1);
        let span = timeline.spans.get(i)?;
        let sentence = self.sentence_of(i)?;
        let reached = span.start + ((span.end - span.start) as f32 * span.text_fraction(ms)) as usize;
        let word = words(&doc.text, self.sentences[sentence].text.clone()).take_while(|w| w.start <= reached).last();
        Some(Spot { sentence, word })
    }

    /// Source time at which the text at byte `at` is spoken, about.
    pub fn time_of(&self, timeline: &Timeline, at: usize) -> Option<f32> {
        let next = timeline.spans.partition_point(|s| s.start <= at);
        let span = timeline.spans.get(next.checked_sub(1)?)?;
        let f = (at - span.start) as f32 / (span.end - span.start).max(1) as f32;
        Some(span.start_ms + f.min(1.0) * span.duration_ms)
    }
}

/// The words in `range`, as byte ranges of `text`.
pub fn words(text: &str, range: Range<usize>) -> impl Iterator<Item = Range<usize>> + '_ {
    let base = range.start;
    let part = text.get(range).unwrap_or("");
    part.split_whitespace().map(move |w| {
        let start = base + (w.as_ptr() as usize - part.as_ptr() as usize);
        start..start + w.len()
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn doc() -> DocumentView {
        DocumentView {
            session_id: 1,
            text: "One two, three. Four five.\nSix.".into(),
            segments: vec![(0, 0, 0, 8, true), (1, 0, 9, 15, false), (2, 1, 16, 26, false), (3, 2, 27, 31, true)],
        }
    }

    #[test]
    fn segments_join_into_sentences() {
        let s = Speech::build(&doc());
        let spans: Vec<_> = s.sentences.iter().map(|s| s.spans.clone()).collect();
        assert_eq!(spans, [0..2, 2..3, 3..4]);
        assert_eq!(s.sentences[0].text, 0..15);
        assert!(s.sentences[2].starts_paragraph && !s.sentences[1].starts_paragraph);
        assert_eq!((s.sentence_of(0), s.sentence_of(1), s.sentence_of(2)), (Some(0), Some(0), Some(1)));
    }

    #[test]
    fn the_spoken_word_follows_the_time() {
        let (d, s) = (doc(), Speech::build(&doc()));
        let t = Timeline::build(&d, &HashMap::new());
        let word = |ms: f32| s.spot(&d, &t, ms).and_then(|p| p.word).map(|w| d.text[w].to_string());
        assert_eq!(word(0.0).as_deref(), Some("One"));
        assert_eq!(word(t.spans[1].start_ms + 1.0).as_deref(), Some("three."));
        assert_eq!(s.spot(&d, &t, 1e9).unwrap().sentence, 2);
        assert_eq!(s.times(0, &t).unwrap().1, t.spans[2].start_ms);
        // Going to a word and asking what is spoken there agree.
        for (i, sentence) in s.sentences.iter().enumerate() {
            for w in words(&d.text, sentence.text.clone()) {
                let ms = s.time_of(&t, w.start).unwrap() + 30.0;
                assert_eq!(s.spot(&d, &t, ms), Some(Spot { sentence: i, word: Some(w) }));
            }
        }
        assert_eq!(Speech::default().spot(&d, &t, 0.0), None);
    }
}
