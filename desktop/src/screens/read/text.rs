//! The text being read, cut into the pieces the reading view draws.

use std::ops::Range;

use gpui::SharedString;
use speakit_app::DocumentView;

/// Paragraphs longer than this are drawn in pieces, cut between sentences,
/// so one endless paragraph does not have to be laid out whole.
const PIECE: usize = 2_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Sentence {
    pub id: usize,
    pub first_segment: usize,
    /// Byte range in the piece's text.
    pub range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub text: SharedString,
    pub sentences: Vec<Sentence>,
    /// False when it continues the paragraph above it.
    pub starts_paragraph: bool,
}

pub fn pieces(doc: &DocumentView) -> Vec<Piece> {
    struct Open {
        text: String,
        sentences: Vec<Sentence>,
        starts_paragraph: bool,
    }
    let mut out: Vec<Piece> = Vec::new();
    let mut open: Option<Open> = None;
    let close = |open: &mut Option<Open>, out: &mut Vec<Piece>| {
        if let Some(o) = open.take() {
            out.push(Piece { text: o.text.into(), sentences: o.sentences, starts_paragraph: o.starts_paragraph });
        }
    };
    for &(segment, sentence, start, end, starts_paragraph) in &doc.segments {
        let part = doc.text.get(start..end).unwrap_or_default();
        let continues = open.as_ref().and_then(|o| o.sentences.last()).is_some_and(|s| s.id == sentence);
        if !continues && (starts_paragraph || open.as_ref().is_some_and(|o| o.text.len() > PIECE)) {
            close(&mut open, &mut out);
        }
        let o = open.get_or_insert_with(|| Open {
            text: String::new(),
            sentences: Vec::new(),
            starts_paragraph: starts_paragraph || out.is_empty(),
        });
        if !o.text.is_empty() {
            o.text.push(' ');
        }
        let from = o.text.len();
        // One laid-out piece is one paragraph; single line breaks are spaces.
        o.text.extend(part.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }));
        let to = o.text.len();
        match o.sentences.last_mut() {
            Some(s) if s.id == sentence => s.range.end = to,
            _ => o.sentences.push(Sentence { id: sentence, first_segment: segment, range: from..to }),
        }
    }
    close(&mut open, &mut out);
    out
}

/// The piece and the place in it that hold a sentence.
pub fn find(pieces: &[Piece], sentence: usize) -> Option<(usize, usize)> {
    let next = pieces.partition_point(|p| p.sentences.first().is_some_and(|s| s.id <= sentence));
    let piece = next.checked_sub(1)?;
    let place = pieces[piece].sentences.iter().position(|s| s.id == sentence)?;
    Some((piece, place))
}

/// The first segment of the sentence `by` places after (or before) `sentence`.
pub fn neighbour(pieces: &[Piece], sentence: usize, by: isize) -> Option<usize> {
    let (piece, place) = find(pieces, sentence)?;
    let found = if by >= 0 {
        pieces[piece..].iter().flat_map(|p| &p.sentences).nth(place + by as usize)
    } else {
        let after = pieces[piece].sentences.len() - place - 1;
        pieces[..=piece].iter().rev().flat_map(|p| p.sentences.iter().rev()).nth(after + by.unsigned_abs())
    };
    found.map(|s| s.first_segment)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str, segments: &[(usize, &str, bool)]) -> DocumentView {
        let mut at = 0;
        let segments = segments
            .iter()
            .enumerate()
            .map(|(i, &(sentence, part, para))| {
                let start = at + text[at..].find(part).expect("part is in the text");
                at = start + part.len();
                (i, sentence, start, at, para)
            })
            .collect();
        DocumentView { session_id: 1, text: text.into(), segments }
    }

    #[test]
    fn sentences_join_their_segments_and_keep_their_paragraphs() {
        let d = doc(
            "One, two. Three.\n\nÉté: four.",
            &[(0, "One,", true), (0, "two.", false), (1, "Three.", false), (2, "Été: four.", true)],
        );
        let p = pieces(&d);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].text, "One, two. Three.");
        assert_eq!(p[0].sentences.len(), 2);
        assert_eq!(p[0].sentences[1], Sentence { id: 1, first_segment: 2, range: 10..16 });
        assert_eq!(&p[1].text[p[1].sentences[0].range.clone()], "Été: four.");
        assert!(p[0].starts_paragraph && p[1].starts_paragraph);
        assert_eq!(find(&p, 1), Some((0, 1)));
        assert_eq!(find(&p, 2), Some((1, 0)));
        assert_eq!(find(&p, 9), None);
        assert_eq!(find(&[], 0), None);
    }

    #[test]
    fn neighbours_cross_paragraphs_and_stop_at_the_ends() {
        let d = doc("A. B.\n\nC. D.", &[(0, "A.", true), (1, "B.", false), (2, "C.", true), (3, "D.", false)]);
        let p = pieces(&d);
        assert_eq!(neighbour(&p, 1, 1), Some(2));
        assert_eq!(neighbour(&p, 2, -1), Some(1));
        assert_eq!(neighbour(&p, 3, -3), Some(0));
        assert_eq!(neighbour(&p, 0, -1), None);
        assert_eq!(neighbour(&p, 3, 1), None);
    }

    #[test]
    fn an_endless_paragraph_is_cut_between_sentences() {
        let text = "This is a sentence of some length.".to_string() + &" This is a sentence of some length.".repeat(999);
        let segments = (0..1000).map(|i| (i, i, i * 35, i * 35 + 34, i == 0)).collect();
        let p = pieces(&DocumentView { session_id: 1, text, segments });
        assert!(p.len() > 10);
        assert!(p.iter().all(|p| p.text.len() < PIECE + 100 && p.text.ends_with('.')));
        assert_eq!(p.iter().filter(|p| p.starts_paragraph).count(), 1);
        assert_eq!(p.iter().map(|p| p.sentences.len()).sum::<usize>(), 1000);
        for id in 0..1000 {
            let (piece, place) = find(&p, id).unwrap();
            assert_eq!(p[piece].sentences[place].id, id);
        }
    }
}
