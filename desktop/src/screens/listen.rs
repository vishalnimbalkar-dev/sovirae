//! The listening view: the text large over the voice's colours, covering
//! the whole main window.

use gpui::prelude::*;
use gpui::{
    div, linear_color_stop, linear_gradient, px, Context, Entity, FocusHandle, FontWeight, KeyDownEvent,
    Rgba, Role, Subscription, Window,
};
use gpui_kit::component::TitleBar;

use crate::icons::I;
use crate::player::bar::{self, PlayerBar};
use crate::player::controls::{Control, Ink};
use crate::player::motion::Spring;
use crate::player::reader::{Reader, Style};
use crate::shape::voice_shape;
use crate::state::State;
use crate::theme::Theme;
use crate::ui;
use crate::voice::Look;

/// Strength of the shape behind the text.
const SHAPE: f32 = 0.13;

pub struct Listen {
    state: Entity<State>,
    reader: Entity<Reader>,
    bar: Entity<PlayerBar>,
    focus: FocusHandle,
    /// Where the keyboard was before the view opened.
    before: Option<FocusHandle>,
    open: bool,
    shown: Spring,
    _subscription: Subscription,
}

impl Listen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = State::entity(cx);
        Self {
            _subscription: cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            reader: cx.new(|cx| Reader::new(Style::Stage, cx)),
            bar: cx.new(|cx| PlayerBar::over(window, cx)),
            focus: cx.focus_handle(),
            before: None,
            open: false,
            shown: Spring::new(0.0),
            state,
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.state.read(cx).listening;
        if open == self.open {
            return;
        }
        self.open = open;
        if open {
            self.before = window.focused(cx);
            self.focus.focus(window, cx);
            self.reader.update(cx, |r, cx| r.open(cx));
        } else if let Some(before) = self.before.take() {
            before.focus(window, cx);
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => State::act(cx, |s, cx| s.listen(false, cx)),
            // Space presses the focused button; elsewhere it plays or pauses.
            "space" if self.focus.is_focused(window) || self.reader.read(cx).focus().is_focused(window) => {
                State::act(cx, State::toggle)
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

/// `a` with some black mixed in, dark enough for white text.
fn deep(a: Rgba, keep: f32) -> Rgba {
    Rgba { r: a.r * keep, g: a.g * keep, b: a.b * keep, a: 1.0 }
}

/// The view's background, top and bottom.
fn backdrop(look: &Look) -> (Rgba, Rgba) {
    let main = look.accent(false);
    let second = look.second();
    let mixed = Rgba {
        r: main.r * 0.72 + second.r * 0.28,
        g: main.g * 0.72 + second.g * 0.28,
        b: main.b * 0.72 + second.b * 0.28,
        a: 1.0,
    };
    (deep(mixed, 0.46), deep(main, 0.28))
}

impl Render for Listen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.shown.target = if self.open { 1.0 } else { 0.0 };
        let moving = self.shown.tick(cx.reduce_motion());
        if moving {
            window.request_animation_frame();
        }
        if !self.open && !moving {
            return div().id("listen");
        }
        let t = Theme::get(cx);
        let ink = Ink::over(&t);
        let s = self.state.read(cx);
        let radii = gpui_kit::component::window_corner_radii(window, cx);
        let (top, bottom) = backdrop(&t.look);
        let shown = self.shown.value.clamp(0.0, 1.0);
        let title = match bar::source(s) {
            Some(from) => format!("{} reads from {from}", bar::voice(s)),
            None => format!("{} reads to you", bar::voice(s)),
        };
        // Turns slowly with the reading; it stands still when the voice does.
        let drift = s.position_ms() / 9_000.0;
        let size = window.viewport_size();
        let blob = size.width.max(size.height) * 1.15;
        div()
            .id("listen")
            .role(Role::Dialog)
            .aria_label("Listening view")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .occlude()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            // Rises into place.
            .top(px(28.0 * (1.0 - self.shown.value)))
            .opacity(shown)
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .bg(linear_gradient(180.0, linear_color_stop(top, 0.0), linear_color_stop(bottom, 1.0)))
            .text_color(ink.main)
            .child(
                div()
                    .absolute()
                    .left(size.width * 0.42)
                    .top(size.height * -0.35)
                    .size(blob)
                    .opacity(SHAPE)
                    .child(voice_shape(t.look, t.dark, drift, 0.4)),
            )
            .child(
                TitleBar::new()
                    .h(px(ui::HEADER))
                    .pl(px(if cfg!(target_os = "macos") { 88.0 } else { 20.0 }))
                    .bg(gpui::transparent_black())
                    .text_color(ink.main)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .justify_between()
                            .pr_3()
                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).truncate().child(title))
                            .child(
                                Control::new("leave", I::Shrink, "Close the listening view (Esc)", ink)
                                    .on_click(|_, _, cx| State::act(cx, |s, cx| s.listen(false, cx))),
                            ),
                    ),
            )
            .child(div().relative().flex_1().min_h_0().child(self.reader.clone()))
            .child(self.bar.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::reader::STAGE_REST;

    fn luminance(c: Rgba) -> f32 {
        let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }

    #[test]
    fn dimmed_sentences_stay_readable_in_every_voice() {
        for i in 0..200 {
            let (top, bottom) = backdrop(&Look::of(Some(&format!("kokoro:{i}"))));
            // The shape behind the text lightens it by at most its own strength.
            let lit = |c: Rgba| Rgba {
                r: c.r + (1.0 - c.r) * SHAPE * 0.7,
                g: c.g + (1.0 - c.g) * SHAPE * 0.7,
                b: c.b + (1.0 - c.b) * SHAPE * 0.7,
                a: 1.0,
            };
            for back in [top, lit(top), bottom, lit(bottom)] {
                let over = |v: f32| v * (1.0 - STAGE_REST) + STAGE_REST;
                let text = Rgba { r: over(back.r), g: over(back.g), b: over(back.b), a: 1.0 };
                let ratio = (luminance(text) + 0.05) / (luminance(back) + 0.05);
                assert!(ratio >= 4.5, "voice {i}: {ratio}");
            }
        }
    }
}
