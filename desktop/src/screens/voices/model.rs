//! The card about the model being looked at: what it is, whether it is on
//! this computer, and downloading or deleting it.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, ClipboardItem, Context, Div, FontWeight, Role, SharedString, Window};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::Progress as Bar;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _};
use speakit_app::ModelView;

use super::Voices;
use crate::format;
use crate::icons::I;
use crate::state::State;
use crate::theme::Theme;
use crate::ui::{self, Tone};

/// A name that fits a tab: "Kokoro", "Pocket TTS", "Phonon", "System".
pub fn short_name(name: &str) -> SharedString {
    let short = name.strip_suffix(" voices").or(name.strip_suffix(" English")).unwrap_or(name);
    // A size at the end, as in "Kokoro 82M", says little here.
    match short.rsplit_once(' ') {
        Some((front, end)) if end.starts_with(|c: char| c.is_ascii_digit()) => front.to_string().into(),
        _ => short.to_string().into(),
    }
}

/// Bytes the installed model takes, voices included.
fn on_disk(m: &ModelView) -> Option<u64> {
    let artifact = m.artifacts.iter().find(|a| Some(&a.id) == m.installed_artifact.as_ref())?;
    Some(artifact.bytes + m.voices_bytes - m.voices_missing_bytes.min(m.voices_bytes))
}

/// What to do about something the model needs that is not here.
struct Missing {
    text: &'static str,
    command: Option<&'static str>,
    page: Option<&'static str>,
}

fn missing(m: &ModelView) -> Option<Missing> {
    let first = m.missing.iter().find(|x| *x == "espeak-ng").or(m.missing.first())?;
    Some(if first != "espeak-ng" {
        Missing { text: "The voice engine for this model is missing from this copy of Sovirae.", command: None, page: None }
    } else if cfg!(windows) {
        Missing {
            text: "Needs eSpeak NG for pronunciation. Install the .msi from its releases page, then reopen Sovirae.",
            command: None,
            page: Some("https://github.com/espeak-ng/espeak-ng/releases"),
        }
    } else if cfg!(target_os = "macos") {
        Missing {
            text: "Needs eSpeak NG for pronunciation. Install it with this command, then reopen Sovirae.",
            command: Some("brew install espeak-ng"),
            page: None,
        }
    } else {
        Missing {
            text: "Needs eSpeak NG for pronunciation. Install it with this command or your system's package, then reopen Sovirae.",
            command: Some("sudo apt install espeak-ng"),
            page: None,
        }
    })
}

impl Voices {
    pub(super) fn model_card(&self, m: &ModelView, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let s = State::get(cx);
        let in_use = s.voice().is_some_and(|v| v.model == m.id);
        let installed = m.installed_artifact.is_some();
        let busy = m.downloading.is_some();
        let missing = missing(m);
        let mut facts = vec![format::plural(m.voice_count, "voice", "voices")];
        if let Some(bytes) = on_disk(m).filter(|_| !m.built_in) {
            facts.push(format!("{} on disk", format::megabytes(bytes)));
        }
        let badge = match (in_use, m.built_in, installed) {
            (true, ..) => Some(ui::badge("In use", Tone::Good, cx)),
            (_, true, _) => None,
            (_, _, true) => Some(ui::badge("Downloaded", Tone::Good, cx)),
            _ if busy => Some(ui::badge("Downloading", Tone::Accent, cx)),
            _ => Some(ui::badge("Not downloaded", Tone::Plain, cx)),
        };
        let problem = self.problems.get(&m.id).or(m.error.as_ref()).cloned();
        let licence = m.license.clone().zip(m.license_url.clone());

        div()
            .id("model-card")
            .role(Role::Group)
            .aria_label(m.name.clone())
            .flex()
            .flex_col()
            .gap_3()
            .px_4()
            .py_3()
            .rounded(px(12.))
            .bg(t.panel)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(260.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(m.name.clone()))
                                    .children(badge),
                            )
                            .child(div().text_sm().text_color(t.ink2).child(m.description.clone()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(t.ink2)
                                    .child(facts.join(", "))
                                    .children(licence.map(|(name, url)| {
                                        Button::new("licence")
                                            .link()
                                            .xsmall()
                                            .label(format!("{name} licence"))
                                            .on_click(move |_, _, cx| cx.open_url(&url))
                                    })),
                            ),
                    )
                    .child(self.actions(m, in_use, missing.is_some(), cx)),
            )
            .children(missing.map(|x| {
                let copy = x.command.map(|command| {
                    ui::button("copy-command", "Copy command").small().icon(I::Copy).on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(command.into()));
                        window.push_notification("Copied. Paste it into a terminal.", cx);
                    })
                });
                let page = x.page.map(|url| {
                    ui::button("open-page", "Open releases page").small().on_click(move |_, _, cx| cx.open_url(url))
                });
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(div().flex_1().min_w(px(240.)).text_color(t.warn).child(x.text))
                    .children(x.command.map(|c| div().px_2().py_0p5().rounded(px(6.)).bg(t.fill).text_xs().child(c)))
                    .children(copy)
                    .children(page)
            }))
            .children((installed && !busy && m.voices_missing > 0).then(|| self.update_row(m, cx)))
            .children(busy.then(|| progress(m, cx)))
            .children(problem.map(|p| {
                div().id("model-problem").role(Role::Alert).aria_label(p.clone()).text_sm().text_color(t.bad).child(p)
            }))
            .into_any_element()
    }

    fn actions(&self, m: &ModelView, in_use: bool, blocked: bool, cx: &mut Context<Self>) -> Div {
        let row = div().flex().flex_none().items_center().gap_2();
        let id = m.id.clone();
        if m.downloading.is_some() {
            return row.child(ui::button("cancel-download", "Cancel").small().on_click(move |_, _, cx| {
                State::act(cx, |s, _| s.core.cancel_download(&id));
            }));
        }
        let usable = m.installed_artifact.is_some() && m.voice_count > 0;
        let use_it = (usable && !in_use).then(|| {
            let id = m.id.clone();
            ui::button("use-model", "Use this model")
                .small()
                .disabled(blocked)
                .on_click(cx.listener(move |this, _, _, cx| this.use_model(&id, cx)))
        });
        if m.built_in {
            return row.children(use_it);
        }
        if m.installed_artifact.is_some() {
            let model = m.clone();
            return row.children(use_it).child(
                ui::button("delete-model", "Delete…")
                    .small()
                    .ghost()
                    .accessibility_label(format!("Delete {}", m.name))
                    .on_click(cx.listener(move |_, _, window, cx| ask_to_delete(&model, in_use, window, cx))),
            );
        }
        let Some(chosen) =
            self.versions.get(&m.id).and_then(|v| m.artifacts.iter().find(|a| a.id == *v)).or(m.artifacts.first())
        else {
            return row;
        };
        let size = |bytes: u64| format::megabytes(bytes + m.voices_bytes);
        let version = (m.artifacts.len() > 1).then(|| {
            let (view, model, current) = (cx.entity(), m.clone(), chosen.id.clone());
            ui::button("version", chosen.label.clone())
                .outline()
                .small()
                .dropdown_caret(true)
                .accessibility_label(format!("Version: {}", chosen.label))
                .tooltip(chosen.description.clone())
                .dropdown_menu(move |menu, _, _| {
                    model.artifacts.iter().fold(menu, |menu, a| {
                        let (view, model_id, id) = (view.clone(), model.id.clone(), a.id.clone());
                        let label = format!("{}, {}", a.label, format::megabytes(a.bytes + model.voices_bytes));
                        menu.item(PopupMenuItem::new(label).checked(a.id == current).on_click(move |_, _, cx| {
                            let (model_id, id) = (model_id.clone(), id.clone());
                            view.update(cx, |this, cx| {
                                this.versions.insert(model_id, id);
                                cx.notify();
                            });
                        }))
                    })
                })
        });
        let artifact = chosen.id.clone();
        row.children(version).child(
            ui::primary("download", format!("Download {}", size(chosen.bytes)))
                .small()
                .icon(I::Download)
                .disabled(blocked)
                .on_click(cx.listener(move |this, _, _, cx| this.download(&id, &artifact, cx))),
        )
    }

    fn update_row(&self, m: &ModelView, cx: &mut Context<Self>) -> Div {
        let text = if m.voices_missing == 1 {
            "1 more voice is available for this model.".to_string()
        } else {
            format!("{} more voices are available for this model.", m.voices_missing)
        };
        let (id, artifact) = (m.id.clone(), m.installed_artifact.clone().unwrap_or_default());
        div().flex().items_center().gap_3().child(div().flex_1().text_sm().child(text)).child(
            ui::primary("download-more", format!("Download {}", format::megabytes(m.voices_missing_bytes)))
                .small()
                .icon(I::Download)
                .disabled(!m.missing.is_empty())
                .on_click(cx.listener(move |this, _, _, cx| this.download(&id, &artifact, cx))),
        )
    }

    fn download(&mut self, model: &str, artifact: &str, cx: &mut Context<Self>) {
        let (id, artifact) = (model.to_string(), artifact.to_string());
        self.try_model(id.clone(), cx, move |core| core.download_model(&id, &artifact));
    }

    /// Runs a model action and shows its error on the model's card.
    fn try_model(
        &mut self,
        model: String,
        cx: &mut Context<Self>,
        work: impl FnOnce(speakit_app::App) -> Result<(), String> + Send + 'static,
    ) {
        self.problems.remove(&model);
        cx.notify();
        let core = State::get(cx).core.clone();
        let task = cx.background_spawn(async move { work(core) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.problems.insert(model, e);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

fn ask_to_delete(m: &ModelView, in_use: bool, window: &mut Window, cx: &mut Context<Voices>) {
    let title = format!("Delete {}?", m.name);
    let size = format::megabytes(on_disk(m).unwrap_or(0));
    let after = if in_use { " Sovirae then reads with a system voice." } else { "" };
    let about = format!("This frees {size}.{after} You can download it again later.");
    let (view, id) = (cx.entity(), m.id.clone());
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let (view, id) = (view.clone(), id.clone());
        dialog
            .title(title.clone())
            .description(about.clone())
            .button_props(
                DialogButtonProps::default()
                    .ok_text(format!("Delete {size}"))
                    .ok_variant(ButtonVariant::Danger)
                    .cancel_text("Keep")
                    .show_cancel(true),
            )
            .on_ok(move |_, _, cx| {
                let id = id.clone();
                view.update(cx, |this, cx| {
                    // Stay on this model, whose card now offers the download.
                    this.browse = Some(id.clone());
                    this.try_model(id.clone(), cx, move |core| core.remove_model(&id));
                });
                true
            })
    });
}

fn progress(m: &ModelView, cx: &Context<Voices>) -> Div {
    let t = Theme::get(cx);
    let p = m.progress.as_ref();
    let done = p.map_or(0.0, |p| p.done_bytes as f32 / p.total_bytes.max(1) as f32 * 100.0);
    let (what, rate) = match p {
        None => ("Starting…".to_string(), None),
        Some(p) if p.verifying => ("Checking the files…".into(), None),
        Some(p) => (
            format!("{} of {}", format::megabytes(p.done_bytes), format::megabytes(p.total_bytes)),
            m.bytes_per_second.map(|b| match m.seconds_left {
                Some(s) => format!("{}, {}", format::speed(b), format::time_left(s)),
                None => format::speed(b),
            }),
        ),
    };
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            Bar::new("download-progress")
                .value(done)
                .loading(p.is_none())
                .accessibility_label(format!("Downloading {}", m.name)),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .text_xs()
                .text_color(t.ink2)
                .child(what)
                .children(rate),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use speakit_app::ArtifactView;

    fn model() -> ModelView {
        ModelView {
            id: "k".into(),
            name: "Kokoro 82M".into(),
            description: String::new(),
            built_in: false,
            voice_prefix: "k".into(),
            license: None,
            license_url: None,
            card_url: None,
            artifacts: vec![ArtifactView { id: "a".into(), label: "A".into(), description: String::new(), bytes: 300 }],
            voices_bytes: 50,
            voice_count: 5,
            voices_missing: 0,
            voices_missing_bytes: 0,
            installed_artifact: None,
            downloading: None,
            progress: None,
            bytes_per_second: None,
            seconds_left: None,
            error: None,
            missing: Vec::new(),
        }
    }

    #[test]
    fn tabs_have_short_names() {
        let names = ["System voices", "Kokoro 82M", "Pocket TTS English", "Phonon English"];
        assert_eq!(names.map(short_name), ["System", "Kokoro", "Pocket TTS", "Phonon"]);
    }

    #[test]
    fn size_on_disk_counts_what_is_there() {
        let mut m = model();
        assert_eq!(on_disk(&m), None);
        m.installed_artifact = Some("a".into());
        assert_eq!(on_disk(&m), Some(350));
        m.voices_missing_bytes = 20;
        assert_eq!(on_disk(&m), Some(330));
    }

    #[test]
    fn missing_parts_come_with_a_way_out() {
        let mut m = model();
        assert!(missing(&m).is_none());
        m.missing = vec!["voice engine".into()];
        assert!(missing(&m).unwrap().command.is_none());
        m.missing.push("espeak-ng".into());
        let x = missing(&m).unwrap();
        assert!(x.command.is_some() || x.page.is_some());
    }
}
