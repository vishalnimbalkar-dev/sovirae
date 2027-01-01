//! What the Studio does with a script, without any interface: paragraphs,
//! which recording belongs to which, and what to record next.

use speakit_app::studio::{preview_count, split_paragraphs};
use speakit_app::{Generated, ParagraphStatus};

pub const MAX_CHARS: usize = 200_000;

/// The script as it is saved: one blank line between paragraphs. Empty
/// paragraphs exist only while editing.
pub fn joined<'a>(paragraphs: impl IntoIterator<Item = &'a str>) -> String {
    let kept: Vec<&str> = paragraphs.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect();
    kept.join("\n\n")
}

/// Text with line breaks put into the middle of a paragraph. Gives the
/// paragraphs that replace it and where the caret goes: (paragraph, byte).
pub fn broken_up(before: &str, inserted: &str, after: &str) -> (Vec<String>, (usize, usize)) {
    let inserted = inserted.replace("\r\n", "\n").replace('\r', "\n");
    if !inserted.contains('\n') {
        let text = format!("{before}{inserted}{after}");
        return (vec![text], (0, before.len() + inserted.len()));
    }
    let mut parts = split_paragraphs(&inserted);
    // A break at either end keeps the text around it separate.
    let starts = inserted.trim_start_matches([' ', '\t']).starts_with('\n') || parts.is_empty();
    let ends = inserted.trim_end_matches([' ', '\t']).ends_with('\n');
    if starts {
        parts.insert(0, String::new());
    }
    if ends {
        parts.push(String::new());
    }
    parts[0].insert_str(0, before);
    let last = parts.len() - 1;
    let caret = (last, parts[last].len());
    parts[last].push_str(after);
    (parts, caret)
}

/// Paragraph and byte within it.
pub type Caret = (usize, usize);

/// Splits, joins, and pastes that can be taken back. Typing is not here: each
/// paragraph's editor remembers its own. The items keep their editors, so
/// typing from before a split can still be undone after the split is.
///
/// Typing never changes how many paragraphs there are, so positions stay
/// right as long as the steps are taken back in order.
pub struct History<T> {
    undo: Vec<Change<T>>,
    redo: Vec<Change<T>>,
}

struct Change<T> {
    at: usize,
    /// Paragraphs from `at` on that belong to this step now.
    count: usize,
    /// What was there on the other side of the step, and the caret with it.
    other: Vec<T>,
    caret: Caret,
}

/// What a step did to the list: this range became so many paragraphs.
#[derive(Debug, PartialEq, Eq)]
pub struct Replaced {
    pub old: std::ops::Range<usize>,
    pub count: usize,
    pub caret: Caret,
}

const STEPS: usize = 100;

impl<T> Default for History<T> {
    fn default() -> Self {
        Self { undo: Vec::new(), redo: Vec::new() }
    }
}

impl<T> History<T> {
    /// Replaces a range and remembers how to take it back. `caret` is where
    /// the caret was before.
    pub fn replace(&mut self, items: &mut Vec<T>, old: std::ops::Range<usize>, new: Vec<T>, caret: Caret) {
        let (at, count) = (old.start, new.len());
        let other = items.splice(old, new).collect();
        self.undo.push(Change { at, count, other, caret });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Typing after an undo makes the undone steps meaningless.
    pub fn typed(&mut self) {
        self.redo.clear();
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, items: &mut Vec<T>, caret: Caret) -> Option<Replaced> {
        Self::step(&mut self.undo, &mut self.redo, items, caret)
    }

    pub fn redo(&mut self, items: &mut Vec<T>, caret: Caret) -> Option<Replaced> {
        Self::step(&mut self.redo, &mut self.undo, items, caret)
    }

    /// Swaps the paragraphs, as they are now, with the other side's.
    fn step(from: &mut Vec<Change<T>>, to: &mut Vec<Change<T>>, items: &mut Vec<T>, caret: Caret) -> Option<Replaced> {
        let c = from.pop()?;
        let (old, count) = (c.at..c.at + c.count, c.other.len());
        let other = items.splice(old.clone(), c.other).collect();
        to.push(Change { at: c.at, count, other, caret });
        Some(Replaced { old, count, caret: c.caret })
    }
}

/// Why a recording no longer matches its paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Edited,
    Voice,
    Iteration,
}

/// The recording that belongs to a paragraph of the script. Numbers are
/// positions in the recorded paragraphs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Take {
    None,
    Waiting,
    Recording,
    Failed(String),
    Ready(usize),
    Old(usize, Why),
}

impl Take {
    pub fn recorded(&self) -> Option<usize> {
        match self {
            Take::Ready(i) | Take::Old(i, _) => Some(*i),
            _ => None,
        }
    }
}

/// Recordings are matched by text, as the recorder itself reuses them, so a
/// paragraph keeps its recording when others are added or moved.
pub fn takes(paragraphs: &[String], g: Option<&Generated>, iteration: u32, voice: Option<&str>) -> Vec<Take> {
    let Some(g) = g else { return vec![Take::None; paragraphs.len()] };
    let other = if g.version != iteration {
        Some(Why::Iteration)
    } else if voice != Some(g.voice.as_str()) {
        Some(Why::Voice)
    } else {
        None
    };
    let mut used = vec![false; g.paragraphs.len()];
    let mut out: Vec<Option<Take>> = paragraphs
        .iter()
        .map(|text| {
            let text = text.trim();
            let i = g.paragraphs.iter().enumerate().position(|(i, q)| !used[i] && !text.is_empty() && q.text == text)?;
            used[i] = true;
            let q = &g.paragraphs[i];
            let planned = g.running && (g.accepted || i < g.preview_count);
            Some(match (q.status, other) {
                (ParagraphStatus::Ready, Some(why)) => Take::Old(i, why),
                (ParagraphStatus::Ready, None) => Take::Ready(i),
                (_, Some(_)) => Take::None,
                (ParagraphStatus::Generating, None) => Take::Recording,
                (ParagraphStatus::Failed, None) => Take::Failed(q.error.clone().unwrap_or_else(|| "It could not be recorded.".into())),
                (ParagraphStatus::Pending, None) => if planned { Take::Waiting } else { Take::None },
            })
        })
        .collect();
    for (i, take) in out.iter_mut().enumerate() {
        let edited = take.is_none()
            && !paragraphs[i].trim().is_empty()
            && g.paragraphs.get(i).is_some_and(|q| !used[i] && q.status == ParagraphStatus::Ready);
        if edited {
            *take = Some(Take::Old(i, other.unwrap_or(Why::Edited)));
        }
    }
    out.into_iter().map(|t| t.unwrap_or(Take::None)).collect()
}

/// What the bar under the script offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Write,
    ChooseVoice,
    /// Nothing usable yet. The reason says why an existing recording is not.
    First(Option<Why>),
    /// The first part has to be recorded again before it can be accepted.
    FirstAgain,
    /// The first part is ready to be heard and accepted.
    Accept,
    /// Edited after accepting; this many paragraphs need a new recording.
    Changed(usize),
    /// Failed or stopped; this many paragraphs have no recording.
    Missing(usize),
    Done,
    /// Recording this paragraph out of so many; `None` while starting.
    Busy(Option<(usize, usize)>),
}

pub fn step(paragraphs: &[String], g: Option<&Generated>, iteration: u32, voice: Option<&str>) -> Step {
    if let Some(g) = g.filter(|g| g.running) {
        let now = g.paragraphs.iter().position(|q| q.status == ParagraphStatus::Generating);
        return Step::Busy(now.map(|i| (i + 1, g.paragraphs.len())));
    }
    let written: Vec<String> = paragraphs.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    if written.is_empty() {
        return Step::Write;
    }
    let Some(voice) = voice else { return Step::ChooseVoice };
    let Some(g) = g else { return Step::First(None) };
    if g.version != iteration {
        return Step::First(Some(Why::Iteration));
    }
    if g.voice != voice {
        return Step::First(Some(Why::Voice));
    }
    let takes = takes(&written, Some(g), iteration, Some(voice));
    let ready = |t: &Take| matches!(t, Take::Ready(_));
    let missing = takes.iter().filter(|t| !ready(t)).count();
    let same = written.len() == g.paragraphs.len() && written.iter().zip(&g.paragraphs).all(|(t, q)| *t == q.text);
    if missing == 0 && same {
        return Step::Done;
    }
    if !g.accepted {
        return if takes[..preview_count(&written)].iter().all(ready) { Step::Accept } else { Step::FirstAgain };
    }
    if same { Step::Missing(missing) } else { Step::Changed(missing) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speakit_app::Paragraph;

    fn recorded(texts: &[&str], accepted: bool, ready: usize) -> Generated {
        Generated {
            version: 1,
            voice: "v".into(),
            paragraphs: texts
                .iter()
                .enumerate()
                .map(|(index, t)| Paragraph {
                    index,
                    text: t.to_string(),
                    preview: t.to_string(),
                    chars: t.len(),
                    status: if index < ready { ParagraphStatus::Ready } else { ParagraphStatus::Pending },
                    file: None,
                    duration_ms: 1000,
                    skipped_markers: 0,
                    error: None,
                })
                .collect(),
            preview_count: 3.min(texts.len()),
            accepted,
            running: false,
            error: None,
        }
    }

    fn list(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|t| t.to_string()).collect()
    }

    #[test]
    fn enter_splits_and_paste_brings_paragraphs() {
        assert_eq!(broken_up("One", "\n", "two"), (list(&["One", "two"]), (1, 0)));
        assert_eq!(broken_up("One", "\n", ""), (list(&["One", ""]), (1, 0)));
        assert_eq!(broken_up("", "\n", "One"), (list(&["", "One"]), (1, 0)));
        assert_eq!(broken_up("a ", "b", " c"), (list(&["a b c"]), (0, 3)));
        assert_eq!(broken_up("a ", "b\n\nc\nd\n\ne", " f"), (list(&["a b", "c d", "e f"]), (2, 1)));
        assert_eq!(broken_up("", "b\r\nc\r\n", ""), (list(&["b", "c", ""]), (2, 0)));
        assert_eq!(broken_up("x", "\n\nb", "y"), (list(&["x", "by"]), (1, 1)));
    }

    #[test]
    fn splits_and_joins_can_be_taken_back() {
        let mut items = list(&["a", "one two", "z"]);
        let mut h = History::default();
        h.replace(&mut items, 1..2, list(&["one", "two"]), (1, 4));
        h.replace(&mut items, 2..4, list(&["twoz"]), (3, 0));
        assert_eq!(items, ["a", "one", "twoz"]);
        // Typing elsewhere in between is not lost.
        items[0].push('!');
        assert_eq!(h.undo(&mut items, (0, 2)), Some(Replaced { old: 2..3, count: 2, caret: (3, 0) }));
        assert_eq!(items, ["a!", "one", "two", "z"]);
        items[1].push('?');
        assert_eq!(h.undo(&mut items, (1, 4)), Some(Replaced { old: 1..3, count: 1, caret: (1, 4) }));
        assert_eq!(items, ["a!", "one two", "z"]);
        assert_eq!(h.undo(&mut items, (0, 0)), None);
        // Redo brings back the text as it was when it was taken back.
        assert_eq!(h.redo(&mut items, (1, 4)).unwrap().caret, (1, 4));
        assert_eq!(items, ["a!", "one?", "two", "z"]);
        assert_eq!(h.redo(&mut items, (0, 0)).unwrap().caret, (0, 2));
        assert_eq!(items, ["a!", "one?", "twoz"]);
        h.undo(&mut items, (0, 0));
        h.typed();
        assert_eq!(h.redo(&mut items, (0, 0)), None);
        for _ in 0..STEPS + 5 {
            h.replace(&mut items, 0..1, list(&["x"]), (0, 0));
        }
        assert_eq!(std::iter::from_fn(|| h.undo(&mut items, (0, 0))).count(), STEPS);
    }

    #[test]
    fn the_saved_script_reads_back_the_same() {
        let text = joined(["One. ", "", "  Two\u{a0}é", "Three"]);
        assert_eq!(text, "One.\n\nTwo\u{a0}é\n\nThree");
        assert_eq!(split_paragraphs(&text), ["One.", "Two\u{a0}é", "Three"]);
        assert_eq!(joined([""]), "");
    }

    #[test]
    fn recordings_follow_their_text() {
        let g = recorded(&["a", "b", "c"], true, 3);
        let t = |p: &[&str]| takes(&list(p), Some(&g), 1, Some("v"));
        assert_eq!(t(&["new", "a", "b", "c"]), [Take::None, Take::Ready(0), Take::Ready(1), Take::Ready(2)]);
        assert_eq!(t(&["a", "B!", "c"]), [Take::Ready(0), Take::Old(1, Why::Edited), Take::Ready(2)]);
        assert_eq!(t(&["a", "", "b"]), [Take::Ready(0), Take::None, Take::Ready(1)]);
        assert_eq!(takes(&list(&["a"]), Some(&g), 2, Some("v")), [Take::Old(0, Why::Iteration)]);
        assert_eq!(takes(&list(&["a"]), Some(&g), 1, Some("w")), [Take::Old(0, Why::Voice)]);
        assert_eq!(takes(&list(&["a"]), None, 1, None), [Take::None]);
    }

    #[test]
    fn the_same_text_twice_uses_both_recordings() {
        let g = recorded(&["a", "a"], true, 2);
        assert_eq!(takes(&list(&["a", "a", "a"]), Some(&g), 1, Some("v")), [Take::Ready(0), Take::Ready(1), Take::None]);
    }

    #[test]
    fn the_next_step_follows_the_recording() {
        let five = ["a", "b", "c", "d", "e"];
        let s = |p: &[&str], g: Option<&Generated>| step(&list(p), g, 1, Some("v"));
        assert_eq!(s(&["", " "], None), Step::Write);
        assert_eq!(step(&list(&["a"]), None, 1, None), Step::ChooseVoice);
        assert_eq!(s(&five, None), Step::First(None));
        assert_eq!(s(&five, Some(&recorded(&five, false, 3))), Step::Accept);
        assert_eq!(s(&five, Some(&recorded(&five, false, 2))), Step::FirstAgain);
        assert_eq!(s(&["x", "b", "c", "d", "e"], Some(&recorded(&five, false, 3))), Step::FirstAgain);
        // Editing the rest does not take back a good first part.
        assert_eq!(s(&["a", "b", "c", "x", "e"], Some(&recorded(&five, false, 3))), Step::Accept);
        assert_eq!(s(&five, Some(&recorded(&five, true, 4))), Step::Missing(1));
        assert_eq!(s(&five, Some(&recorded(&five, true, 5))), Step::Done);
        assert_eq!(s(&["a", "x", "c", "d", "y"], Some(&recorded(&five, true, 5))), Step::Changed(2));
        assert_eq!(s(&["a", "b"], Some(&recorded(&five, true, 5))), Step::Changed(0));
        assert_eq!(step(&list(&five), Some(&recorded(&five, true, 5)), 2, Some("v")), Step::First(Some(Why::Iteration)));
        // A script that fits in the first part needs no accepting.
        assert_eq!(s(&["a"], Some(&recorded(&["a"], false, 1))), Step::Done);
        let mut busy = recorded(&five, true, 2);
        busy.running = true;
        busy.paragraphs[2].status = ParagraphStatus::Generating;
        assert_eq!(s(&five, Some(&busy)), Step::Busy(Some((3, 5))));
    }
}
