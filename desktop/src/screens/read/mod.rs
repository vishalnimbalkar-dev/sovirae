//! Read: paste or type text, listen to it, and follow along.

mod follow;
mod panel;
mod text;

use gpui::prelude::*;
use gpui::{div, px, relative, AnyElement, App, Context, Entity, SharedString, Subscription, Window};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _};
use speakit_app::SourceKind;

use self::follow::Follow;
use self::panel::{voice_button, Panel};
use crate::format::{self, MAX_TEXT_UTF16};
use crate::icons::I;
use crate::state::State;
use crate::theme::Theme;
use crate::ui::{self, Tone};

/// Below this window width the panel lies over the text instead of beside it.
const PANEL_BESIDE: f32 = 980.0;

const SAMPLE: &str = "A common swift can stay in the air for ten months without landing. It eats up there, \
drinks up there, and sleeps up there too.\n\nResearchers in Sweden fitted tiny recorders to a group of swifts and \
followed them for a full year. Some birds came down for a night or two in winter. A few never landed at all until it \
was time to nest again.\n\nNobody has measured exactly how a swift sleeps. One clue is the climb it makes at dawn and \
dusk, rising to about two and a half kilometres. On the way back down it glides, barely moving its wings. That long, \
quiet descent may be the closest thing it has to a bed.";

/// What the editor's text amounts to, counted once per change.
#[derive(Default, Clone, Copy)]
struct Counts {
    words: usize,
    /// Nothing but white space.
    blank: bool,
    too_long: bool,
}

impl Counts {
    fn of(text: &str) -> Self {
        Self {
            words: format::word_count(text),
            blank: text.trim().is_empty(),
            // A UTF-16 unit takes at least one byte, so short text needs no count.
            too_long: text.len() > MAX_TEXT_UTF16 && text.encode_utf16().count() > MAX_TEXT_UTF16,
        }
    }
}

pub struct Read {
    state: Entity<State>,
    editor: Entity<TextareaState>,
    counts: Counts,
    /// Listen was pressed on a text that is too long to read whole.
    ask_first_part: bool,
    paste_error: Option<SharedString>,
    /// Listen was pressed; the next typed-in reading is this text.
    waiting: bool,
    /// Show the editor although its text is being read.
    editing: bool,
    follow: Entity<Follow>,
    panel: Panel,
    /// The panel lies over the text (narrow windows only).
    over: bool,
    _subscriptions: Vec<Subscription>,
}

impl Read {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = State::entity(cx);
        let draft = state.read(cx).draft.clone();
        let counts = Counts::of(&draft);
        let editor = cx.new(|cx| TextareaState::new(window, cx).default_value(draft));
        editor.update(cx, |e, cx| e.focus(window, cx));
        let subscriptions = vec![
            cx.observe_in(&state, window, |this, _, window, cx| this.sync(window, cx)),
            cx.subscribe_in(&editor, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => this.changed(cx),
                InputEvent::PressEnter { secondary: true, .. } => this.listen(false, cx),
                _ => {}
            }),
        ];
        Self {
            state,
            editor,
            counts,
            ask_first_part: false,
            paste_error: None,
            waiting: false,
            editing: false,
            follow: cx.new(|cx| Follow::new(window, cx)),
            panel: Panel::new(window, cx),
            over: false,
            _subscriptions: subscriptions,
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.reading_shown(cx);
        let s = self.state.read(cx);
        let typed = s.snapshot.source.as_ref().is_some_and(|s| s.kind == SourceKind::Manual);
        let id = s.snapshot.session_id;
        if self.waiting && typed && s.active() && s.draft_session != Some(id) {
            self.waiting = false;
            self.editing = false;
            self.state.update(cx, |s, _| s.draft_session = Some(id));
        }
        let now = self.reading_shown(cx);
        if now && !was {
            self.follow.update(cx, |f, cx| f.focus(window, cx));
        }
        cx.notify();
    }

    /// The text in the editor is the one being read.
    fn reading_draft(&self, cx: &App) -> bool {
        let s = self.state.read(cx);
        s.active()
            && s.draft_session == Some(s.snapshot.session_id)
            && s.document.as_ref().is_some_and(|d| d.session_id == s.snapshot.session_id)
    }

    fn reading_shown(&self, cx: &App) -> bool {
        self.reading_draft(cx) && !self.editing
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let value = self.editor.read(cx).value();
        self.counts = Counts::of(&value);
        self.paste_error = None;
        self.ask_first_part &= self.counts.too_long;
        // Nothing else shows the draft, so nobody needs to be told.
        self.state.update(cx, |s, _| s.draft = value);
        cx.notify();
    }

    fn listen(&mut self, first_part: bool, cx: &mut Context<Self>) {
        if self.counts.blank {
            return;
        }
        if self.counts.too_long && !first_part {
            self.ask_first_part = true;
            cx.notify();
            return;
        }
        self.ask_first_part = false;
        self.waiting = true;
        let s = self.state.read(cx);
        s.core.speak_text(s.draft.to_string(), first_part);
        cx.notify();
    }

    /// Replaces the text as one step that Undo takes back.
    fn replace(&mut self, text: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| {
            e.select_all(window, cx);
            e.replace(text, window, cx);
            e.set_selected_range(0..0, cx);
            e.set_scroll_offset(gpui::Point::default(), cx);
            e.focus(window, cx);
        });
        self.changed(cx);
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_error = None;
        // Another app may hold the clipboard for a moment.
        let text = cx.background_spawn(async { speakit_app::read_clipboard_text() });
        cx.spawn_in(window, async move |this, cx| {
            let text = text.await;
            let _ = this.update_in(cx, |this, window, cx| match text {
                Ok(text) => this.replace(text.replace("\r\n", "\n").into(), window, cx),
                Err(e) => {
                    this.paste_error = Some(e.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = true;
        self.editor.update(cx, |e, cx| e.focus(window, cx));
        cx.notify();
    }

    fn banners(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if self.ask_first_part {
            out.push(
                ui::banner(
                    "This text is longer than 200,000 characters. Sovirae can read the first part, ending at a sentence.",
                    Tone::Warn,
                    div()
                        .flex()
                        .gap_1p5()
                        .child(ui::primary("first-part", "Read first part").small().on_click(cx.listener(|this, _, _, cx| this.listen(true, cx))))
                        .child(ui::button("keep-whole", "Cancel").small().on_click(cx.listener(|this, _, _, cx| {
                            this.ask_first_part = false;
                            cx.notify();
                        }))),
                    cx,
                )
                .into_any_element(),
            );
        }
        out.extend(ui::notice(cx).map(IntoElement::into_any_element));
        out
    }

    fn editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let settings = &self.state.read(cx).settings;
        let family = if settings.reading_font == "sans" { t.font.clone() } else { t.serif.clone() };
        let size = settings.reading_font_size as f32;
        let empty = self.editor.read(cx).text().len() == 0;
        div()
            .size_full()
            .relative()
            .flex()
            .justify_center()
            .child(
                div().w_full().max_w(px(ui::COLUMN + 48.)).h_full().px_3().child(
                    Textarea::new(&self.editor)
                        .appearance(false)
                        .bordered(false)
                        .aria_label("Text to read aloud")
                        .h(relative(1.))
                        .font_family(family)
                        .text_size(px(size))
                        .line_height(relative(1.6)),
                ),
            )
            .when(empty, |d| d.child(div().absolute().inset_0().child(self.welcome(cx))))
            .into_any_element()
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let settings = &self.state.read(cx).settings;
        let actions = div()
            .flex()
            .gap_2()
            .occlude()
            .child(ui::primary("paste-first", "Paste").icon(I::Clipboard).on_click(cx.listener(|this, _, window, cx| this.paste(window, cx))))
            .child(ui::button("sample", "Use sample text").on_click(cx.listener(|this, _, window, cx| this.replace(SAMPLE.into(), window, cx))));
        ui::empty("Paste something to hear it", "Or click here and start typing.", actions, cx)
            .when_some(self.paste_error.clone(), |d, e| {
                d.child(div().id("paste-error").role(gpui::Role::Alert).aria_label(e.clone()).text_sm().text_color(t.bad).child(e))
            })
            .when(!settings.hotkeys_paused, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .items_center()
                        .gap_1p5()
                        .mt_4()
                        .text_xs()
                        .text_color(t.ink2)
                        .child("To hear text from any app, copy it and press")
                        .child(ui::keys(&settings.shortcuts.speak_clipboard, cx).text_color(t.ink)),
                )
            })
    }

    /// The main action, with the voice that will read.
    fn listen_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let busy = self.state.read(cx).active();
        let hint = if cfg!(target_os = "macos") { "⌘ Return" } else { "Ctrl+Enter" };
        let label = match (busy, self.reading_draft(cx)) {
            (false, _) => "Listen",
            (_, true) => "Read again",
            _ => "Read this text instead",
        };
        let button = ui::primary("listen", label)
            .icon(I::Play)
            .large()
            .rounded(px(999.))
            .disabled(self.counts.blank)
            .tooltip(format!("{label} ({hint})"))
            .on_click(cx.listener(|this, _, _, cx| this.listen(false, cx)));
        div()
            .flex()
            .flex_none()
            .justify_center()
            .px_4()
            .pt_2()
            .pb_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .w_full()
                    .max_w(px(460.))
                    .p_1p5()
                    .rounded_full()
                    .border_1()
                    .border_color(t.line)
                    .bg(t.panel)
                    .shadow_md()
                    .child(voice_button("bar-voice", cx).flex_1().rounded_full())
                    .child(button),
            )
            .into_any_element()
    }
}

impl Render for Read {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let beside = window.viewport_size().width >= px(PANEL_BESIDE);
        if beside {
            self.over = false;
        }
        let reading = self.reading_shown(cx);
        let can_return = self.reading_draft(cx) && self.editing;
        let s = self.state.read(cx);
        let panel_open = if beside { s.read_panel } else { self.over };
        let about: SharedString = if self.counts.words == 0 {
            "Voices run on this computer; your text stays here".into()
        } else {
            let words = format::plural(self.counts.words, "word", "words");
            format!("{words}, {} at {}", format::listening_time(self.counts.words, s.settings.rate), format::rate(s.settings.rate)).into()
        };
        let empty = self.editor.read(cx).text().len() == 0;

        let actions = div()
            .flex()
            .items_center()
            .gap_1p5()
            .when(reading, |d| {
                d.child(ui::button("edit", "Edit").small().icon(I::Pen).on_click(cx.listener(|this, _, window, cx| this.edit(window, cx))))
            })
            .when(can_return, |d| {
                d.child(ui::button("follow-along", "Follow along").small().icon(I::Read).on_click(cx.listener(|this, _, window, cx| {
                    this.editing = false;
                    this.follow.update(cx, |f, cx| f.focus(window, cx));
                    cx.notify();
                })))
            })
            .when(!reading && !empty, |d| {
                d.child(ui::button("clear", "Clear").small().on_click(cx.listener(|this, _, window, cx| this.replace("".into(), window, cx))))
                    .child(ui::button("paste", "Paste").small().icon(I::Clipboard).tooltip("Replace the text with the clipboard").on_click(
                        cx.listener(|this, _, window, cx| this.paste(window, cx)),
                    ))
            })
            .child(
                ui::icon_button("panel", I::Inspector, if panel_open { "Hide listening options" } else { "Show listening options" })
                    .small()
                    .selected(panel_open)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if beside {
                            State::act(cx, |s, _| s.read_panel = !s.read_panel);
                        } else {
                            this.over = !this.over;
                        }
                        cx.notify();
                    })),
            );

        let banners = self.banners(cx);
        let error = self.paste_error.clone().filter(|_| !empty);
        let page = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(!banners.is_empty(), |d| d.child(div().flex().flex_col().flex_none().gap_2().px_5().pt_1().pb_2().children(banners)))
            .when_some(error, |d, e| {
                d.child(div().id("paste-error").role(gpui::Role::Alert).aria_label(e.clone()).flex_none().px_6().pb_1().text_sm().text_color(t.bad).child(e))
            })
            .child(div().flex_1().min_h_0().child(if reading { self.follow.clone().into_any_element() } else { self.editor(cx) }))
            .when(!reading && !(can_return && self.counts.blank), |d| d.child(self.listen_bar(cx)));

        div()
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if this.over && event.keystroke.key == "escape" {
                    this.over = false;
                    cx.notify();
                }
            }))
            .child(ui::header("Read", about, actions, cx))
            .child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .flex()
                .child(page)
                .when(panel_open && beside, |d| d.child(self.panel.element(window, cx)))
                .when(panel_open && !beside, |d| {
                    d.child(
                        self.panel.element(window, cx).absolute().top_0().right_0().occlude().shadow_lg().on_mouse_down_out(cx.listener(
                            |this, event: &gpui::MouseDownEvent, _, cx| {
                                // The button that opened it is in the header and closes it itself.
                                if event.position.y > px(ui::HEADER + 20.) {
                                    this.over = false;
                                    cx.notify();
                                }
                            },
                        )),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_is_counted_the_way_the_limit_is() {
        assert!(Counts::of(" \n").blank);
        assert_eq!(Counts::of(SAMPLE).words, 119);
        assert!(!Counts::of(&"a".repeat(MAX_TEXT_UTF16)).too_long);
        assert!(Counts::of(&"a".repeat(MAX_TEXT_UTF16 + 1)).too_long);
        // Two bytes but one unit each, then four bytes but two units each.
        assert!(!Counts::of(&"é".repeat(MAX_TEXT_UTF16)).too_long);
        assert!(Counts::of(&"🐦".repeat(MAX_TEXT_UTF16 / 2 + 1)).too_long);
    }
}
