//! The listening panel: everything about how the text sounds and looks,
//! beside the text.

use gpui::prelude::*;
use gpui::{div, px, App, Context, Div, FontWeight, Role, SharedString, Stateful, Window};
use serde_json::json;

use crate::format;
use crate::icons::{icon, I};
use crate::screens::settings::performance::{about, PROFILES};
use crate::screens::settings::slider::Saved;
use crate::shape::voice_shape;
use crate::state::{Screen, State};
use crate::theme::Theme;
use crate::ui;

pub const WIDTH: f32 = 284.0;

pub struct Panel {
    rate: Saved,
    volume: Saved,
    size: Saved,
}

impl Panel {
    pub fn new<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Self {
        Self {
            rate: Saved::new("Speed", (0.5, 3.0, 0.1), |s| s.settings.rate, State::set_rate, format::rate, window, cx),
            volume: Saved::new("Volume", (0.0, 1.0, 0.05), |s| s.settings.volume, State::set_volume, format::percent, window, cx),
            size: Saved::new(
                "Reading text size",
                (14.0, 28.0, 1.0),
                |s| s.settings.reading_font_size as f32,
                |s, v, cx| s.set(json!({ "readingFontSize": v as u8 }), cx),
                |v| format!("{v:.0} pt"),
                window,
                cx,
            ),
        }
    }

    pub fn element(&self, window: &Window, cx: &App) -> Stateful<Div> {
        let t = Theme::get(cx);
        let s = State::get(cx);
        let profile = s.settings.resource_profile;
        let font = if s.settings.reading_font == "sans" { "sans" } else { "serif" };
        let slider = |name: &'static str, slider: &Saved| {
            div().flex().flex_col().gap_1().child(div().text_sm().child(name)).child(slider.element(190., cx))
        };
        div()
            .id("listening-panel")
            .role(Role::Complementary)
            .aria_label("Listening options")
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .overflow_y_scroll()
            .bg(t.content)
            .rounded_br(gpui_kit::component::window_corner_radii(window, cx).bottom_right)
            .border_l_1()
            .border_color(t.line)
            .px_4()
            .pt_2()
            .pb_6()
            .flex()
            .flex_col()
            .gap_5()
            .child(part("Voice", cx).child(voice_button("panel-voice", cx)))
            .child(part("Sound", cx).child(slider("Speed", &self.rate)).child(slider("Volume", &self.volume)))
            .child(
                part("Performance", cx)
                    .child(div().flex().child(ui::segmented(
                        "panel-profile",
                        "Resource use",
                        &PROFILES,
                        profile,
                        |v, _, cx| State::act(cx, |s, cx| s.set(json!({ "resourceProfile": v }), cx)),
                        cx,
                    )))
                    .child(div().text_xs().text_color(t.ink2).child(about(profile)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .child(icon(I::Chip).text_color(t.accent))
                            .child(s.runs_on()),
                    ),
            )
            .child(
                part("Text", cx).child(slider("Size", &self.size)).child(div().flex().child(ui::segmented(
                    "panel-font",
                    "Reading font",
                    &[("serif", "Serif"), ("sans", "Sans-serif")],
                    font,
                    |v, _, cx| State::act(cx, |s, cx| s.set(json!({ "readingFont": v }), cx)),
                    cx,
                ))),
            )
    }
}

fn part(title: &'static str, cx: &App) -> Div {
    let t = Theme::get(cx);
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(t.ink2).child(title))
}

/// The current voice, with its shape; opens the Voices screen.
pub fn voice_button(id: &'static str, cx: &App) -> Stateful<Div> {
    let t = Theme::get(cx);
    let s = State::get(cx);
    let name = s.voice_name();
    let model: SharedString = s.voice().map_or("No voice yet".into(), |v| s.model_name(&v.model));
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(format!("Voice: {name}, {model}. Change voice"))
        .tab_index(0)
        .flex()
        .items_center()
        .gap_2p5()
        .min_w_0()
        .pl_1()
        .pr_2()
        .py_1()
        .rounded(px(12.))
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|s| s.border_color(t.accent))
        .hover(|s| s.bg(t.fill))
        .cursor_pointer()
        .child(div().size(px(42.)).flex_none().child(voice_shape(t.look, t.dark, 0.0, 0.0)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(name))
                .child(div().text_xs().text_color(t.ink2).truncate().child(model)),
        )
        .child(icon(I::Right).size_3p5().text_color(t.ink2))
        .on_click(|_, _, cx| {
            State::act(cx, |s, cx| {
                s.screen = Screen::Voices;
                cx.notify();
            })
        })
}
