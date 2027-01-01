//! The player: a bar in the main window, the listening view, and a window
//! that floats above other apps while the main window is not in front.

pub mod bar;
pub mod controls;
pub mod line;
pub mod motion;
mod place;
pub mod reader;
pub mod speech;

use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    div, px, size, AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, FocusHandle, KeyDownEvent, MouseButton,
    Pixels, Point, Role, SharedString, Subscription, Task, Window,
};
use speakit_app::{Notice, PlaybackStatus};

use crate::app;
use crate::format;
use crate::icons::{icon, I};
use crate::platform;
use crate::shape::voice_shape;
use crate::state::State;
use crate::theme::Theme;

use controls::{Control, Ink, Volume};
use line::Line;
use motion::{Pulse, Spring};
use reader::{Reader, Style};

pub const WIDTH: f32 = 456.0;
/// Closed and open heights.
pub const HEIGHT: f32 = 112.0;
const OPEN_HEIGHT: f32 = 440.0;
/// A message with no reading behind it leaves after this long.
const NOTICE_TIME: Duration = Duration::from_secs(10);
/// Reports of the player's own moves arrive within this time.
const OWN_MOVE: Duration = Duration::from_millis(500);
/// The window stood still this long: it was let go.
const LET_GO: Duration = Duration::from_millis(260);

/// The floating player.
pub struct Player {
    state: Entity<State>,
    line: Entity<Line>,
    reader: Entity<Reader>,
    volume: Volume,
    pulse: Pulse,
    open: bool,
    focus: FocusHandle,
    /// Where the window is, in logical pixels.
    at: Bounds<Pixels>,
    /// The player moved itself just now: reports of that are not a drag.
    own_move: Instant,
    slide: Spring,
    from_to: (Point<Pixels>, Point<Pixels>),
    let_go: Option<Task<()>>,
    hovered: bool,
    expire: Option<(Notice, Task<()>)>,
    _subscriptions: [Subscription; 2],
}

fn screens(cx: &App) -> Vec<Bounds<Pixels>> {
    cx.displays().iter().map(|d| d.visible_bounds()).collect()
}

/// Opens the player unshown, at its remembered place on a screen that still
/// exists. `platform::prepare_player` shows it.
pub fn open(cx: &mut App) -> Task<gpui::Result<(AnyWindowHandle, Entity<Player>)>> {
    let size = size(px(WIDTH), px(HEIGHT));
    let first = cx.primary_display().map(|d| d.visible_bounds()).unwrap_or_default();
    let start = place::default(first, size);
    // Not from the state's copy, which does not follow every move.
    let saved = State::get(cx).core.settings().player_position;
    // Not the component library's window root: it paints a background and
    // keeps room for a shadow around it.
    let opening = cx.open_window(platform::player_options(start), move |window, cx| {
        // Saved in screen pixels, as today's app does; the scale is known only now.
        let scale = window.scale_factor() as f64;
        let wanted = saved.map_or(start, |(x, y)| Bounds {
            origin: gpui::point(px((x / scale) as f32), px((y / scale) as f32)),
            size,
        });
        let at = place::clamp(wanted, &screens(cx));
        platform::place_player(window, at);
        cx.new(|cx| Player::new(at, window, cx))
    });
    cx.spawn(async move |cx| {
        let window = opening.await?;
        let view = window.update(cx, |_, _, cx| cx.entity())?;
        Ok((window.into(), view))
    })
}

impl Player {
    fn new(at: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = State::entity(cx);
        let mut this = Self {
            _subscriptions: [
                cx.observe(&state, |this, _, cx| this.sync(cx)),
                cx.observe_window_bounds(window, |this, window, cx| this.moved(window, cx)),
            ],
            line: cx.new(|cx| Line::new(false, cx)),
            reader: cx.new(|cx| Reader::new(Style::Page, cx)),
            volume: Volume::new(window, cx),
            pulse: Pulse::default(),
            open: false,
            focus: cx.focus_handle(),
            at,
            own_move: Instant::now(),
            slide: Spring::new(1.0),
            from_to: (at.origin, at.origin),
            let_go: None,
            hovered: false,
            expire: None,
            state,
        };
        this.sync(cx);
        this
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        // A message alone goes by itself; one being read by the pointer stays.
        let s = self.state.read(cx);
        let notice = s.notice.clone().filter(|_| !s.active());
        match notice {
            Some(n) if self.expire.as_ref().is_none_or(|(old, _)| old.message != n.message) => {
                let task = cx.spawn(async move |this, cx| loop {
                    cx.background_executor().timer(NOTICE_TIME).await;
                    let gone = this.update(cx, |this, cx| {
                        if !this.hovered {
                            dismiss(cx);
                        }
                        !this.hovered
                    });
                    if gone.unwrap_or(true) {
                        break;
                    }
                });
                self.expire = Some((n, task));
            }
            None => self.expire = None,
            _ => {}
        }
        cx.notify();
    }

    // ---- Where it is ----

    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide.moving() || self.own_move.elapsed() < OWN_MOVE {
            return;
        }
        let now = platform::player_origin(window);
        let by = f32::from((now.x - self.at.origin.x).abs() + (now.y - self.at.origin.y).abs());
        if by < 1.5 {
            return;
        }
        // Dragged. There is no event for letting go: the desktop has the pointer.
        self.at.origin = now;
        self.let_go = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(LET_GO).await;
            let _ = this.update_in(cx, |this, window, cx| this.settle(window, cx));
        }));
    }

    /// Goes to an edge it was let go near, and remembers the place.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go = None;
        if let Some(to) = place::snap(self.at, &screens(cx)) {
            self.from_to = (self.at.origin, to);
            self.slide.jump(0.0);
            self.slide.target = 1.0;
            self.at.origin = to;
            cx.notify();
        }
        self.remember(window, cx);
    }

    fn remember(&self, window: &Window, cx: &App) {
        let scale = window.scale_factor();
        let at = self.at.origin;
        let position = (f32::from(at.x * scale) as f64, f32::from(at.y * scale) as f64);
        State::get(cx).core.set_player_position(Some(position));
    }

    /// One step of the move to an edge; `true` while it goes on.
    fn step(&mut self, window: &Window, still: bool) -> bool {
        if !self.slide.moving() {
            return false;
        }
        let going = self.slide.tick(still);
        let (from, to) = self.from_to;
        let v = self.slide.value;
        let origin = gpui::point(from.x + (to.x - from.x) * v, from.y + (to.y - from.y) * v);
        self.own_move = Instant::now();
        platform::place_player(window, Bounds { origin, size: self.at.size });
        going
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = open;
        let height = px(if open { OPEN_HEIGHT } else { HEIGHT });
        self.at = place::resized(self.at, height, &screens(cx));
        self.own_move = Instant::now();
        if !platform::place_player(window, self.at) {
            window.resize(self.at.size);
        }
        platform::set_keyable(window, open, self.state.read(cx).settings.player_topmost);
        if open {
            self.focus.focus(window, cx);
            self.reader.update(cx, |r, cx| r.open(cx));
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => close(cx),
            "space" if self.focus.is_focused(window) || self.reader.read(cx).focus().is_focused(window) => {
                State::act(cx, State::toggle)
            }
            "tab" if event.keystroke.modifiers.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // ---- What it shows ----

    fn message(&self, notice: &Notice, cx: &App) -> AnyElement {
        let t = Theme::get(cx);
        let action = (notice.action == Some("readFirstPart")).then(|| {
            text_button("first-part", "Read the first part", true, &t).on_click(|_, _, cx| {
                State::act(cx, |s, cx| {
                    s.notice = None;
                    s.core.speak_clipboard(true);
                    cx.notify();
                })
            })
        });
        div()
            .id("notice")
            .role(Role::Alert)
            .aria_label(notice.message.clone())
            .size_full()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .child(icon(I::Warn).size_5().text_color(t.warn))
            .child(div().flex_1().min_w_0().max_h(px(HEIGHT - 16.)).overflow_hidden().text_sm().child(notice.message.clone()))
            .children(action)
            .child(text_button("dismiss", "Dismiss", false, &t).on_click(|_, _, cx| dismiss(cx)))
            .into_any_element()
    }

    fn head(&self, s: &State, ink: Ink, cx: &Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let rate = s.settings.rate;
        let open = self.open;
        let (i, label) = if open { (I::Shrink, "Hide the text") } else { (I::Expand, "Show the text") };
        div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(52.))
            .child(
                div()
                    .size(px(46.))
                    .flex_none()
                    .child(voice_shape(t.look, t.dark, self.pulse.time, self.pulse.level)),
            )
            .child(bar::title(s, ink, cx).flex_1())
            .child(div().flex().flex_none().items_center().gap_0p5().children(controls::transport(s, 30.0, ink)))
            // With the text open these have a row of their own.
            .when(!open, |d| {
                let next = format!("Speed {}. Press for the next one", format::rate(rate));
                d.child(Control::text("speed", format::rate(rate), next, ink).size(28.0).on_click(|_, _, cx| {
                    State::act(cx, |s, cx| s.set_rate(controls::next_rate(s.settings.rate), cx))
                }))
                .child(controls::mute(s, 28.0, ink))
            })
            .child(Control::new("text", i, label, ink).size(28.0).on_click(cx.listener(move |this, _, window, cx| {
                this.set_open(!open, window, cx)
            })))
            .child(Control::new("stop", I::Close, "Stop and close", ink).size(28.0).on_click(|_, _, cx| close(cx)))
    }

    fn below(&self, s: &State, ink: Ink, cx: &App) -> impl IntoElement {
        let t = Theme::get(cx);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .h(px(40.))
            .child(div().flex().items_center().gap_2().child(controls::mute(s, 28.0, ink)).child(self.volume.element(96.0, ink)))
            .child(controls::stepper(s.settings.rate, ink))
            .child(text_button("open-main", "Open Sovirae", false, &t).on_click(|_, _, cx| app::open_main(None, cx)))
    }
}

/// Stops the reading, or takes away a message with none behind it.
fn close(cx: &mut App) {
    if State::get(cx).snapshot.session_id == 0 {
        return dismiss(cx);
    }
    State::act(cx, |s, cx| s.control("stop", None, cx));
}

fn dismiss(cx: &mut App) {
    State::act(cx, |s, cx| {
        s.notice = None;
        cx.notify();
    });
    if !State::get(cx).active() {
        // Not from inside the window's own update.
        cx.defer(app::hide_player);
    }
}

fn text_button(id: &'static str, label: &'static str, main: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let (back, ink, ring) = if main { (t.accent, t.on_accent, t.ink) } else { (t.fill2, t.ink, t.accent) };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(SharedString::from(label))
        .tab_index(0)
        .flex_none()
        .px_3()
        .py_1()
        .rounded(px(8.))
        .border_2()
        .border_color(gpui::transparent_black())
        .focus_visible(move |s| s.border_color(ring))
        .bg(back)
        .text_color(ink)
        .text_sm()
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .child(label)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let still = cx.reduce_motion();
        let sliding = self.step(window, still);
        let s = self.state.read(cx);
        let (playing, loudness) = (s.playing(), s.level());
        let turning = self.pulse.tick(loudness, playing, still);
        if sliding || turning || playing {
            window.request_animation_frame();
        }
        let (level, time) = (self.pulse.level, self.pulse.time);
        self.line.update(cx, |l, _| (l.level, l.time) = (level, time));
        let t = Theme::get(cx);
        let ink = Ink::panel(&t);
        let s = self.state.read(cx);
        let reading = s.active() || matches!(s.snapshot.status, PlaybackStatus::Completed | PlaybackStatus::Error);
        let inner: AnyElement = match &s.notice {
            Some(notice) if !reading => self.message(&notice.clone(), cx),
            _ => div()
                .size_full()
                .flex()
                .flex_col()
                .px_3()
                .pt_1p5()
                .pb_1p5()
                .child(self.head(s, ink, cx))
                .child(div().px_1().child(self.line.clone()))
                .when(self.open, |d| {
                    d.child(self.below(s, ink, cx)).child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .mt_1()
                            .border_t_1()
                            .border_color(t.line)
                            // A click on the text seeks. On Windows it would
                            // drag the player unless it stops here.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(self.reader.clone()),
                    )
                })
                .into_any_element(),
        };
        div()
            .id("floating-player")
            .role(Role::Group)
            .aria_label("Sovirae player")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .rounded(px(24.))
            .overflow_hidden()
            .border_1()
            .border_color(t.line)
            .bg(t.panel)
            .font_family(t.font.clone())
            .text_color(t.ink)
            .on_hover(cx.listener(|this, over, _, _| this.hovered = *over))
            // Windows drags by control area; the others are asked to.
            .window_control_area(gpui::WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                if !window.default_prevented() {
                    window.start_window_move();
                }
            })
            .child(inner)
    }
}
