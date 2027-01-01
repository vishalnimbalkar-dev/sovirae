//! The reading view: the text being read, with the current sentence marked
//! and kept in sight.

use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    div, list, px, relative, Context, Entity, FocusHandle, HighlightStyle, Hsla, InteractiveText, KeyDownEvent,
    ListAlignment, ListOffset, ListState, Role, StyledText, Subscription, TextLayout, Window,
};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::Sizable as _;

use super::text::{find, neighbour, pieces, Piece};
use crate::state::State;
use crate::theme::Theme;
use crate::ui;

/// Where the current sentence rests, from the top of the view.
const REST: f32 = 0.32;
/// The sentence may drift this far, in parts of the view's height, before
/// the text moves: short sentences do not make it twitch.
const SLACK: f32 = 0.16;

pub struct Follow {
    session: u64,
    pieces: Rc<Vec<Piece>>,
    list: ListState,
    current: Option<usize>,
    following: bool,
    /// Pixels still to scroll, and when the last part was scrolled.
    glide: Option<(f32, Instant)>,
    /// The current sentence moved; look up where it is once it is drawn.
    seek: bool,
    look: Option<(f32, bool)>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl Follow {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = State::entity(cx);
        let mut this = Self {
            session: 0,
            pieces: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            current: None,
            following: true,
            glide: None,
            seek: false,
            look: None,
            focus: cx.focus_handle(),
            _subscription: cx.observe(&state, |this: &mut Self, state, cx| this.sync(&state, cx)),
        };
        this.sync(&state, cx);
        this
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
    }

    fn sync(&mut self, state: &Entity<State>, cx: &mut Context<Self>) {
        let s = state.read(cx);
        let Some(doc) = s.document.clone() else { return };
        let mut changed = false;
        if doc.session_id != self.session {
            self.session = doc.session_id;
            self.pieces = Rc::new(pieces(&doc));
            self.list.reset(self.pieces.len());
            self.current = None;
            self.following = s.settings.follow_reading;
            self.glide = None;
            changed = true;
        }
        let look = (s.settings.reading_font_size as f32, s.settings.reading_font == "sans");
        if self.look != Some(look) {
            self.look = Some(look);
            self.list.remeasure();
            self.seek = self.following;
            changed = true;
        }
        let now = if s.snapshot.session_id == self.session { s.snapshot.sentence_id } else { None };
        if now != self.current && now.is_some() {
            self.current = now;
            self.seek = self.following;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn jump(&mut self, segment: usize, cx: &mut Context<Self>) {
        State::act(cx, |s, cx| s.control("seekSegment", Some(segment as f64), cx));
        self.resume(cx);
    }

    fn resume(&mut self, cx: &mut Context<Self>) {
        self.following = true;
        self.seek = true;
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.following {
            self.following = false;
            self.glide = None;
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let by = match event.keystroke.key.as_str() {
            "up" | "left" => -1,
            "down" | "right" => 1,
            _ => return,
        };
        if event.keystroke.modifiers.modified() {
            return;
        }
        if let Some(segment) = self.current.and_then(|c| neighbour(&self.pieces, c, by)) {
            self.jump(segment, cx);
        }
        cx.stop_propagation();
    }

    /// Runs after a frame, when the current sentence's place is known.
    fn aim(&mut self, layout: Option<TextLayout>, start: usize, cx: &mut Context<Self>) {
        let Some((piece, _)) = self.current.and_then(|c| find(&self.pieces, c)) else { return };
        self.seek = false;
        let view = self.list.viewport_bounds();
        let drawn = self.list.bounds_for_item(piece).and(layout).and_then(|l| l.position_for_index(start));
        let Some(at) = drawn else {
            // Too far away to be drawn: go near it, then aim again.
            self.list.scroll_to(ListOffset { item_ix: piece, offset_in_item: px(0.) });
            self.seek = true;
            cx.notify();
            return;
        };
        let height = f32::from(view.size.height);
        let off = f32::from(at.y - view.top()) - height * REST;
        if off.abs() > height * SLACK {
            if cx.reduce_motion() {
                self.list.scroll_by(px(off));
            } else {
                self.glide = Some((off, Instant::now()));
            }
        }
        cx.notify();
    }

    fn step(&mut self, window: &mut Window) {
        let Some((left, last)) = self.glide else { return };
        let now = Instant::now();
        let part = 1.0 - (-(now - last).as_secs_f32().min(0.05) * 9.0).exp();
        let by = left * part;
        self.list.scroll_by(px(by));
        self.glide = (left - by).abs().gt(&0.5).then_some((left - by, now));
        window.request_animation_frame();
    }
}

impl Render for Follow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let (size, sans) = self.look.unwrap_or((18.0, false));
        self.step(window);
        if self.list.is_scrollbar_dragging() {
            self.following = false;
            self.glide = None;
        }

        let here = self.current.and_then(|c| find(&self.pieces, c));
        // Filled in while the list draws, read when the frame is done.
        let layout: Rc<std::cell::RefCell<Option<TextLayout>>> = Rc::default();
        if self.seek && self.following {
            if let Some((piece, place)) = here {
                let start = self.pieces[piece].sentences[place].range.start;
                let layout = layout.clone();
                cx.on_next_frame(window, move |this, _, cx| this.aim(layout.take(), start, cx));
            }
        }

        let spoken = here
            .map(|(p, i)| self.pieces[p].text[self.pieces[p].sentences[i].range.clone()].to_string())
            .unwrap_or_default();
        let me = cx.entity();
        let (all, ink, accent) = (self.pieces.clone(), t.ink2, t.tint(if t.dark { 0.26 } else { 0.16 }));
        let strong = t.ink;
        let family = if sans { t.font.clone() } else { t.serif.clone() };
        let rows = list(self.list.clone(), move |i, _, _| {
            let piece = &all[i];
            let place = here.filter(|(p, _)| *p == i).map(|(_, place)| place);
            let mut text = StyledText::new(piece.text.clone());
            if let Some(place) = place {
                text = text.with_highlights([(
                    piece.sentences[place].range.clone(),
                    HighlightStyle {
                        color: Some(Hsla::from(strong)),
                        background_color: Some(Hsla::from(accent)),
                        ..Default::default()
                    },
                )]);
                *layout.borrow_mut() = Some(text.layout().clone());
            }
            let me = me.clone();
            let targets: Vec<usize> = piece.sentences.iter().map(|s| s.first_segment).collect();
            let ranges = piece.sentences.iter().map(|s| s.range.clone()).collect();
            div()
                .w_full()
                .flex()
                .justify_center()
                .px_6()
                .when(piece.starts_paragraph && i > 0, |d| d.pt(px(size)))
                .when(i == 0, |d| d.pt_4())
                .when(i + 1 == all.len(), |d| d.pb(relative(0.5)))
                .child(
                    div().w_full().max_w(px(ui::COLUMN)).cursor_pointer().child(
                        InteractiveText::new(("piece", i), text).on_click(ranges, move |sentence, _, cx| {
                            me.update(cx, |this, cx| this.jump(targets[sentence], cx));
                        }),
                    ),
                )
                .into_any_element()
        });

        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("reading")
                    .role(Role::Document)
                    .aria_label("Text being read. Arrow keys move by sentence.")
                    .aria_value(spoken)
                    .track_focus(&self.focus)
                    .tab_index(0)
                    .size_full()
                    .font_family(family)
                    .text_size(px(size))
                    .line_height(relative(1.6))
                    .text_color(ink)
                    .on_key_down(cx.listener(Self::key))
                    .on_scroll(cx.listener(|this, _, _, cx| this.let_go(cx)))
                    .child(rows.size_full()),
            )
            .child(Scrollbar::vertical(&self.list))
            .when(!self.following, |d| {
                d.child(
                    div().absolute().bottom_4().left_0().w_full().flex().justify_center().child(
                        div().occlude().rounded(px(8.)).bg(t.content).shadow_md().child(
                            ui::button("return", "Return to current sentence")
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.resume(cx))),
                        ),
                    ),
                )
            })
    }
}
