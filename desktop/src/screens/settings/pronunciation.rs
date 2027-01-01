//! "Written as" and "spoken as" pairs.

use gpui::prelude::*;
use gpui::{div, px, Context, Entity, Subscription, Window};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _};
use serde_json::json;
use speakit_app::PronunciationRule;

use crate::icons::{icon, I};
use crate::state::State;
use crate::theme::Theme;
use crate::ui;

struct Row {
    from: Entity<InputState>,
    to: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

pub struct Pronunciation {
    /// The saved rules the rows were made from.
    saved: Vec<PronunciationRule>,
    rows: Vec<Row>,
    from: Entity<InputState>,
    to: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl Pronunciation {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let from = cx.new(|cx| InputState::new(window, cx).placeholder("Written as, e.g. GIF"));
        let to = cx.new(|cx| InputState::new(window, cx).placeholder("Spoken as, e.g. jif"));
        let state = State::entity(cx);
        let enter = |this: &mut Self, _: &Entity<InputState>, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>| match event {
            InputEvent::PressEnter { .. } => this.add(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        };
        let subscriptions = vec![
            cx.subscribe_in(&from, window, enter),
            cx.subscribe_in(&to, window, enter),
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
        ];
        let mut this = Self { saved: Vec::new(), rows: Vec::new(), from, to, _subscriptions: subscriptions };
        this.sync(window, cx);
        this
    }

    /// Rebuilds the rows when the saved rules changed.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rules = &State::get(cx).settings.pronunciations;
        if *rules == self.saved {
            return;
        }
        self.saved = rules.clone();
        if self.edited(cx) == self.saved {
            // Saved from these very fields; one of them is being typed in.
            return cx.notify();
        }
        self.rows = self.saved.clone().iter().map(|rule| self.row(rule, window, cx)).collect();
        cx.notify();
    }

    fn row(&self, rule: &PronunciationRule, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let mut input = |value: &str, hint: &'static str| {
            let value = value.to_string();
            cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(value))
        };
        let (from, to) = (input(&rule.from, "Written as"), input(&rule.to, "Skip this word"));
        let commit = |this: &mut Self, _: &Entity<InputState>, event: &InputEvent, _: &mut Window, cx: &mut Context<Self>| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.save(this.edited(cx), cx);
            }
        };
        let subscriptions = [cx.subscribe_in(&from, window, commit), cx.subscribe_in(&to, window, commit)];
        Row { from, to, _subscriptions: subscriptions }
    }

    fn edited(&self, cx: &Context<Self>) -> Vec<PronunciationRule> {
        self.rows.iter().map(|r| rule(&r.from, &r.to, cx)).filter(|r| !r.from.is_empty()).collect()
    }

    fn save(&mut self, rules: Vec<PronunciationRule>, cx: &mut Context<Self>) {
        if rules != self.saved {
            State::act(cx, |s, cx| s.set(json!({ "pronunciations": rules }), cx));
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = rule(&self.from, &self.to, cx);
        if new.from.is_empty() {
            return;
        }
        let mut rules = self.edited(cx);
        match rules.iter_mut().find(|r| r.from.eq_ignore_ascii_case(&new.from)) {
            Some(old) => *old = new,
            None => rules.push(new),
        }
        self.save(rules, cx);
        for input in [&self.from, &self.to] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.from.update(cx, |s, cx| s.focus(window, cx));
    }

    fn remove(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut rules = self.edited(cx);
        if index < rules.len() {
            rules.remove(index);
            self.save(rules, cx);
        }
    }
}

fn rule(from: &Entity<InputState>, to: &Entity<InputState>, cx: &Context<Pronunciation>) -> PronunciationRule {
    let clean = |i: &Entity<InputState>| i.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ");
    PronunciationRule { from: clean(from), to: clean(to) }
}

impl Render for Pronunciation {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let line = || div().flex().items_center().gap_2().py_2();
        let arrow = || icon(I::Right).text_color(t.ink3);
        let ready = !self.from.read(cx).value().trim().is_empty();
        let mut rows: Vec<gpui::AnyElement> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                line()
                    .child(div().flex_1().child(Input::new(&r.from).small().aria_label(format!("Written as, rule {}", i + 1))))
                    .child(arrow())
                    .child(div().flex_1().child(Input::new(&r.to).small().aria_label(format!("Spoken as, rule {}", i + 1))))
                    .child(
                        ui::icon_button(("remove", i), I::Close, format!("Remove the rule for {}", r.from.read(cx).value()))
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(i, cx))),
                    )
                    .into_any_element()
            })
            .collect();
        rows.push(
            line()
                .child(div().flex_1().child(Input::new(&self.from).small().aria_label("New rule, written as")))
                .child(arrow())
                .child(div().flex_1().child(Input::new(&self.to).small().aria_label("New rule, spoken as")))
                .child(
                    div().min_w(px(28.)).child(
                        ui::primary("add-rule", "Add")
                            .small()
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
                )
                .into_any_element(),
        );
        div().flex().flex_col().gap_2().child(ui::group(rows, cx)).child(
            div()
                .px_1()
                .text_xs()
                .text_color(t.ink2)
                .child("Matches whole words in any case, and phrases such as “New York”. Leave “Spoken as” empty to skip a word."),
        )
    }
}
