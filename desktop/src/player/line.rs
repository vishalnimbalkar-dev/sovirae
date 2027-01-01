//! What the player shows while it reads: five kinds of line, each of them
//! also the control for moving through the reading.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, point, px, size, App, Bounds, ContentMask, Context, Entity, FocusHandle, Font, FontWeight,
    KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Rgba, Role, SharedString, TextAlign,
    TextRun, Window,
};
use gpui_kit::component::tooltip::Tooltip;
use serde_json::json;
use speakit_app::DocumentView;

use super::controls::Ink;
use super::speech::{words, Speech, Spot};
use crate::format;
use crate::state::State;
use crate::theme::Theme;
use crate::timeline::Timeline;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wave,
    Ticker,
    Steps,
    Meter,
    Breathing,
}

impl Kind {
    pub const ALL: [(Kind, &'static str, &'static str); 5] = [
        (Kind::Wave, "wave", "Waveform"),
        (Kind::Ticker, "ticker", "Word ticker"),
        (Kind::Steps, "steps", "Sentence steps"),
        (Kind::Meter, "meter", "Live meter"),
        (Kind::Breathing, "breathing", "Breathing line"),
    ];

    /// The kind saved in settings; an unknown one is the waveform.
    pub fn saved(name: &str) -> Self {
        Self::ALL.iter().find(|(_, id, _)| *id == name).map_or(Kind::Wave, |(k, _, _)| *k)
    }

    /// What a press does, for the tooltip.
    fn hint(self) -> &'static str {
        match self {
            Kind::Ticker => "Press a word or the track to go there",
            _ => "Press or drag to move through the reading",
        }
    }
}

/// Height of the line in every player.
pub const HEIGHT: f32 = 38.0;
/// Height of the track under the text kinds.
const TRACK: f32 = 12.0;
/// Seconds an arrow key moves.
const KEY_STEP_MS: f32 = 5_000.0;

/// Everything one drawing needs.
struct Picture {
    kind: Kind,
    timeline: Rc<Timeline>,
    speech: Rc<Speech>,
    doc: Option<Arc<DocumentView>>,
    ms: f32,
    total_ms: f32,
    /// Loudness, 0 while paused.
    level: f32,
    /// Moves the breathing line's ripple.
    time: f32,
    running: bool,
    ink: Ink,
    font: SharedString,
    /// Where the ticker's text starts; it slides instead of jumping.
    slide: Rc<Cell<Slide>>,
    /// Words the ticker drew, to click on.
    drawn: Drawn,
}

/// Left and right edge of a drawn word, and where it starts in the text.
type Drawn = Rc<RefCell<Vec<(f32, f32, usize)>>>;

#[derive(Clone, Copy, Default)]
struct Slide {
    x: f32,
    sentence: usize,
    placed: bool,
}

/// The line as a control. One per place it is shown.
pub struct Line {
    state: Entity<State>,
    focus: FocusHandle,
    /// Where the pointer holds the playhead, 0–1.
    held: Option<f32>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    slide: Rc<Cell<Slide>>,
    drawn: Drawn,
    over: bool,
    /// Set by the player that shows it, so shape and line move together.
    pub level: f32,
    pub time: f32,
}

impl Line {
    /// `over`: on the listening view's colours.
    pub fn new(over: bool, cx: &mut Context<Self>) -> Self {
        Self {
            state: State::entity(cx),
            focus: cx.focus_handle(),
            held: None,
            bounds: Rc::default(),
            slide: Rc::default(),
            drawn: Rc::default(),
            over,
            level: 0.0,
            time: 0.0,
        }
    }

    fn fraction(&self, x: Pixels) -> f32 {
        fraction(self.bounds.get(), x)
    }

    fn hold(&mut self, x: Pixels, cx: &mut Context<Self>) {
        self.held = Some(self.fraction(x));
        cx.notify();
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = self.held.take() {
            State::act(cx, |s, cx| s.seek_ms(f * s.snapshot.duration_ms as f32, cx));
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let (now, total) = {
            let s = self.state.read(cx);
            (s.position_ms(), s.snapshot.duration_ms as f32)
        };
        let to = match event.keystroke.key.as_str() {
            "left" | "down" => now - KEY_STEP_MS,
            "right" | "up" => now + KEY_STEP_MS,
            "home" => 0.0,
            "end" => total - 1_000.0,
            _ => return,
        };
        cx.stop_propagation();
        State::act(cx, |s, cx| s.seek_ms(to, cx));
    }
}

/// How far along `bounds` the pointer is, 0–1.
fn fraction(bounds: Bounds<Pixels>, x: Pixels) -> f32 {
    if bounds.size.width <= px(0.) {
        return 0.0;
    }
    (f32::from(x - bounds.left()) / f32::from(bounds.size.width)).clamp(0.0, 1.0)
}

impl Render for Line {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let ink = if self.over { Ink::over(&t) } else { Ink::panel(&t) };
        let s = self.state.read(cx);
        let total_ms = s.snapshot.duration_ms.max(1) as f32;
        let ms = self.held.map_or(s.position_ms(), |f| f * total_ms).min(total_ms);
        let about = if s.snapshot.duration_is_final { "" } else { "about " };
        let spoken = format!("{} of {about}{}", format::time(ms as u64), format::time(total_ms as u64));
        let kind = Kind::saved(&s.settings.player_line);
        let picture = Picture {
            kind,
            timeline: s.timeline.clone(),
            speech: s.speech.clone(),
            doc: s.document.clone(),
            ms,
            total_ms,
            level: self.level,
            time: self.time,
            running: s.playing() && !cx.reduce_motion(),
            ink,
            font: t.font.clone(),
            slide: self.slide.clone(),
            drawn: self.drawn.clone(),
        };
        let bounds = self.bounds.clone();
        let line = cx.entity();
        let holding = self.held.is_some();
        div()
            .id("line")
            .role(Role::Slider)
            .aria_label("Reading position")
            .aria_value(spoken)
            .aria_numeric_value((ms / 1000.0) as f64)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value((total_ms / 1000.0) as f64)
            .aria_numeric_value_step((KEY_STEP_MS / 1000.0) as f64)
            .track_focus(&self.focus)
            .tab_index(0)
            .w_full()
            .h(px(HEIGHT))
            .rounded(px(6.))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(ink.main))
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(kind.hint()).build(window, cx))
            .tooltip_show_delay(Duration::from_millis(1_200))
            .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let area = this.bounds.get();
                    if kind == Kind::Ticker && event.position.y < area.bottom() - px(TRACK) {
                        // A press on a word goes to that word.
                        let x = f32::from(event.position.x);
                        let word = this.drawn.borrow().iter().find(|(a, b, _)| (*a..*b).contains(&x)).map(|w| w.2);
                        if let Some(at) = word {
                            State::act(cx, |s, cx| {
                                if let Some(ms) = s.speech.time_of(&s.timeline, at) {
                                    s.seek_ms(ms, cx);
                                }
                            });
                        }
                        return;
                    }
                    this.hold(event.position.x, cx);
                }),
            )
            .child(
                canvas(
                    move |area, _, _| bounds.set(area),
                    move |area, _, window, cx| {
                        picture.paint(area, window, cx);
                        if holding {
                            // The pointer may leave the line while it holds the playhead.
                            let moved = line.clone();
                            window.on_mouse_event(move |e: &MouseMoveEvent, _, _, cx| {
                                moved.update(cx, |l, cx| {
                                    if e.pressed_button == Some(MouseButton::Left) {
                                        l.hold(e.position.x, cx);
                                    } else {
                                        l.release(cx);
                                    }
                                });
                            });
                            window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| line.update(cx, Line::release));
                        }
                    },
                )
                .size_full(),
            )
    }
}

fn pill(x: f32, y: f32, w: f32, h: f32, colour: Rgba, window: &mut Window) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let bounds = Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) };
    window.paint_quad(fill(bounds, colour).corner_radii(px(w.min(h) / 2.0)));
}

fn dot(x: f32, y: f32, r: f32, colour: Rgba, window: &mut Window) {
    pill(x - r, y - r, r * 2.0, r * 2.0, colour, window);
}

impl Picture {
    fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let mask = Some(ContentMask { bounds: area });
        window.with_content_mask(mask, |window| match self.kind {
            Kind::Wave => self.wave(area, window),
            Kind::Ticker => self.ticker(area, window, cx),
            Kind::Steps => self.steps(area, window, cx),
            Kind::Meter => self.meter(area, window),
            Kind::Breathing => self.breathing(area, window),
        });
    }

    fn done(&self) -> f32 {
        (self.ms / self.total_ms.max(1.0)).clamp(0.0, 1.0)
    }

    fn wave(&self, area: Bounds<Pixels>, window: &mut Window) {
        const BAR: f32 = 3.0;
        const STEP: f32 = 5.0;
        let (x, w, h) = (f32::from(area.left()), f32::from(area.size.width), f32::from(area.size.height));
        let mid = f32::from(area.center().y);
        let bars = ((w + STEP - BAR) / STEP) as usize;
        let head = self.done() * w;
        for i in 0..bars {
            let left = i as f32 * STEP;
            let from = i as f32 / bars as f32 * self.total_ms;
            let width = self.total_ms / bars as f32;
            let loud = [0.2, 0.5, 0.8].into_iter().filter_map(|p| self.timeline.level(from + p * width));
            // No audio yet: a dot, never a guessed wave.
            let Some(level) = loud.reduce(f32::max) else {
                pill(x + left, mid - 1.5, BAR, 3.0, self.ink.dim, window);
                continue;
            };
            // Bars near the playhead swell a little with the voice.
            let near = (-((left - head) / 18.0).powi(2)).exp();
            let tall = (level * (h - 6.0) * (1.0 + 0.35 * near * self.level)).clamp(3.0, h - 2.0);
            let colour = if left + BAR / 2.0 <= head { self.ink.accent } else { self.ink.ahead };
            pill(x + left, mid - tall / 2.0, BAR, tall, colour, window);
        }
        pill(x + (head - 1.0).clamp(0.0, w - 2.0), mid - h / 2.0 + 1.0, 2.0, h - 2.0, self.ink.accent, window);
    }

    fn meter(&self, area: Bounds<Pixels>, window: &mut Window) {
        const HEIGHTS: [f32; 5] = [0.55, 0.85, 1.0, 0.8, 0.6];
        let (x, w) = (f32::from(area.left()), f32::from(area.size.width));
        let (h, mid) = (f32::from(area.size.height).min(30.0), f32::from(area.center().y));
        for (i, share) in HEIGHTS.into_iter().enumerate() {
            let heard = self.timeline.level(self.ms - i as f32 * 45.0).unwrap_or(0.0).max(self.level * 0.6);
            let level = if self.level > 0.0 { (heard * share).max(0.14) } else { 0.14 };
            pill(x + i as f32 * 5.5, mid - level * h / 2.0, 3.0, level * h, self.ink.accent, window);
        }
        let left = x + HEIGHTS.len() as f32 * 5.5 + 12.0;
        let width = x + w - 8.0 - left;
        let head = left + self.done() * width;
        pill(left, mid - 2.0, width, 4.0, self.ink.dim, window);
        pill(left, mid - 2.0, (head - left).max(4.0), 4.0, self.ink.accent, window);
        dot(head, mid, 6.0 + self.level, self.ink.accent, window);
        dot(head, mid, 2.4, self.ink.on_accent, window);
    }

    fn breathing(&self, area: Bounds<Pixels>, window: &mut Window) {
        let (x, w, h) = (f32::from(area.left()), f32::from(area.size.width), f32::from(area.size.height));
        let mid = f32::from(area.center().y);
        let head = (self.done() * w).clamp(3.0, w - 3.0);
        let ripple = |at: f32| {
            let d = at - head;
            self.level * (h / 2.0 - 4.0) * (-(d / 26.0).powi(2)).exp() * (d * 0.42 - self.time * 14.0).sin()
        };
        let mut draw = |from: f32, to: f32, colour: Rgba| {
            if to - from < 1.0 {
                return;
            }
            let mut path = PathBuilder::stroke(px(2.4));
            path.move_to(point(px(x + from), px(mid + ripple(from))));
            let steps = ((to - from) / 2.0).ceil() as usize;
            for i in 1..=steps {
                let at = from + (to - from) * i as f32 / steps as f32;
                path.line_to(point(px(x + at), px(mid + ripple(at))));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, colour);
            }
        };
        draw(head, w - 1.0, self.ink.dim);
        draw(1.0, head, self.ink.accent);
        dot(x + head, mid + ripple(head), 3.6 + self.level * 1.5, self.ink.accent, window);
    }

    fn spot(&self) -> Option<Spot> {
        self.speech.spot(self.doc.as_ref()?, &self.timeline, self.ms)
    }

    /// The sentence being read on one sliding line, the spoken word marked.
    fn ticker(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (x, w) = (f32::from(area.left()), f32::from(area.size.width));
        let y = f32::from(area.bottom()) - TRACK / 2.0 - 1.5;
        pill(x, y, w, 3.0, self.ink.dim, window);
        pill(x, y, (self.done() * w).max(3.0), 3.0, self.ink.accent, window);
        self.drawn.borrow_mut().clear();
        let (Some(doc), Some(spot)) = (&self.doc, self.spot()) else { return };
        let top = Bounds { origin: area.origin, size: size(area.size.width, area.size.height - px(TRACK)) };
        self.sentence(doc, &spot, top, 0.36, window, cx);
    }

    /// Progress split by sentence, with the sentence above it.
    fn steps(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (x, w) = (f32::from(area.left()), f32::from(area.size.width));
        let y = f32::from(area.bottom()) - TRACK / 2.0;
        for (from, to) in steps(&self.speech, &self.timeline, w) {
            let (left, right) = (from / self.total_ms * w, (to / self.total_ms * w - 3.0).min(w));
            let part = ((self.ms - from) / (to - from).max(1.0)).clamp(0.0, 1.0);
            let tall = if part > 0.0 && part < 1.0 { 6.0 } else { 4.0 };
            let width = (right - left).max(2.0);
            pill(x + left, y - tall / 2.0, width, tall, self.ink.dim, window);
            pill(x + left, y - tall / 2.0, width * part, tall, self.ink.accent, window);
        }
        self.drawn.borrow_mut().clear();
        let (Some(doc), Some(spot)) = (&self.doc, self.spot()) else { return };
        let of = format!("{} of {}", format::count(spot.sentence + 1), format::count(self.speech.sentences.len()));
        let count = self.shape(&of, vec![(of.len(), self.ink.soft, false)], 11.0, window);
        let room = w - f32::from(count.width) - 12.0;
        let line = px(18.);
        let at = point(area.right() - count.width, area.top() + px(3.));
        let _ = count.paint(at, line, TextAlign::Left, None, window, cx);
        let text = Bounds { origin: area.origin, size: size(px(room.max(0.)), area.size.height - px(TRACK)) };
        window.with_content_mask(Some(ContentMask { bounds: text }), |window| {
            self.sentence(doc, &spot, text, 0.3, window, cx)
        });
    }

    /// Draws the spoken sentence so that the spoken word sits `share` of the
    /// way along, sliding there from where it was.
    fn sentence(&self, doc: &DocumentView, spot: &Spot, area: Bounds<Pixels>, share: f32, window: &mut Window, cx: &mut App) {
        let Some(sentence) = self.speech.sentences.get(spot.sentence) else { return };
        let Some(raw) = doc.text.get(sentence.text.clone()) else { return };
        // Same length in bytes, so positions stay valid.
        let text = raw.replace(['\n', '\r', '\t'], " ");
        let base = sentence.text.start;
        let word = spot.word.clone().map_or(0..0, |w| w.start - base..w.end - base);
        let runs = vec![
            (word.start, self.ink.soft, false),
            (word.len(), self.ink.main, true),
            (text.len() - word.end, self.ink.soft, false),
        ];
        let shaped = self.shape(&text, runs, 14.0, window);
        let (width, room) = (f32::from(shaped.width), f32::from(area.size.width));
        let wanted = (room * share - f32::from(shaped.x_for_index(word.start))).min(0.0).max((room - width).min(0.0));
        let mut slide = self.slide.get();
        if !slide.placed || slide.sentence != spot.sentence || !self.running {
            slide = Slide { x: wanted, sentence: spot.sentence, placed: true };
        } else {
            slide.x += (wanted - slide.x) * 0.14;
        }
        self.slide.set(slide);
        let left = f32::from(area.left()) + slide.x;
        let origin = point(px(left), area.top() + px(2.));
        let _ = shaped.paint(origin, px(20.), TextAlign::Left, None, window, cx);
        self.fade(area, slide.x < 0.0, slide.x + width > room, window);
        let mut drawn = self.drawn.borrow_mut();
        for w in words(&text, 0..text.len()) {
            let (a, b) = (f32::from(shaped.x_for_index(w.start)), f32::from(shaped.x_for_index(w.end)));
            if left + b > f32::from(area.left()) && left + a < f32::from(area.right()) {
                drawn.push((left + a, left + b, base + w.start));
            }
        }
    }

    /// Lets text that goes on past an edge fade out there.
    fn fade(&self, area: Bounds<Pixels>, left: bool, right: bool, window: &mut Window) {
        const WIDTH: f32 = 22.0;
        if self.ink.back.a < 1.0 {
            return;
        }
        let clear = Rgba { a: 0.0, ..self.ink.back };
        let strip = size(px(WIDTH), area.size.height);
        let edges = [(left, area.left(), 90.0), (right, area.right() - px(WIDTH), 270.0)];
        for (_, x, angle) in edges.into_iter().filter(|e| e.0) {
            let shade = linear_gradient(angle, linear_color_stop(self.ink.back, 0.1), linear_color_stop(clear, 1.0));
            window.paint_quad(fill(Bounds { origin: point(x, area.top()), size: strip }, shade));
        }
    }

    /// Shapes one line from runs of (bytes, colour, strong).
    fn shape(&self, text: &str, runs: Vec<(usize, Rgba, bool)>, points: f32, window: &Window) -> gpui::ShapedLine {
        let runs: Vec<TextRun> = runs
            .into_iter()
            .filter(|(len, _, _)| *len > 0)
            .map(|(len, colour, strong)| TextRun {
                len,
                font: Font {
                    weight: if strong { FontWeight::SEMIBOLD } else { FontWeight::NORMAL },
                    ..gpui::font(self.font.clone())
                },
                color: colour.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            })
            .collect();
        window.text_system().shape_line(text.to_string().into(), px(points), &runs, None)
    }
}

/// Start and end of each step. Long readings group sentences so that every
/// step stays wide enough to see.
fn steps(speech: &Speech, timeline: &Timeline, width: f32) -> Vec<(f32, f32)> {
    let most = ((width / 9.0) as usize).clamp(4, 60);
    let count = speech.sentences.len();
    let group = count.div_ceil(most).max(1);
    (0..count)
        .step_by(group)
        .filter_map(|i| {
            let from = speech.times(i, timeline)?.0;
            let to = speech.times((i + group).min(count) - 1, timeline)?.1;
            Some((from, to))
        })
        .collect()
}

// ---- Choosing one in Settings ----

/// A short made-up reading, so each kind can be seen before it is chosen.
fn sample() -> (Rc<Timeline>, Rc<Speech>, Arc<DocumentView>) {
    let text = "A quiet voice reads to you. Every word arrives in its own time. Listen as long as you like.";
    let mut segments = Vec::new();
    let mut start = 0;
    for (i, part) in text.split_inclusive(". ").enumerate() {
        segments.push((i, i, start, start + part.trim_end().len(), i == 0));
        start += part.len();
    }
    let doc = DocumentView { session_id: 0, text: text.into(), segments };
    let envelopes = doc
        .segments
        .iter()
        .map(|&(segment, _, start, end, _)| {
            let ms = (end - start) as u64 * 62;
            let wave = |i: usize| {
                let t = (i + start * 3) as f32 / 50.0;
                ((t * 9.0).sin().abs() * (0.55 + 0.45 * (t * 2.3).sin()) * 220.0) as u8 + 12
            };
            let levels = (0..ms as usize / 20).map(wave).collect();
            (segment, speakit_app::Envelope { session_id: 0, segment, duration_ms: ms, levels })
        })
        .collect();
    let timeline = Timeline::build(&doc, &envelopes);
    (Rc::new(timeline), Rc::new(Speech::build(&doc)), Arc::new(doc))
}

/// The five kinds side by side, as in the player.
pub fn picker(cx: &App) -> impl IntoElement {
    let t = Theme::get(cx);
    let chosen = Kind::saved(&State::get(cx).settings.player_line);
    let (timeline, speech, doc) = sample();
    let total_ms = timeline.duration_ms();
    div()
        .id("player-line")
        .role(Role::RadioGroup)
        .aria_label("Player line")
        .flex()
        .flex_wrap()
        .gap_2()
        .py_3()
        .children(Kind::ALL.into_iter().enumerate().map(|(i, (kind, id, name))| {
            let on = kind == chosen;
            let picture = Picture {
                kind,
                timeline: timeline.clone(),
                speech: speech.clone(),
                doc: Some(doc.clone()),
                ms: total_ms * 0.42,
                total_ms,
                level: 0.8,
                time: 0.3,
                running: false,
                ink: Ink { back: t.content, ..Ink::panel(&t) },
                font: t.font.clone(),
                slide: Rc::default(),
                drawn: Rc::default(),
            };
            div()
                .id(id)
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_toggled(on.into())
                .aria_position_in_set(i + 1)
                .aria_size_of_set(Kind::ALL.len())
                .tab_index(0)
                .flex_1()
                .min_w(px(180.))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(10.))
                .border_2()
                .border_color(if on { t.accent } else { t.line })
                .bg(t.content)
                .focus_visible(|s| s.border_color(t.ink))
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.bg(t.fill)))
                .child(
                    div()
                        .h(px(HEIGHT))
                        .child(canvas(|_, _, _| (), move |area, _, window, cx| picture.paint(area, window, cx)).size_full()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(if on { t.ink } else { t.ink2 })
                        .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(name),
                )
                .on_click(move |_, _, cx| State::act(cx, |s, cx| s.set(json!({ "playerLine": id }), cx)))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_maps_to_a_place_in_the_reading() {
        let area = Bounds { origin: point(px(100.), px(0.)), size: size(px(200.), px(30.)) };
        assert_eq!(fraction(area, px(100.)), 0.0);
        assert_eq!(fraction(area, px(150.)), 0.25);
        assert_eq!(fraction(area, px(900.)), 1.0);
        assert_eq!(fraction(area, px(0.)), 0.0);
        assert_eq!(fraction(Bounds::default(), px(50.)), 0.0, "not laid out yet");
    }

    #[test]
    fn steps_cover_the_reading_and_stay_wide_enough() {
        let doc = DocumentView {
            session_id: 1,
            text: "word. ".repeat(1000),
            segments: (0..1000).map(|i| (i, i, i * 6, i * 6 + 5, false)).collect(),
        };
        let (speech, timeline) = (Speech::build(&doc), Timeline::build(&doc, &Default::default()));
        let steps = steps(&speech, &timeline, 300.0);
        assert!(steps.len() <= 34, "{}", steps.len());
        assert_eq!(steps[0].0, 0.0);
        assert_eq!(steps.last().unwrap().1, timeline.duration_ms());
        assert!(steps.windows(2).all(|p| p[0].1 == p[1].0));
        let (timeline, speech, _) = sample();
        assert_eq!(super::steps(&speech, &timeline, 300.0).len(), 3);
    }

    #[test]
    fn saved_names_match_the_app() {
        for (kind, id, _) in Kind::ALL {
            assert!(speakit_app::settings::PLAYER_LINES.contains(&id));
            assert_eq!(Kind::saved(id), kind);
        }
        assert_eq!(Kind::saved("?"), Kind::Wave);
    }
}
