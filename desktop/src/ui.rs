//! Pieces every screen shares, so spacing, focus, and labels match.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    div, px, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, InteractiveElement, IntoElement, Role,
    SharedString, Stateful, Styled, Window,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _, TitleBar};

use crate::icons::{icon, I};
use crate::state::State;
use crate::theme::Theme;

/// Height of the row that holds the window buttons and a page's title.
pub const HEADER: f32 = 52.0;
/// Text columns and settings stay readable on wide windows.
pub const COLUMN: f32 = 720.0;

/// A page's top row: title, one line about it, and its actions. Dragging it
/// moves the window. It also holds the window buttons on Windows and Linux.
pub fn header(title: impl Into<SharedString>, about: impl Into<SharedString>, actions: impl IntoElement, cx: &App) -> TitleBar {
    let t = Theme::get(cx);
    TitleBar::new().h(px(HEADER)).pl_5().bg(t.content).child(
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_4()
            .pr_3()
            .child(
                div()
                    .min_w_0()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).truncate().child(title.into()))
                    .child(div().text_xs().text_color(t.ink2).truncate().child(about.into())),
            )
            .child(div().flex().flex_none().items_center().gap_1p5().child(actions)),
    )
}

/// An icon-only button. The label is read out and shown as a tooltip.
pub fn icon_button(id: impl Into<ElementId>, i: I, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id).ghost().icon(i).accessibility_label(label.clone()).tooltip(label)
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).label(label)
}

pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).label(label).primary()
}

/// The title over a group of rows.
pub fn section(title: impl Into<SharedString>, about: Option<&'static str>, cx: &App) -> Div {
    let t = Theme::get(cx);
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .px_1()
        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .when_some(about, |d, about| d.child(div().text_xs().text_color(t.ink2).child(about)))
}

/// Rows on one shared surface, with a line between them.
pub fn group(rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let t = Theme::get(cx);
    div().flex().flex_col().rounded(px(12.)).bg(t.panel).children(rows.into_iter().enumerate().map(|(i, row)| {
        div().mx_4().when(i > 0, |d| d.border_t_1().border_color(t.line)).child(row).into_any_element()
    }))
}

/// A setting: its name, a short explanation, and its control.
pub fn row(label: impl Into<SharedString>, hint: Option<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    let t = Theme::get(cx);
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_6()
        .py_2p5()
        .min_h(px(46.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().child(label.into()))
                .when_some(hint, |d, hint| d.child(div().text_xs().text_color(t.ink2).child(hint))),
        )
        .child(div().flex().flex_none().items_center().gap_2().child(control))
}

pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    enabled: bool,
    change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Switch {
    Switch::new(id)
        .accessibility_label(label)
        .checked(on)
        .disabled(!enabled)
        .on_change(move |on, window, cx| change(*on, window, cx))
}

/// A choice between a few short options, all visible.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    options: &[(T, &'static str)],
    chosen: T,
    change: impl Fn(T, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let t = Theme::get(cx);
    let change = Rc::new(change);
    let count = options.len();
    div()
        .id(id)
        .role(Role::RadioGroup)
        .aria_label(label)
        .flex()
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(9.))
        .bg(t.fill)
        .children(options.iter().enumerate().map(|(i, &(value, text))| {
            let on = value == chosen;
            let change = change.clone();
            div()
                .id((id, i))
                .role(Role::RadioButton)
                .aria_label(text)
                .aria_toggled(on.into())
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .tab_index(0)
                .focus_visible(|s| s.border_color(t.accent))
                .border_1()
                .border_color(gpui::transparent_black())
                .px_2p5()
                .py_1()
                .rounded(px(7.))
                .text_sm()
                .cursor_pointer()
                .when(on, |d| d.bg(t.raise).shadow_xs().font_weight(FontWeight::MEDIUM))
                .when(!on, |d| d.hover(|s| s.bg(t.fill)))
                .child(text)
                .on_click(move |_: &ClickEvent, window, cx| change(value, window, cx))
        }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Good,
    Warn,
    Bad,
    Accent,
}

/// A short status, such as "Ready" or "In use".
pub fn badge(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let t = Theme::get(cx);
    let (colour, i) = match tone {
        Tone::Plain => (t.ink2, None),
        Tone::Good => (t.ok, Some(I::Check)),
        Tone::Warn => (t.warn, Some(I::Warn)),
        Tone::Bad => (t.bad, Some(I::Warn)),
        Tone::Accent => (t.accent, None),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .text_xs()
        .bg(t.fill)
        .text_color(colour)
        .when_some(i, |d, i| d.child(icon(i).size_3().text_color(colour)))
        .child(text.into())
}

/// A message across the top of a page, with what can be done about it.
pub fn banner(text: impl Into<SharedString>, tone: Tone, actions: impl IntoElement, cx: &App) -> Stateful<Div> {
    let t = Theme::get(cx);
    let text = text.into();
    let colour = if tone == Tone::Bad { t.bad } else { t.warn };
    div()
        .id("banner")
        .role(Role::Alert)
        .aria_label(text.clone())
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_2()
        .rounded(px(12.))
        .bg(gpui::Rgba { a: 0.12, ..colour })
        .child(icon(I::Warn).text_color(colour))
        .child(div().flex_1().min_w_0().text_sm().child(text))
        .child(div().flex().flex_none().gap_1p5().child(actions))
}

/// What the app logic reported, until it is dismissed. Every screen shows it.
pub fn notice(cx: &App) -> Option<Stateful<Div>> {
    let notice = State::get(cx).notice.clone()?;
    let dismiss = |cx: &mut App| {
        State::act(cx, |s, cx| {
            s.notice = None;
            cx.notify();
        })
    };
    let actions = div()
        .flex()
        .gap_1p5()
        .when(notice.action == Some("readFirstPart"), |d| {
            d.child(primary("notice-first-part", "Read first part").small().on_click(move |_, _, cx| {
                State::get(cx).core.speak_clipboard(true);
                dismiss(cx);
            }))
        })
        .child(button("dismiss", "Dismiss").small().on_click(move |_, _, cx| dismiss(cx)));
    Some(banner(notice.message, Tone::Warn, actions, cx))
}

/// What to show when there is nothing yet: what goes here and how to start.
pub fn empty(title: impl Into<SharedString>, about: impl Into<SharedString>, actions: impl IntoElement, cx: &App) -> Div {
    let t = Theme::get(cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .child(div().text_2xl().font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .child(div().max_w(px(440.)).text_center().text_sm().text_color(t.ink2).child(about.into()))
        .child(div().flex().gap_2().mt_3().child(actions))
}

/// Keys as people write them on this system: `Ctrl+Shift+R` or `⌘⌥R`.
pub fn keys(binding: &str, cx: &App) -> Div {
    let t = Theme::get(cx);
    div().flex().gap_1().children(key_parts(binding).into_iter().map(|k| {
        div()
            .min_w(px(22.))
            .px_1p5()
            .py_0p5()
            .rounded(px(6.))
            .border_1()
            .border_color(t.line)
            .bg(t.content)
            .text_xs()
            .text_center()
            .child(k)
    }))
}

pub fn key_parts(binding: &str) -> Vec<SharedString> {
    let mac = cfg!(target_os = "macos");
    binding
        .split('+')
        .map(|part| match part.trim() {
            "Command" | "Super" | "Meta" if mac => "⌘".into(),
            "Command" | "Super" | "Meta" if cfg!(windows) => "Win".into(),
            "Command" | "Super" | "Meta" => "Super".into(),
            "Alt" | "Option" if mac => "⌥".into(),
            "Control" | "Ctrl" if mac => "⌃".into(),
            "Control" | "Ctrl" => "Ctrl".into(),
            "Shift" if mac => "⇧".into(),
            "ArrowLeft" => "←".into(),
            "ArrowRight" => "→".into(),
            "ArrowUp" => "↑".into(),
            "ArrowDown" => "↓".into(),
            other => SharedString::from(other.to_string()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::key_parts;

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn keys_are_written_out() {
        assert_eq!(key_parts("Control+Shift+ArrowLeft"), ["Ctrl", "Shift", "←"]);
        assert_eq!(key_parts("Control+Shift+Space"), ["Ctrl", "Shift", "Space"]);
    }
}
