//! A button showing a voice that opens a searchable list of all voices.
//!
//! ```ignore
//! let picker = cx.new(|cx| {
//!     VoicePicker::new("Voice for this project", window, cx, |id, _window, cx| { /* save it */ })
//! });
//! picker.update(cx, |p, cx| p.set_current(project.voice.clone(), cx));
//! // in render: .child(picker.clone())
//! ```

use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    div, px, uniform_list, AnyElement, App, Context, Entity, FontWeight, KeyDownEvent, Role, ScrollStrategy,
    SharedString, Subscription, UniformListScrollHandle, Window,
};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use speakit_app::VoiceInfo;

use super::filter;
use crate::format;
use crate::icons::{icon, I};
use crate::shape::voice_shape;
use crate::state::State;
use crate::theme::Theme;

const ROW: f32 = 36.0;

type OnPick = Rc<dyn Fn(&str, &mut Window, &mut App)>;

#[derive(Clone)]
enum Entry {
    /// "Kokoro 82M, English (US)"
    Heading(SharedString),
    Voice(VoiceInfo),
}

pub struct VoicePicker {
    label: SharedString,
    current: Option<String>,
    on_pick: OnPick,
    open: bool,
    disabled: bool,
    search: Entity<InputState>,
    entries: Rc<Vec<Entry>>,
    /// The entry Enter would choose.
    cursor: usize,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl VoicePicker {
    /// `label` names the control for screen readers. `on_pick` gets the id.
    pub fn new(
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search voices or languages"));
        let subscriptions = vec![
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh(cx);
                }
            }),
            cx.observe(&State::entity(cx), |this, _, cx| {
                if this.open {
                    this.refresh(cx);
                }
                cx.notify();
            }),
        ];
        Self {
            label: label.into(),
            current: None,
            on_pick: Rc::new(on_pick),
            open: false,
            disabled: false,
            search,
            entries: Rc::default(),
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// The voice shown on the button; `None` is the app's own choice.
    pub fn set_current(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.current != id {
            self.current = id;
            cx.notify();
        }
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.open &= !disabled;
            cx.notify();
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        let s = State::get(cx);
        let entries = entries(&s.voices, &query, |model| s.model_name(model));
        let current = self.current.as_deref().or(s.voice().map(|v| v.id.as_str()));
        self.cursor = entries
            .iter()
            .position(|e| query.is_empty() && matches!(e, Entry::Voice(v) if Some(v.id.as_str()) == current))
            .or_else(|| entries.iter().position(|e| matches!(e, Entry::Voice(_))))
            .unwrap_or(0);
        self.entries = Rc::new(entries);
        self.scroll.scroll_to_item(self.cursor, ScrollStrategy::Center);
        cx.notify();
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = open && !self.disabled;
        if self.open {
            self.search.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.focus(window, cx);
            });
            self.refresh(cx);
        }
        cx.notify();
    }

    fn choose(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.current = Some(id.to_string());
        cx.notify();
        let (on_pick, id) = (self.on_pick.clone(), id.to_string());
        // The callback may update this picker, so it runs after this update.
        window.defer(cx, move |window, cx| on_pick(&id, window, cx));
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let step = match event.keystroke.key.as_str() {
            "down" => 1,
            "up" => -1,
            "enter" => {
                if let Some(Entry::Voice(v)) = self.entries.get(self.cursor).cloned() {
                    self.choose(&v.id, window, cx);
                }
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        let mut at = self.cursor as isize;
        loop {
            at += step;
            match self.entries.get(at.max(-1) as usize) {
                Some(Entry::Voice(_)) => break,
                Some(Entry::Heading(_)) => {}
                None => return,
            }
        }
        self.cursor = at as usize;
        self.scroll.scroll_to_item(self.cursor, ScrollStrategy::Center);
        cx.notify();
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        match &self.entries[i] {
            Entry::Heading(text) => div()
                .w_full()
                .h(px(ROW))
                .px_2()
                .pb_1()
                .flex()
                .items_end()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.ink2)
                .child(text.clone())
                .into_any_element(),
            Entry::Voice(v) => {
                let chosen = Some(&v.id) == self.current.as_ref();
                let name = SharedString::from(format::voice_name(&v.name).to_string());
                let id = v.id.clone();
                div()
                    .id(("voice", i))
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(chosen)
                    .w_full()
                    .h(px(ROW))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(8.))
                    .text_sm()
                    .cursor_pointer()
                    .when(i == self.cursor, |d| d.bg(t.fill2))
                    .hover(|s| s.bg(t.fill))
                    .child(div().size(px(26.)).child(voice_shape(State::get(cx).look(&v.id), t.dark, 0.0, 0.0)))
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .when(chosen, |d| d.child(icon(I::Check).text_color(t.accent)))
                    .on_click(cx.listener(move |this, _, window, cx| this.choose(&id, window, cx)))
                    .into_any_element()
            }
        }
    }
}

/// Voices that match, under headings by model and then language.
fn entries(voices: &[VoiceInfo], query: &str, model_name: impl Fn(&str) -> SharedString) -> Vec<Entry> {
    let mut models: Vec<&str> = Vec::new();
    for v in voices {
        if !models.contains(&v.model.as_str()) {
            models.push(&v.model);
        }
    }
    // Downloaded voices first: someone fetched them to use them.
    models.sort_by_key(|m| *m == "system");
    let mut out = Vec::new();
    for model in models {
        let name = model_name(model);
        let matching = voices.iter().filter(|v| {
            v.model == model && (filter::found(v, query) || !query.trim().is_empty() && in_model(&name, query))
        });
        let mut language = None;
        for v in filter::by_language(matching.cloned()) {
            let this = format::language(&v.language);
            if language.as_ref() != Some(&this) {
                out.push(Entry::Heading(format!("{name}, {this}").into()));
                language = Some(this);
            }
            out.push(Entry::Voice(v));
        }
    }
    out
}

fn in_model(name: &str, query: &str) -> bool {
    name.to_lowercase().contains(query.trim().to_lowercase().as_str())
}

impl Render for VoicePicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let s = State::get(cx);
        let voice = match self.current.as_deref() {
            Some(id) => s.voices.iter().find(|v| v.id == id),
            None => s.voice(),
        };
        let (id, name, about): (Option<String>, SharedString, SharedString) = match (voice, &self.current) {
            (Some(v), _) => (
                Some(v.id.clone()),
                format::voice_name(&v.name).to_string().into(),
                format!("{}, {}", s.model_name(&v.model), format::language(&v.language)).into(),
            ),
            // Its model was deleted since.
            (None, Some(id)) => (Some(id.clone()), speakit_app::voice_display(id).into(), "Not downloaded".into()),
            (None, None) => (None, "Choose a voice".into(), "No voice yet".into()),
        };
        let look = id.as_deref().map_or(t.look, |id| s.look(id));
        let view = cx.entity();
        let trigger = Button::new("voice-picker")
            .outline()
            .disabled(self.disabled)
            .h(px(52.))
            .w_full()
            .accessibility_label(format!("{}: {name}", self.label))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().size(px(38.)).flex_none().child(voice_shape(look, t.dark, 0.0, 0.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_left()
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(name))
                            .child(div().text_xs().text_color(t.ink2).truncate().child(about)),
                    )
                    .child(icon(I::Chevrons).text_color(t.ink2)),
            );
        let on_open = view.clone();
        Popover::new("voice-popover")
            .open(self.open)
            .on_open_change(move |open, window, cx| on_open.update(cx, |this, cx| this.set_open(*open, window, cx)))
            .trigger_style(gpui::StyleRefinement::default().w_full())
            .trigger(trigger)
            .p_2()
            .content(move |_, _, cx| view.update(cx, |this, cx| this.list(cx)))
    }
}

impl VoicePicker {
    fn list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let count = self.entries.len();
        let height = (count as f32 * ROW).clamp(ROW * 2.0, ROW * 9.0);
        div()
            .w(px(320.))
            .flex()
            .flex_col()
            .gap_2()
            .capture_key_down(cx.listener(Self::key))
            .child(
                Input::new(&self.search)
                    .small()
                    .prefix(Icon::from(I::Search).small().text_color(t.ink2))
                    .aria_label("Search voices or languages"),
            )
            .child(
                div().relative().h(px(height)).when(count == 0, |d| {
                    d.child(div().p_2().text_sm().text_color(t.ink2).child("No voice matches."))
                }).when(count > 0, |d| {
                    d.child(
                        uniform_list(
                            "voices",
                            count,
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                // The list may have shrunk since it was laid out.
                                range.filter(|i| *i < this.entries.len()).map(|i| this.row(i, cx)).collect::<Vec<_>>()
                            }),
                        )
                        .size_full()
                        .track_scroll(&self.scroll),
                    )
                    .vertical_scrollbar(&self.scroll)
                }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::super::filter::voice;
    use super::*;

    #[test]
    fn entries_are_grouped_by_model_then_language() {
        let voices = [
            voice("en-us", "English (America)", "en-US", None, "system"),
            voice("k:heart", "Heart", "en-US", Some("female"), "k"),
            voice("k:dora", "Dora", "es-ES", Some("female"), "k"),
            voice("k:adam", "Adam", "en-US", Some("male"), "k"),
        ];
        let show = |query: &str| -> Vec<String> {
            let name = |m: &str| SharedString::from(if m == "k" { "Kokoro 82M" } else { "System voices" });
            entries(&voices, query, name)
                .into_iter()
                .map(|e| match e {
                    Entry::Heading(h) => format!("# {h}"),
                    Entry::Voice(v) => v.name,
                })
                .collect()
        };
        assert_eq!(
            show(""),
            [
                "# Kokoro 82M, English (US)", "Heart", "Adam",
                "# Kokoro 82M, Spanish (Spain)", "Dora",
                "# System voices, English (US)", "English (America)",
            ]
        );
        assert_eq!(show("dora"), ["# Kokoro 82M, Spanish (Spain)", "Dora"]);
        assert_eq!(show("kokoro").len(), 5);
        assert!(show("nobody").is_empty());
    }
}
