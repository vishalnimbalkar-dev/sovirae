//! Global shortcuts: which keys, whether they work, and how to change them.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, App, Context, FontWeight, KeystrokeEvent, Role, SharedString, Subscription, Window};
use gpui_kit::component::{Disableable as _, Sizable as _};
use serde_json::json;
// The same names as in the tray, the desktop's question, and messages.
use speakit_app::shortcuts::action_title;
use speakit_app::ShortcutStatus;

use crate::platform::{self, Answer, KeyOwner, KeySet, ACTIONS};
use crate::state::State;
use crate::theme::Theme;
use crate::ui::{self, Tone};

pub struct Shortcuts {
    /// The action waiting for new keys, with the listener that gets them.
    recording: Option<(&'static str, Subscription)>,
    /// Why the last attempt failed.
    refused: Option<(&'static str, SharedString)>,
}

impl Shortcuts {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&State::entity(cx), |_, _, cx| cx.notify()).detach();
        // The window may close while keys are being recorded.
        cx.on_release(|this, cx| {
            if this.recording.is_some() {
                platform::suspend_shortcuts(false, &State::get(cx).core.clone());
            }
        })
        .detach();
        Self { recording: None, refused: None }
    }

    fn record(&mut self, action: &'static str, cx: &mut Context<Self>) {
        self.refused = None;
        // Free the registered keys, so that they can be pressed here.
        platform::suspend_shortcuts(true, &State::get(cx).core.clone());
        let this = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event: &KeystrokeEvent, _, cx| {
            cx.stop_propagation();
            let keystroke = event.keystroke.clone();
            let _ = this.update(cx, |this, cx| this.pressed(action, &keystroke, cx));
        });
        self.recording = Some((action, keys));
        cx.notify();
    }

    fn pressed(&mut self, action: &'static str, key: &gpui::Keystroke, cx: &mut Context<Self>) {
        if key.key == "escape" && !key.modifiers.modified() {
            return self.finish(cx);
        }
        // A modifier on its own is the start of a chord.
        if ["shift", "control", "alt", "platform", "function", "cmd", "super", "ctrl"].contains(&key.key.as_str()) {
            return;
        }
        let core = State::get(cx).core.clone();
        let result = binding(key)
            .ok_or_else(|| "That key cannot be used in a global shortcut.".to_string())
            .and_then(|b| platform::check_chord(&b).map(|()| b))
            .and_then(|b| core.set_shortcut(action, Some(b)));
        self.refused = result.err().map(|e| (action, e.into()));
        self.finish(cx);
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.recording = None;
        platform::suspend_shortcuts(false, &State::get(cx).core.clone());
        State::act(cx, |s, cx| {
            s.settings = s.core.settings();
            cx.notify();
        });
        cx.notify();
    }

    fn reset(&mut self, action: &'static str, cx: &mut Context<Self>) {
        self.refused = State::get(cx).core.set_shortcut(action, None).err().map(|e| (action, e.into()));
        platform::apply_shortcuts(&State::get(cx).core.clone());
        self.finish(cx);
    }

    /// Rows whose keys Sovirae keeps itself.
    fn own_row(&self, status: &ShortcutStatus, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let action = status.action;
        let paused = State::get(cx).settings.hotkeys_paused;
        let recording = self.recording.as_ref().is_some_and(|(a, _)| *a == action);
        let busy = self.recording.is_some();
        let refused = self.refused.as_ref().filter(|(a, _)| *a == action).map(|(_, e)| e.clone());
        let problem = refused.or_else(|| status.error.clone().map(Into::into));
        let state = match () {
            _ if paused => Some(("Paused", Tone::Plain)),
            _ if status.error.is_some() => Some(("Not working", Tone::Bad)),
            _ if status.registered => Some(("Active", Tone::Good)),
            _ if status.playback_only => Some(("While reading", Tone::Plain)),
            _ => Some(("Not registered", Tone::Warn)),
        };
        let default = speakit_app::Shortcuts::default();
        let changed = default.entries().iter().any(|(a, b, _)| *a == action && *b != status.binding);
        div()
            .flex()
            .items_center()
            .gap_3()
            .py_2()
            .min_h(px(48.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().child(action_title(action)))
                    .when_some(status.conflict.filter(|_| problem.is_none()), |d, c| {
                        d.child(div().text_xs().text_color(t.ink2).child(format!("Also used by other apps: {}", lower_first(c))))
                    })
                    .when_some(problem, |d, e| d.child(div().text_xs().text_color(t.bad).child(e))),
            )
            .when(recording, |d| {
                d.child(
                    div()
                        .id("recording")
                        .role(Role::Status)
                        .aria_label("Press the new shortcut. Escape cancels.")
                        .text_sm()
                        .text_color(t.accent)
                        .child("Press the new keys, or Esc to cancel"),
                )
            })
            .when(!recording, |d| {
                d.children(state.map(|(text, tone)| ui::badge(text, tone, cx))).child(ui::keys(&status.binding, cx))
            })
            .child(if recording {
                ui::button(("cancel", index(action)), "Cancel")
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.finish(cx)))
            } else {
                ui::button(("change", index(action)), "Change")
                    .small()
                    .accessibility_label(format!("Change the shortcut for {}", action_title(action)))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.record(action, cx)))
            })
            .when(changed && !recording, |d| {
                d.child(
                    ui::icon_button(("reset", index(action)), crate::icons::I::Redo, format!("Use the usual keys for {}", action_title(action)))
                        .small()
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| this.reset(action, cx))),
                )
            })
            .into_any_element()
    }

    /// Rows whose keys the desktop keeps.
    fn desktop_row(action: &'static str, set: KeySet, cx: &App) -> AnyElement {
        let grant = platform::grant(set);
        let paused = State::get(cx).settings.hotkeys_paused;
        let active = State::get(cx).shortcuts.iter().any(|s| s.action == action && s.registered);
        let keys = grant.keys.iter().find(|(a, _)| a == action).map(|(_, k)| k.clone()).filter(|k| !k.is_empty());
        let (text, tone) = match (&grant.problem, grant.answer, &keys) {
            (Some(_), _, _) => ("Not available", Tone::Bad),
            _ if paused => ("Paused", Tone::Plain),
            (_, Answer::Refused, _) => ("Not allowed", Tone::Warn),
            (_, Answer::Unasked, _) => ("Not asked yet", Tone::Plain),
            (_, Answer::Granted, None) => ("No keys set", Tone::Warn),
            _ if active => ("Active", Tone::Good),
            _ if set == KeySet::Reading => ("While reading", Tone::Plain),
            _ => ("Not active", Tone::Warn),
        };
        div()
            .flex()
            .items_center()
            .gap_3()
            .py_2()
            .min_h(px(44.))
            .child(div().flex_1().min_w_0().text_sm().child(action_title(action)))
            .child(ui::badge(text, tone, cx))
            .children(keys.map(|k| ui::keys(&k, cx)))
            .into_any_element()
    }

    fn desktop_group(&self, set: KeySet, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let grant = platform::grant(set);
        let rows: Vec<_> =
            ACTIONS.iter().filter(|(_, s)| *s == set).map(|(a, _)| Self::desktop_row(a, set, cx)).collect();
        let (id, name, about) = match set {
            KeySet::Always => ("ask-always", "In every app", "Works whenever Sovirae is running."),
            KeySet::Reading => (
                "ask-reading",
                "While something is being read",
                "The keys keep their usual meaning in other apps the rest of the time.",
            ),
        };
        let label = match grant.answer {
            Answer::Granted => "Change keys…",
            Answer::Refused => "Ask again",
            Answer::Unasked => "Allow…",
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().items_end().justify_between().gap_4().child(ui::section(name, Some(about), cx)).child(
                    ui::button(id, label)
                        .small()
                        .accessibility_label(format!("{label} {name}"))
                        .disabled(State::get(cx).settings.hotkeys_paused)
                        .on_click(move |_, _, _| platform::ask_desktop(set)),
                ),
            )
            .child(ui::group(rows, cx))
            .when_some(grant.problem, |d, p| d.child(div().px_1().text_xs().text_color(t.bad).child(p)))
            .into_any_element()
    }

    fn own_group(&self, title: &'static str, about: &'static str, playback: bool, cx: &mut Context<Self>) -> AnyElement {
        let wanted: Vec<ShortcutStatus> = State::get(cx)
            .shortcuts
            .iter()
            .filter(|s| s.playback_only == playback && ACTIONS.iter().any(|(a, _)| *a == s.action))
            .cloned()
            .collect();
        let rows: Vec<_> = wanted.iter().map(|s| self.own_row(s, cx)).collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(ui::section(title, Some(about), cx))
            .child(ui::group(rows, cx))
            .into_any_element()
    }
}

/// Something stable to tell the rows' buttons apart by.
fn index(action: &str) -> usize {
    ACTIONS.iter().position(|(a, _)| *a == action).unwrap_or(ACTIONS.len())
}

fn lower_first(text: &str) -> String {
    let mut c = text.chars();
    c.next().map_or(String::new(), |f| f.to_lowercase().collect::<String>() + c.as_str())
}

/// The chord as it is saved, such as `Control+Shift+ArrowLeft`.
fn binding(key: &gpui::Keystroke) -> Option<String> {
    let name = match key.key.as_str() {
        "space" => "Space".into(),
        "left" => "ArrowLeft".into(),
        "right" => "ArrowRight".into(),
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "enter" => "Enter".into(),
        "tab" => "Tab".into(),
        "backspace" => "Backspace".into(),
        "delete" => "Delete".into(),
        "insert" => "Insert".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "-" | "_" => "Minus".into(),
        "=" | "+" => "Equal".into(),
        "," | "<" => "Comma".into(),
        "." | ">" => "Period".into(),
        "/" | "?" => "Slash".into(),
        ";" | ":" => "Semicolon".into(),
        "'" | "\"" => "Quote".into(),
        "[" | "{" => "BracketLeft".into(),
        "]" | "}" => "BracketRight".into(),
        "\\" | "|" => "Backslash".into(),
        "`" | "~" => "Backquote".into(),
        k => {
            let mut letters = k.chars();
            let (first, rest) = (letters.next()?, letters.as_str());
            // Shift turns a number row key into its symbol.
            let digit = ")!@#$%^&*(".find(first).filter(|_| rest.is_empty());
            match digit {
                Some(d) => d.to_string(),
                None if rest.is_empty() && first.is_ascii_alphanumeric() => first.to_ascii_uppercase().to_string(),
                None if first == 'f' && rest.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => format!("F{rest}"),
                None => return None,
            }
        }
    };
    let m = key.modifiers;
    let mut parts: Vec<&str> = Vec::new();
    parts.extend(m.platform.then_some("Command"));
    parts.extend(m.control.then_some("Control"));
    parts.extend(m.alt.then_some("Alt"));
    parts.extend(m.shift.then_some("Shift"));
    parts.push(&name);
    Some(parts.join("+"))
}

impl Render for Shortcuts {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let paused = State::get(cx).settings.hotkeys_paused;
        let desktop = platform::key_owner() == KeyOwner::Desktop;
        let pause = ui::group(
            [ui::row(
                "Pause shortcuts",
                Some("Gives all of these keys back to other apps until you turn them on again".into()),
                ui::switch("pause", "Pause shortcuts", paused, true, |on, _, cx| {
                    State::act(cx, |s, cx| s.set(json!({ "hotkeysPaused": on }), cx))
                }),
                cx,
            )
            .into_any_element()],
            cx,
        );
        let body = div().flex().flex_col().gap_5().child(pause);
        if desktop {
            let gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_uppercase().contains("GNOME"));
            body.child(self.desktop_group(KeySet::Always, cx))
                .child(self.desktop_group(KeySet::Reading, cx))
                .child(
                    div()
                        .px_1()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap_2()
                        .text_xs()
                        .text_color(t.ink2)
                        .child(div().font_weight(FontWeight::MEDIUM).child("Your desktop keeps these keys"))
                        .child(
                            "It asks you before Sovirae gets them. In its question you can click the pencil beside a \
                             shortcut to choose other keys. Cancel leaves that group off until you ask again.",
                        )
                        .when(gnome, |d| {
                            d.child(ui::button("system", "Open system settings").small().on_click(|_, _, cx| {
                                if let Err(e) = platform::open_system_shortcuts() {
                                    State::act(cx, |s, cx| {
                                        s.complain(e);
                                        cx.notify();
                                    });
                                }
                            }))
                            .child("Global Shortcuts there lists the first group, and removes it.")
                        }),
                )
        } else {
            body.child(self.own_group("In every app", "Works whenever Sovirae is running.", false, cx))
                .child(self.own_group(
                    "While something is being read",
                    "The keys keep their usual meaning in other apps the rest of the time.",
                    true,
                    cx,
                ))
                .child(div().px_1().text_xs().text_color(t.ink2).child(
                    "Sovirae can only report conflicts the system tells it about; it cannot see every shortcut other apps use.",
                ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::binding;
    use gpui::Keystroke;

    #[test]
    fn chords_are_saved_by_physical_key() {
        let b = |k: &'static str| binding(&Keystroke::parse(k).unwrap());
        assert_eq!(b("ctrl-shift-left").as_deref(), Some("Control+Shift+ArrowLeft"));
        assert_eq!(b("ctrl-alt-r").as_deref(), Some("Control+Alt+R"));
        assert_eq!(b("ctrl-shift-!").as_deref(), Some("Control+Shift+1"));
        assert_eq!(b("cmd-alt-space").as_deref(), Some("Command+Alt+Space"));
        assert_eq!(b("ctrl-f12").as_deref(), Some("Control+F12"));
        assert_eq!(b("ctrl-é"), None);
        for chord in ["ctrl-shift-left", "ctrl-shift-!", "ctrl-/", "ctrl-pageup", "ctrl-f12", "ctrl-["] {
            assert!(crate::platform::check_chord(&b(chord).unwrap()).is_ok(), "{chord}");
        }
    }
}
