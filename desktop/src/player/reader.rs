//! The text being read, with the spoken sentence marked. It scrolls with the
//! voice until the reader scrolls it themselves. Only what is on screen is
//! laid out, so a 200,000-character text costs no more than a short one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    div, list, px, relative, AnyElement, App, Context, Entity, FocusHandle, FontWeight, HighlightStyle, Hsla,
    InteractiveText, KeyDownEvent, ListAlignment, ListOffset, ListState, Pixels, Role, SharedString, StyledText,
    Subscription, TextLayout, Window,
};
use speakit_app::DocumentView;

use super::motion::Spring;
use super::speech::Speech;
use crate::state::State;
use crate::theme::Theme;

/// A paragraph longer than this is laid out in pieces.
const PIECE: usize = 1_400;
/// Where on the page the spoken sentence is kept.
const LINE_OF_SIGHT: f32 = 0.36;

/// Strength of the sentences around the spoken one in the listening view.
pub const STAGE_REST: f32 = 0.66;

/// Text laid out as one element.
#[derive(Clone, Debug, PartialEq)]
struct Block {
    text: SharedString,
    /// Place of its first sentence in the document.
    first: usize,
    /// Each sentence's bytes in `text`.
    sentences: Vec<Range<usize>>,
    starts_paragraph: bool,
}

/// `apart` gives every sentence its own block.
fn blocks(doc: &DocumentView, speech: &Speech, apart: bool) -> Vec<Block> {
    let mut out = Vec::new();
    let mut from = 0;
    let all = &speech.sentences;
    while from < all.len() {
        let start = all[from].text.start;
        let mut to = from + 1;
        while !apart && to < all.len() && !all[to].starts_paragraph && all[to].text.end - start <= PIECE {
            to += 1;
        }
        let raw = doc.text.get(start..all[to - 1].text.end).unwrap_or("");
        out.push(Block {
            // Same length in bytes, so the ranges stay valid.
            text: raw.replace(['\n', '\r', '\t'], " ").into(),
            first: from,
            sentences: all[from..to].iter().map(|s| s.text.start - start..s.text.end - start).collect(),
            starts_paragraph: from == 0 || all[from].starts_paragraph,
        });
        from = to;
    }
    out
}

/// The block that holds a sentence.
fn block_of(blocks: &[Block], sentence: usize) -> Option<usize> {
    blocks.partition_point(|b| b.first <= sentence).checked_sub(1)
}

/// Whether the page follows the voice, and whether it may again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Follow {
    /// The setting: scroll with the voice at all.
    wanted: bool,
    /// The reader scrolled away.
    away: bool,
}

impl Follow {
    fn on(self) -> bool {
        self.wanted && !self.away
    }
    fn scrolled(&mut self) {
        self.away = true;
    }
    fn back(&mut self) {
        (self.wanted, self.away) = (true, false);
    }
    /// The setting changed, or another text began.
    fn restart(&mut self, wanted: bool) {
        (self.wanted, self.away) = (wanted, false);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// In the floating player: the reading font at the chosen size.
    Page,
    /// The listening view: large, one sentence apart from the next.
    Stage,
}

pub struct Reader {
    state: Entity<State>,
    style: Style,
    session: Option<u64>,
    blocks: Rc<Vec<Block>>,
    list: ListState,
    layouts: Rc<RefCell<HashMap<usize, TextLayout>>>,
    current: Option<usize>,
    follow: Follow,
    /// Distance still to scroll.
    scroll: Spring,
    aiming: bool,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl Reader {
    pub fn new(style: Style, cx: &mut Context<Self>) -> Self {
        let state = State::entity(cx);
        let wanted = state.read(cx).settings.follow_reading;
        Self {
            _subscription: cx.observe(&state, |this, _, cx| this.sync(cx)),
            state,
            style,
            session: None,
            blocks: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            layouts: Rc::default(),
            current: None,
            follow: Follow { wanted, away: false },
            scroll: Spring::smooth(0.0),
            aiming: false,
            focus: cx.focus_handle(),
        }
    }

    pub fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    /// Takes over a new text, sentence, or setting. Cheap when none changed.
    pub fn sync(&mut self, cx: &mut Context<Self>) {
        let s = self.state.read(cx);
        let wanted = s.settings.follow_reading;
        let session = s.document.as_ref().map(|d| d.session_id);
        if session != self.session {
            self.session = session;
            self.blocks = match &s.document {
                Some(doc) => Rc::new(blocks(doc, &s.speech, self.style == Style::Stage)),
                None => Rc::default(),
            };
            self.layouts.borrow_mut().clear();
            self.list.reset(self.blocks.len());
            self.current = None;
            self.follow.restart(wanted);
        }
        if wanted != self.follow.wanted {
            self.follow.restart(wanted);
        }
        // The engine knows the sentence; times are estimates until it is spoken.
        let spoken = s.snapshot.sentence_id.filter(|_| s.active() && Some(s.snapshot.session_id) == session);
        let current = spoken.and_then(|id| s.speech.sentences.iter().position(|x| x.id == id));
        if current != self.current {
            self.current = current;
            self.aiming = self.follow.on();
            cx.notify();
        }
    }

    /// Scrolls to the spoken sentence and stays with it.
    pub fn return_to_voice(&mut self, cx: &mut Context<Self>) {
        self.follow.back();
        self.aiming = true;
        cx.notify();
    }

    /// Shows the spoken sentence without a scroll, for a page that opens.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        if let Some(block) = self.current.and_then(|c| block_of(&self.blocks, c)) {
            self.list.scroll_to(ListOffset { item_ix: block.saturating_sub(1), offset_in_item: px(0.) });
        }
        self.follow.away = false;
        self.aiming = true;
        cx.notify();
    }

    /// Works out how far the spoken sentence is from its place. Its layout is
    /// known only after it was drawn once.
    fn aim(&mut self) -> Option<()> {
        let sentence = self.current?;
        let block = block_of(&self.blocks, sentence)?;
        let page = self.list.viewport_bounds();
        if page.size.height <= px(0.) {
            return None;
        }
        if self.list.bounds_for_item(block).is_none() {
            // Far away: go there first, then settle.
            self.list.scroll_to(ListOffset { item_ix: block, offset_in_item: px(0.) });
            return None;
        }
        let at = self.blocks[block].sentences.get(sentence - self.blocks[block].first)?.start;
        let layouts = self.layouts.borrow();
        let y = layouts.get(&block)?.position_for_index(at)?.y;
        let distance = y - (page.top() + page.size.height * LINE_OF_SIGHT);
        self.scroll.jump(0.0);
        self.scroll.target = f32::from(distance);
        Some(())
    }

    /// Moves the page; `true` while it needs another frame.
    fn step(&mut self, still: bool) -> bool {
        if !self.follow.on() {
            self.aiming = false;
            self.scroll.jump(0.0);
            return false;
        }
        if self.aiming && self.aim().is_some() {
            self.aiming = false;
        }
        if self.scroll.moving() {
            let before = self.scroll.value;
            self.scroll.tick(still);
            self.list.scroll_by(px(self.scroll.value - before));
        }
        self.aiming || self.scroll.moving()
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(now) = self.current else { return };
        let to = match event.keystroke.key.as_str() {
            "up" => now.saturating_sub(1),
            "down" => now + 1,
            _ => return,
        };
        cx.stop_propagation();
        State::act(cx, |s, cx| s.seek_sentence(to, cx));
        self.return_to_voice(cx);
    }

    fn block(&self, i: usize, look: &Rc<Look>, cx: &App) -> AnyElement {
        let block = &self.blocks[i];
        let mut marks: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        let spoken = self.current.and_then(|c| c.checked_sub(block.first)).and_then(|n| block.sentences.get(n));
        if let Some(range) = spoken {
            marks.push((range.clone(), look.spoken));
        }
        let text = StyledText::new(block.text.clone()).with_highlights(marks);
        self.layouts.borrow_mut().insert(i, text.layout().clone());
        let first = block.first;
        let reader = self.state.clone();
        let clickable = InteractiveText::new(("block", i), text).on_click(block.sentences.clone(), move |n, _, cx| {
            reader.update(cx, |s, cx| s.seek_sentence(first + n, cx));
        });
        let gap = if block.starts_paragraph && i > 0 { look.gap } else { look.between };
        let _ = cx;
        div()
            .w_full()
            .px(look.side)
            .pt(if i == 0 { look.top } else { gap })
            .when(i + 1 == self.blocks.len(), |d| d.pb(look.bottom))
            .cursor_pointer()
            .opacity(look.presence.get(&i).copied().unwrap_or(1.0))
            .child(div().max_w(look.column).mx_auto().child(clickable))
            .into_any_element()
    }
}

/// How visible a block is that is leaving the page: a sentence cut off by
/// the edge fades instead.
fn presence(block: (f32, f32), page: (f32, f32)) -> f32 {
    let tall = (block.1 - block.0).clamp(1.0, 160.0);
    let inside = (block.1 - page.0).min(page.1 - block.0);
    (inside / tall).clamp(0.0, 1.0).powf(1.5)
}

struct Look {
    /// Visibility by block; one not listed is fully there.
    presence: HashMap<usize, f32>,
    spoken: HighlightStyle,
    side: Pixels,
    top: Pixels,
    bottom: Pixels,
    /// Space before a paragraph, and before a block that continues one.
    gap: Pixels,
    between: Pixels,
    column: Pixels,
}

impl Render for Reader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        if self.step(cx.reduce_motion()) {
            window.request_animation_frame();
        }
        let s = &self.state.read(cx).settings;
        let page_height = window.viewport_size().height;
        let family = if s.reading_font == "sans" { t.font.clone() } else { t.serif.clone() };
        let stage = self.style == Style::Stage;
        let points = if stage {
            // Follows the chosen size, larger, and the window.
            (f32::from(window.viewport_size().width) * 0.03).clamp(24.0, 40.0) * s.reading_font_size as f32 / 18.0
        } else {
            s.reading_font_size as f32
        };
        // As the page was drawn last; it is drawn again while it moves.
        let page = self.list.viewport_bounds();
        let top = self.list.logical_scroll_top().item_ix;
        let presence = (top..self.blocks.len())
            .map_while(|i| self.list.bounds_for_item(i).filter(|b| stage && b.top() < page.bottom()).map(|b| (i, b)))
            .map(|(i, b)| {
                let edges = |b: gpui::Bounds<Pixels>| (f32::from(b.top()), f32::from(b.bottom()));
                (i, presence(edges(b), edges(page)))
            })
            .collect();
        let white = |a: f32| Hsla { h: 0.0, s: 0.0, l: 1.0, a };
        let look = Rc::new(if stage {
            Look {
                presence,
                spoken: HighlightStyle { color: Some(white(1.0)), ..Default::default() },
                side: px(48.),
                top: page_height * 0.3,
                bottom: page_height * 0.5,
                gap: px(points * 1.3),
                between: px(points * 0.5),
                column: px(820.),
            }
        } else {
            Look {
                presence,
                spoken: HighlightStyle {
                    color: Some(t.ink.into()),
                    background_color: Some(t.tint(if t.dark { 0.28 } else { 0.16 }).into()),
                    ..Default::default()
                },
                side: px(20.),
                top: px(12.),
                bottom: px(80.),
                gap: px(points * 0.8),
                between: px(0.),
                column: px(680.),
            }
        });
        let rest: Hsla = if stage { white(STAGE_REST) } else { Hsla::from(t.ink).opacity(0.86) };
        let list_view = list(self.list.clone(), cx.processor(move |this: &mut Self, i: usize, _, cx| this.block(i, &look, cx)))
            .size_full();
        div()
            .id("reader")
            .role(Role::Document)
            .aria_label("Text being read. Up and Down move by sentence.")
            .track_focus(&self.focus)
            .tab_index(0)
            .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .on_scroll(cx.listener(|this, _, _, cx| {
                this.follow.scrolled();
                cx.notify();
            }))
            .relative()
            .size_full()
            .font_family(family)
            .text_size(px(points))
            .line_height(relative(if stage { 1.32 } else { 1.55 }))
            .when(stage, |d| d.font_weight(FontWeight::SEMIBOLD))
            .text_color(rest)
            .child(list_view)
            .when(self.follow.away && self.current.is_some(), |d| {
                d.child(
                    div().absolute().bottom_3().w_full().flex().justify_center().child(
                        div()
                            .id("return")
                            .role(Role::Button)
                            .aria_label("Back to the current sentence")
                            .tab_index(0)
                            .px_4()
                            .py_1p5()
                            .rounded_full()
                            .border_2()
                            .border_color(gpui::transparent_black())
                            .focus_visible(|s| s.border_color(t.ink))
                            .shadow_md()
                            .font_family(t.font.clone())
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(relative(1.4))
                            .cursor_pointer()
                            .map(|d| {
                                if stage {
                                    d.bg(white(1.0)).text_color(t.look.accent(false))
                                } else {
                                    d.bg(t.accent).text_color(t.on_accent)
                                }
                            })
                            .hover(|s| s.opacity(0.9))
                            .child("Back to the current sentence")
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| this.return_to_voice(cx))),
                    ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(parts: &[(&str, bool)]) -> DocumentView {
        let mut text = String::new();
        let mut segments = Vec::new();
        for (i, (part, paragraph)) in parts.iter().enumerate() {
            if i > 0 {
                text.push(if *paragraph { '\n' } else { ' ' });
            }
            segments.push((i, i, text.len(), text.len() + part.len(), *paragraph));
            text.push_str(part);
        }
        DocumentView { session_id: 1, text, segments }
    }

    #[test]
    fn paragraphs_become_blocks_with_their_sentences() {
        let d = doc(&[("One.", true), ("Zwölf.", false), ("Three.", true)]);
        let speech = Speech::build(&d);
        let b = blocks(&d, &speech, false);
        assert_eq!(b.iter().map(|b| b.text.as_ref()).collect::<Vec<_>>(), ["One. Zwölf.", "Three."]);
        assert_eq!(&b[0].text[b[0].sentences[1].clone()], "Zwölf.");
        assert_eq!((block_of(&b, 0), block_of(&b, 1), block_of(&b, 2)), (Some(0), Some(0), Some(1)));
        assert_eq!(blocks(&d, &speech, true).len(), 3);
        assert_eq!(block_of(&[], 0), None);
    }

    #[test]
    fn a_long_paragraph_is_laid_out_in_pieces() {
        let sentence = "This sentence is repeated many times over.";
        let parts: Vec<_> = (0..4_700).map(|i| (sentence, i == 0)).collect();
        let d = doc(&parts);
        assert!(d.text.len() > 200_000);
        let b = blocks(&d, &Speech::build(&d), false);
        assert!(b.iter().all(|b| b.text.len() <= PIECE));
        assert_eq!(b.iter().map(|b| b.sentences.len()).sum::<usize>(), 4_700);
        assert!(b.iter().skip(1).all(|b| !b.starts_paragraph));
    }

    #[test]
    fn a_sentence_fades_as_it_leaves_the_page() {
        let page = (100.0, 700.0);
        assert_eq!(presence((300.0, 340.0), page), 1.0);
        assert_eq!(presence((80.0, 120.0), page), 0.5f32.powf(1.5));
        assert_eq!(presence((690.0, 730.0), page), 0.25f32.powf(1.5));
        assert_eq!(presence((20.0, 60.0), page), 0.0);
        assert_eq!(presence((0.0, 900.0), page), 1.0, "a sentence taller than the page stays");
    }

    #[test]
    fn scrolling_away_stops_following_until_asked_back() {
        let mut f = Follow { wanted: true, away: false };
        assert!(f.on());
        f.scrolled();
        assert!(!f.on());
        f.back();
        assert!(f.on());
        f.restart(false);
        assert!(!f.on());
        f.back();
        assert!(f.on(), "asking for it wins over the setting");
    }
}
