//! The player's buttons, shared by the bar, the floating player, and the
//! listening view.

use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    div, px, AnyElement, App, ClickEvent, Context, Entity, FontWeight, MouseButton, Rgba, Role, SharedString,
    Subscription, Window,
};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::Selectable;
use speakit_app::PlaybackStatus;

use crate::format;
use crate::icons::{icon, I};
use crate::state::State;
use crate::theme::Theme;

/// Speeds one click away.
pub const RATES: [f32; 8] = [0.8, 1.0, 1.2, 1.4, 1.6, 1.8, 2.0, 2.5];

/// Colours of the surface the controls are on.
#[derive(Clone, Copy)]
pub struct Ink {
    pub main: Rgba,
    pub soft: Rgba,
    pub hover: Rgba,
    /// The played part of the line and the Play button.
    pub accent: Rgba,
    pub on_accent: Rgba,
    /// The part of the line still to come, and audio that does not exist yet.
    pub ahead: Rgba,
    pub dim: Rgba,
    /// The surface itself; clear where it is not one colour.
    pub back: Rgba,
}

impl Ink {
    pub fn panel(t: &Theme) -> Self {
        Self {
            main: t.ink,
            soft: t.ink2,
            hover: t.fill2,
            accent: t.accent,
            on_accent: t.on_accent,
            ahead: t.tint(0.36),
            dim: t.fill2,
            back: t.panel,
        }
    }

    /// On the listening view's deep colours.
    pub fn over(t: &Theme) -> Self {
        let white = |a: f32| Rgba { r: 1.0, g: 1.0, b: 1.0, a };
        Self {
            main: white(1.0),
            soft: white(0.78),
            hover: white(0.16),
            accent: white(1.0),
            on_accent: t.look.accent(false),
            ahead: white(0.42),
            dim: white(0.2),
            back: white(0.0),
        }
    }
}

type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A round button with an icon or a short text.
#[derive(IntoElement)]
pub struct Control {
    id: &'static str,
    face: Face,
    label: SharedString,
    size: f32,
    ink: Ink,
    filled: bool,
    open: bool,
    /// Opens a popover, which listens for the press around this button.
    opens: bool,
    click: Option<Click>,
}

enum Face {
    Icon(I),
    Text(SharedString),
}

impl Control {
    pub fn new(id: &'static str, i: I, label: impl Into<SharedString>, ink: Ink) -> Self {
        Self { id, face: Face::Icon(i), label: label.into(), size: 32.0, ink, filled: false, open: false, opens: false, click: None }
    }

    pub fn text(id: &'static str, text: impl Into<SharedString>, label: impl Into<SharedString>, ink: Ink) -> Self {
        Self { face: Face::Text(text.into()), ..Self::new(id, I::Play, label, ink) }
    }

    pub fn size(self, size: f32) -> Self {
        Self { size, ..self }
    }

    pub fn filled(self) -> Self {
        Self { filled: true, ..self }
    }

    fn opens(self) -> Self {
        Self { opens: true, ..self }
    }

    pub fn on_click(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        Self { click: Some(Rc::new(f)), ..self }
    }
}

impl Selectable for Control {
    fn selected(self, open: bool) -> Self {
        Self { open, ..self }
    }
    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for Control {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (ink, label) = (self.ink, self.label.clone());
        let colour = if self.filled { ink.on_accent } else { ink.main };
        let wide = matches!(self.face, Face::Text(_));
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label)
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(self.size))
            .when(wide, |d| d.min_w(px(44.)).px_1p5())
            .when(!wide, |d| d.w(px(self.size)))
            .rounded_full()
            .border_2()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(ink.main))
            .cursor_pointer()
            .text_color(colour)
            .when(self.filled, |d| d.bg(ink.accent).hover(|s| s.opacity(0.88)))
            .when(!self.filled, |d| d.hover(|s| s.bg(ink.hover)))
            .when(self.open, |d| d.bg(ink.hover))
            .active(|s| s.opacity(0.7))
            .child(match self.face {
                Face::Icon(i) => icon(i).size(px(self.size * 0.56)).text_color(colour).into_any_element(),
                Face::Text(text) => {
                    div().text_sm().font_weight(FontWeight::MEDIUM).whitespace_nowrap().child(text).into_any_element()
                }
            })
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .tooltip_show_delay(Duration::from_millis(700))
            // A press here must not drag the window the control is in.
            .when(!self.opens, |d| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
            .when_some(self.click, |d, click| d.on_click(move |e, window, cx| click(e, window, cx)))
    }
}

/// Back, play or pause, and forward.
pub fn transport(s: &State, size: f32, ink: Ink) -> Vec<AnyElement> {
    use PlaybackStatus::*;
    let running = matches!(s.snapshot.status, Playing | Buffering | Preparing | LoadingVoice | Recovering);
    let skip = |id, i, label: &'static str, ms: f64| {
        Control::new(id, i, label, ink)
            .size(size)
            .on_click(move |_, _, cx| State::act(cx, |s, cx| s.control("skip", Some(ms), cx)))
            .into_any_element()
    };
    let (i, label) = if running { (I::Pause, "Pause") } else { (I::Play, "Play") };
    vec![
        skip("back", I::Back, "Back 10 seconds", -10_000.0),
        Control::new("toggle", i, label, ink)
            .size(size + 6.0)
            .filled()
            .on_click(|_, _, cx| State::act(cx, State::toggle))
            .into_any_element(),
        skip("forward", I::Forward, "Forward 10 seconds", 10_000.0),
    ]
}

pub fn stop(size: f32, ink: Ink) -> Control {
    Control::new("stop", I::Close, "Stop reading", ink)
        .size(size)
        .on_click(|_, _, cx| State::act(cx, |s, cx| s.control("stop", None, cx)))
}

pub fn mute(s: &State, size: f32, ink: Ink) -> Control {
    let silent = s.settings.volume == 0.0;
    let (i, label) = if silent { (I::Mute, "Unmute") } else { (I::Speaker, "Mute") };
    Control::new("mute", i, label, ink).size(size).on_click(|_, _, cx| State::act(cx, State::toggle_mute))
}

/// Speed as 0.1 steps, kept in range.
fn stepped(rate: f32, by: f32) -> f32 {
    ((rate + by).clamp(0.5, 3.0) * 10.0).round() / 10.0
}

/// The next quick speed after `rate`, starting over at the end.
pub fn next_rate(rate: f32) -> f32 {
    RATES.into_iter().find(|r| *r > rate + 0.05).unwrap_or(RATES[1])
}

/// Slower, the speed, and faster.
pub fn stepper(rate: f32, ink: Ink) -> impl IntoElement {
    let step = |id, i, label: &'static str, by: f32| {
        Control::new(id, i, label, ink)
            .size(28.0)
            .on_click(move |_, _, cx| State::act(cx, |s, cx| s.set_rate(stepped(s.settings.rate, by), cx)))
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(step("slower", I::Minus, "Slower", -0.1))
        .child(div().w(px(40.)).text_center().text_sm().font_weight(FontWeight::MEDIUM).child(format::rate(rate)))
        .child(step("faster", I::Plus, "Faster", 0.1))
}

/// A button with the speed; it opens the quick speeds and a stepper.
pub fn speed_menu(rate: f32, ink: Ink) -> impl IntoElement {
    let label = format!("Speed {}", format::rate(rate));
    Popover::new("speed-menu")
        .anchor(gpui::Anchor::BottomRight)
        .trigger(Control::text("speed", format::rate(rate), label, ink).opens())
        .content(|_, _, cx| {
            let t = Theme::get(cx);
            let ink = Ink::panel(&t);
            let rate = State::get(cx).settings.rate;
            div()
                .w(px(204.))
                .flex()
                .flex_col()
                .gap_2()
                .text_color(t.ink)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Speed"))
                        .child(stepper(rate, ink)),
                )
                .child(div().flex().flex_wrap().gap_1().children(RATES.into_iter().enumerate().map(|(i, r)| {
                    let on = (r - rate).abs() < 0.05;
                    div()
                        .id(("rate", i))
                        .role(Role::Button)
                        .aria_label(format!("Speed {}", format::rate(r)))
                        .aria_selected(on)
                        .tab_index(0)
                        .w(px(48.))
                        .py_1()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .focus_visible(|s| s.border_color(t.accent))
                        .text_sm()
                        .text_center()
                        .cursor_pointer()
                        .when(on, |d| d.bg(t.accent).text_color(t.on_accent))
                        .when(!on, |d| d.bg(t.fill).hover(|s| s.bg(t.fill2)))
                        .child(format::rate(r))
                        .on_click(move |_, _, cx| State::act(cx, |s, cx| s.set_rate(r, cx)))
                })))
        })
}

/// The volume slider; the saved volume and it follow each other.
pub struct Volume {
    slider: Entity<SliderState>,
    _subscriptions: [Subscription; 2],
}

impl Volume {
    pub fn new<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Self {
        let now = State::get(cx).settings.volume;
        let slider = cx.new(|_| SliderState::new().min(0.0).max(1.0).step(0.05).default_value(now));
        let moved = cx.subscribe(&slider, |_, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(SliderValue::Single(v)) = event {
                let v = *v;
                State::act(cx, |s, cx| s.set_volume(v, cx));
            }
        });
        let follow = slider.clone();
        let saved = cx.observe_in(&State::entity(cx), window, move |_, state, window, cx| {
            let v = state.read(cx).settings.volume;
            follow.update(cx, |s, cx| {
                if (s.value().start() - v).abs() > 0.02 {
                    s.set_value(v, window, cx);
                }
            });
        });
        Self { slider, _subscriptions: [moved, saved] }
    }

    pub fn element(&self, width: f32, ink: Ink) -> impl IntoElement {
        div()
            .w(px(width))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(Slider::new(&self.slider).accessibility_label("Volume").bg(ink.accent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_stay_on_their_steps() {
        assert_eq!(stepped(1.2, 0.1), 1.3);
        assert_eq!(stepped(3.0, 0.1), 3.0);
        assert_eq!(stepped(0.5, -0.1), 0.5);
        assert_eq!(next_rate(1.0), 1.2);
        assert_eq!(next_rate(1.3), 1.4);
        assert_eq!(next_rate(2.5), 1.0, "starts over at the normal speed");
    }
}
