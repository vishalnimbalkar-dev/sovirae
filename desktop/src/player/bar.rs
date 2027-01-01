//! The player at the bottom of the main window and of the listening view.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, App, Context, Entity, FontWeight, Role, SharedString, Subscription, Window};
use speakit_app::{PlaybackStatus, SourceKind};

use super::controls::{self, Control, Ink, Volume};
use super::line::Line;
use super::motion::{Pulse, Spring};
use crate::format;
use crate::icons::{icon, I};
use crate::shape::voice_shape;
use crate::state::State;
use crate::theme::Theme;

/// Height with the space around it.
pub const HEIGHT: f32 = 84.0;

pub struct PlayerBar {
    state: Entity<State>,
    line: Entity<Line>,
    volume: Volume,
    pulse: Pulse,
    shown: Spring,
    /// In the listening view.
    over: bool,
    _subscription: Subscription,
}

impl PlayerBar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(false, window, cx)
    }

    /// The same bar on the listening view's colours.
    pub fn over(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(true, window, cx)
    }

    fn build(over: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = State::entity(cx);
        let shown = if visible(state.read(cx)) { 1.0 } else { 0.0 };
        Self {
            _subscription: cx.observe(&state, |_, _, cx| cx.notify()),
            line: cx.new(|cx| Line::new(over, cx)),
            volume: Volume::new(window, cx),
            pulse: Pulse::default(),
            shown: Spring::new(shown),
            over,
            state,
        }
    }
}

fn visible(s: &State) -> bool {
    s.active() || matches!(s.snapshot.status, PlaybackStatus::Error | PlaybackStatus::Completed)
}

/// Position and length: "0:12 / ~3:40" while the length is an estimate.
pub fn times(s: &State) -> SharedString {
    let about = if s.snapshot.duration_is_final { "" } else { "~" };
    let now = s.position_ms().min(s.snapshot.duration_ms as f32) as u64;
    format!("{} / {about}{}", format::time(now), format::time(s.snapshot.duration_ms)).into()
}

/// Where the text came from, unless it was typed into the app.
pub fn source(s: &State) -> Option<SharedString> {
    let source = s.snapshot.source.as_ref()?;
    let name = source.display_name.clone().filter(|n| !n.is_empty());
    match source.kind {
        SourceKind::Manual => None,
        SourceKind::Clipboard => Some("Clipboard".into()),
        SourceKind::Selection => Some(name.unwrap_or_else(|| "Selection".into()).into()),
        SourceKind::Chrome => Some(name.unwrap_or_else(|| "Chrome".into()).into()),
    }
}

/// The speaking voice's name; a preview may be another than the chosen one.
pub fn voice(s: &State) -> SharedString {
    match s.snapshot.voice.as_deref() {
        Some(name) if s.snapshot.session_id != 0 => format::voice_name(name).to_string().into(),
        _ => s.voice_name(),
    }
}

/// The voice, where it runs, and the time or what is happening instead.
pub fn title(s: &State, ink: Ink, cx: &App) -> gpui::Div {
    let t = Theme::get(cx);
    let failed = s.snapshot.status == PlaybackStatus::Error;
    let below: SharedString = s.status_text().unwrap_or_else(|| times(s));
    let calm = s.status_text().is_none();
    let from = if calm { source(s) } else { None };
    div()
        .min_w_0()
        .overflow_hidden()
        .child(
            div().text_sm().font_weight(FontWeight::SEMIBOLD).truncate().child(voice(s)),
        )
        .child(
            div()
                .flex()
                .gap_1p5()
                .text_xs()
                .text_color(if failed { t.bad } else { ink.soft })
                .child(div().flex_none().whitespace_nowrap().child(below))
                .when(calm && !s.snapshot.device.is_empty(), |d| d.child(div().flex_none().child(s.snapshot.device)))
                .when_some(from, |d, from| d.child(div().min_w_0().truncate().child(from))),
        )
}

impl PlayerBar {
    fn failed(&self, s: &State, ink: Ink, t: &Theme) -> AnyElement {
        let message = s.status_text().unwrap_or_default();
        div()
            .id("player-error")
            .role(Role::Alert)
            .aria_label(message.clone())
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_3()
            .child(icon(I::Warn).size_5().text_color(t.bad))
            .child(div().flex_1().min_w_0().text_sm().child(message))
            .child(controls::stop(32.0, ink))
            .into_any_element()
    }

    fn controls(&self, s: &State, ink: Ink, room: f32, cx: &App) -> Vec<AnyElement> {
        let over = self.over;
        let (i, label) = if over { (I::Shrink, "Close the listening view") } else { (I::Expand, "Open the listening view") };
        let mut out = vec![
            title(s, ink, cx).w(px(if room > 760.0 { 156.0 } else { 118.0 })).flex_none().into_any_element(),
            div().flex().flex_none().items_center().gap_1().children(controls::transport(s, 34.0, ink)).into_any_element(),
            div().flex_1().min_w(px(80.)).child(self.line.clone()).into_any_element(),
            controls::speed_menu(s.settings.rate, ink).into_any_element(),
            controls::mute(s, 30.0, ink).into_any_element(),
        ];
        if room > 940.0 {
            out.push(self.volume.element(72.0, ink).into_any_element());
        }
        out.push(
            Control::new("listening-view", i, label, ink)
                .size(30.0)
                .on_click(move |_, _, cx| State::act(cx, |s, cx| s.listen(!over, cx)))
                .into_any_element(),
        );
        out.push(controls::stop(30.0, ink).into_any_element());
        out
    }
}

impl Render for PlayerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let still = cx.reduce_motion();
        let s = self.state.read(cx);
        self.shown.target = if visible(s) { 1.0 } else { 0.0 };
        let (playing, loudness) = (s.playing(), s.level());
        let opening = self.shown.tick(still);
        let turning = self.pulse.tick(loudness, playing, still);
        // The listening view covers the bar behind it.
        let hidden = self.shown.value <= 0.0 && !opening || s.listening != self.over;
        if hidden {
            return div();
        }
        if opening || turning || playing {
            window.request_animation_frame();
        }
        let (level, time) = (self.pulse.level, self.pulse.time);
        self.line.update(cx, |l, _| (l.level, l.time) = (level, time));
        let t = Theme::get(cx);
        let ink = if self.over { Ink::over(&t) } else { Ink::panel(&t) };
        let s = self.state.read(cx);
        let sidebar = if self.over { 0.0 } else if window.viewport_size().width < px(900.) { 64.0 } else { 216.0 };
        let room = f32::from(window.viewport_size().width) - sidebar;
        let inner: Vec<AnyElement> = if s.snapshot.status == PlaybackStatus::Error {
            vec![self.failed(s, ink, &t)]
        } else {
            self.controls(s, ink, room, cx)
        };
        let up = self.shown.value.max(0.0);
        div().flex_none().w_full().h(px(HEIGHT * up)).overflow_hidden().opacity(up.min(1.0)).child(
            div().h(px(HEIGHT)).px_4().pb_4().pt_1().child(
                div()
                    .id("player")
                    .role(Role::Group)
                    .aria_label("Player")
                    .size_full()
                    .max_w(px(1100.))
                    .mx_auto()
                    .flex()
                    .items_center()
                    .gap_3()
                    .pl_2()
                    .pr_3()
                    .rounded(px(22.))
                    .border_1()
                    .text_color(ink.main)
                    .when(self.over, |d| d.bg(ink.dim).border_color(ink.dim))
                    .when(!self.over, |d| d.bg(t.panel).border_color(t.line).shadow_sm())
                    .child(div().size(px(48.)).flex_none().child(voice_shape(t.look, t.dark, time, level)))
                    .children(inner),
            ),
        )
    }
}
