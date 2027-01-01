//! Beside the script: the project's voice, markers to insert, iterations,
//! and help from an assistant.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, App, ClipboardItem, Context, Entity, FontWeight, Role, SharedString, Window};
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _};
use speakit_app::Project;

use super::{prompt, Studio, INSPECTOR};
use crate::format;
use crate::icons::{icon, I};
use crate::screens::voices::pick::VoicePicker;
use crate::state::State;
use crate::theme::Theme;
use crate::ui::{self, Tone};

/// The voice picker for this project.
pub struct VoiceSelect(Entity<VoicePicker>);

impl VoiceSelect {
    pub fn new(window: &mut Window, cx: &mut Context<Studio>) -> Self {
        let studio = cx.weak_entity();
        Self(cx.new(|cx| {
            VoicePicker::new("Voice for this project", window, cx, move |voice, _, cx| {
                let voice = voice.to_string();
                // Fails only when the window is closing.
                let _ = studio.update(cx, |this, cx| this.change(cx, |core, id| core.studio_set_voice(id, &voice)));
            })
        }))
    }

    /// Follows the project's choice; no change of voice while recording.
    pub fn sync(&self, chosen: Option<&str>, locked: bool, cx: &mut App) {
        self.0.update(cx, |p, cx| {
            p.set_current(chosen.map(Into::into), cx);
            p.set_disabled(locked, cx);
        });
    }
}

impl Studio {
    pub(super) fn inspector(&self, project: &Project, over: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let locked = self.recording(cx);
        let title = |text: &'static str| div().text_sm().font_weight(FontWeight::SEMIBOLD).child(text);
        let hint = |text: SharedString| div().text_xs().text_color(t.ink2).child(text);
        let part = || div().flex().flex_col().gap_2();

        let voice = project.voice.clone();
        let missing = voice.as_ref().is_some_and(|id| {
            let s = State::get(cx);
            !s.voices.is_empty() && !s.voices.iter().any(|v| v.id == *id)
        });
        let voice_part = part()
            .child(title("Voice for this project"))
            .child(self.voice.0.clone())
            .when(missing, |d| d.child(div().text_xs().text_color(t.warn).child("The voice used before is no longer installed. Choose another.")))
            .child(div().flex().child(
                ui::button("hear-voice", "Hear this voice").small().icon(I::Play).disabled(voice.is_none() || missing).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.stop(cx);
                        if let Some(voice) = voice.clone() {
                            State::get(cx).core.preview_voice(voice);
                        }
                    },
                )),
            ));

        let chip = |f: &speakit_app::Feature| {
            let marker = f.example.clone();
            div()
                .id(SharedString::from(format!("mark-{}", f.id)))
                .role(Role::Button)
                .aria_label(format!("Insert {}. {}", f.label, f.description))
                .flex_none()
                .px_2()
                .py_0p5()
                .rounded_full()
                .border_1()
                .border_color(gpui::transparent_black())
                .focus_visible(|s| s.border_color(t.accent))
                .text_xs()
                .bg(t.tint(0.12))
                .text_color(t.accent)
                .child(f.example.clone())
                .when(!locked, |d| {
                    d.tab_index(0)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.tint(0.22)))
                        .on_click(cx.listener(move |this, _, window, cx| this.insert_marker(&marker, window, cx)))
                })
        };
        let markers: Vec<_> = self.features.iter().filter(|f| f.example.starts_with('[')).collect();
        let (sounds, exact): (Vec<_>, Vec<_>) = markers.into_iter().partition(|f| f.approximate);
        let marks_part = part()
            .child(title("Pauses and expressions"))
            .child(hint("Click one to add it where you are typing.".into()))
            .children(exact.iter().map(|f| {
                div().flex().flex_col().items_start().gap_1().child(chip(f)).child(hint(f.description.clone().into()))
            }))
            .when(!sounds.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap_1p5().children(sounds.iter().map(|f| {
                    let about: SharedString = f.description.clone().into();
                    chip(f).tooltip(move |w, cx| Tooltip::new(about.clone()).build(w, cx))
                })))
                .child(hint("These are approximate: the voice says the sound as a word, such as “Ha ha ha!”. Markers it does not know are left out.".into()))
            });

        let count = project.versions.len();
        let rows = project.versions.iter().enumerate().rev().map(|(i, v)| {
            let (id, number) = (v.id, i + 1);
            let on = id == project.current;
            let recorded = project.generated.as_ref().is_some_and(|g| g.version == id);
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .id(("iteration", id as usize))
                        .role(Role::RadioButton)
                        .aria_label(format!("Iteration {number}"))
                        .aria_toggled(on.into())
                        .tab_index(0)
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(px(30.))
                        .px_2()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .focus_visible(|s| s.border_color(t.accent))
                        .text_sm()
                        .when(on, |d| d.bg(t.fill2).font_weight(FontWeight::MEDIUM))
                        .when(!on && !locked, |d| d.cursor_pointer().hover(|s| s.bg(t.fill)))
                        .child(div().flex_1().child(format!("Iteration {number}")))
                        .when(on, |d| d.child(icon(I::Check).size_3p5().text_color(t.accent)))
                        .when(recorded, |d| d.child(icon(I::Voice).size_3p5().text_color(t.ink2)).child(div().text_xs().text_color(t.ink2).child("recorded")))
                        .on_click(cx.listener(move |this, _, window, cx| this.choose_iteration(id, window, cx))),
                )
                .when(count > 1, |d| {
                    d.child(
                        ui::icon_button(("delete-iteration", id as usize), I::Trash, format!("Delete iteration {number}"))
                            .small()
                            .disabled(locked)
                            .on_click(cx.listener(move |this, _, window, cx| this.ask_delete_iteration(id, number, window, cx))),
                    )
                })
        });
        let iterations_part = part()
            .child(title("Iterations"))
            .child(div().id("iterations").role(Role::RadioGroup).aria_label("Iterations of the script").flex().flex_col().gap_0p5().children(rows))
            .child(div().flex().child(
                ui::button("new-iteration", "New iteration").small().icon(I::Plus).disabled(locked)
                    .tooltip("Copies the script, so you can change it and keep this one")
                    .on_click(cx.listener(|this, _, window, cx| this.new_iteration(None, window, cx))),
            ));

        let copy: Button = ui::button("copy-prompt", "Copy prompt").small().icon(I::Copy);
        let improve_part = part()
            .child(title("Improve the script"))
            .child(hint("Copy a prompt that tells ChatGPT or Claude what this voice can do. Then copy its answer and paste it here as a new iteration.".into()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(copy.on_click(cx.listener(|this, _, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(this.prompt(cx)));
                        window.push_notification(Notification::success("Prompt copied. Paste it into ChatGPT or Claude."), cx);
                    })))
                    .child(ui::button("paste-iteration", "Paste as new iteration").small().icon(I::Clipboard).disabled(locked)
                        .on_click(cx.listener(|this, _, window, cx| this.paste_iteration(window, cx)))),
            );

        let radii = gpui_kit::component::window_corner_radii(window, cx);
        div()
            .id("details")
            .role(Role::Group)
            .aria_label("Project details")
            .occlude()
            .flex_none()
            .w(px(INSPECTOR))
            .h_full()
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_6()
            .bg(t.panel)
            .border_l_1()
            .border_color(t.line)
            .rounded_br(radii.bottom_right)
            .when(over, |d| d.absolute().top_0().right_0().bottom_0().shadow_lg())
            .child(voice_part)
            .child(marks_part)
            .child(iterations_part)
            .child(improve_part)
            .when(locked, |d| d.child(ui::badge("Locked while recording", Tone::Plain, cx)))
            .into_any_element()
    }

    /// The prompt for the script as it is now and the project's voice.
    fn prompt(&self, cx: &App) -> String {
        let voice = self.project(cx).and_then(|p| p.voice.clone());
        let name = State::get(cx).voices.iter().find(|v| Some(&v.id) == voice.as_ref()).map(|v| format::voice_name(&v.name).to_string());
        prompt::build(&self.features, name.as_deref().unwrap_or("a neural voice"), &self.text())
    }
}
