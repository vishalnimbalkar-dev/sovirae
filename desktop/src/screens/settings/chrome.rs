//! Reading web pages: the connection to the Sovirae extension.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{div, px, AnyElement, ClipboardItem, Context, FontWeight, SharedString, Task, Window};
use gpui_kit::component::{Disableable as _, Sizable as _};
use serde_json::json;
use speakit_app::{BridgeStatus, TestResult, EXTENSION_ID};

use crate::state::State;
use crate::theme::Theme;
use crate::ui::{self, Tone};

const ADDRESS: &str = "chrome://extensions";

pub struct Chrome {
    test: Option<TestResult>,
    testing: bool,
    copied: bool,
    /// Keeps "last used" and the browsers current while this page is open.
    refresh: Option<Task<()>>,
}

impl Chrome {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&State::entity(cx), |_, _, cx| cx.notify()).detach();
        Self { test: None, testing: false, copied: false, refresh: None }
    }

    fn run_test(&mut self, cx: &mut Context<Self>) {
        (self.testing, self.test) = (true, None);
        cx.notify();
        let core = State::get(cx).core.clone();
        let work = cx.background_spawn(async move { core.bridge_test() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                (this.testing, this.test) = (false, Some(result));
                State::act(cx, |s, cx| s.load_bridge(cx));
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_address(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(ADDRESS.into()));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1600)).await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn revoke(id: String, cx: &mut Context<Self>) {
        State::act(cx, |s, cx| s.work(cx, move |core| core.bridge_revoke(&id), |s, _, cx| s.load_bridge(cx)));
    }

    fn allow_again(id: String, cx: &mut Context<Self>) {
        State::get(cx).core.bridge_allow_again(&id);
        cx.notify();
    }

    fn connection(&self, on: bool, status: Option<&BridgeStatus>, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = vec![ui::row(
            "Chrome connection",
            Some("Lets the Sovirae extension send page text to this app".into()),
            ui::switch("bridge", "Chrome connection", on, true, |on, _, cx| {
                State::act(cx, |s, cx| {
                    s.set(json!({ "chromeBridge": on }), cx);
                    s.load_bridge(cx);
                })
            }),
            cx,
        )
        .into_any_element()];
        if let Some(status) = status.filter(|_| on) {
            let ready = status.listening && status.host_installed;
            let used: SharedString = if status.connected > 0 {
                "Chrome is connected now".into()
            } else {
                last_used(status.last_connection_secs).into()
            };
            let problem = (!status.host_installed).then_some("The Chrome connection component is missing from this build.");
            rows.push(
                ui::row(
                    "Status",
                    Some(problem.map_or(used, Into::into)),
                    ui::badge(if ready { "Ready" } else { "Not ready" }, if ready { Tone::Good } else { Tone::Warn }, cx),
                    cx,
                )
                .into_any_element(),
            );
            rows.push(self.browsers(status, cx));
            let (hint, badge) = match &self.test {
                Some(r) if r.ok => (r.message.clone(), Some(ui::badge("Works", Tone::Good, cx))),
                Some(r) => (r.message.clone(), Some(ui::badge("Failed", Tone::Bad, cx))),
                None => ("Runs the same path Chrome uses and names any problem".into(), None),
            };
            rows.push(
                ui::row(
                    "Test connection",
                    Some(hint.into()),
                    div().flex().items_center().gap_2().children(badge).child(
                        ui::button("test", if self.testing { "Testing…" } else { "Test" })
                            .small()
                            .accessibility_label("Test the Chrome connection")
                            .disabled(self.testing)
                            .on_click(cx.listener(|this, _, _, cx| this.run_test(cx))),
                    ),
                    cx,
                )
                .into_any_element(),
            );
        }
        ui::group(rows, cx).into_any_element()
    }

    fn browsers(&self, status: &BridgeStatus, cx: &Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let hint = if status.browsers.is_empty() {
            "No Chrome, Edge, Brave, Chromium, or Vivaldi was found."
        } else if !cfg!(feature = "installed") {
            "This development build leaves the browsers' connection to the installed app."
        } else if status.browsers.iter().any(|b| !b.registered) {
            "Turn the connection off and on again if a browser shows as not added."
        } else {
            "Restart a browser after it is added here for the first time."
        };
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .py_2p5()
            .child(div().text_sm().child("Browsers"))
            .child(div().text_xs().text_color(t.ink2).child(hint))
            .when(!status.browsers.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap_1p5().children(status.browsers.iter().map(|b| {
                    let name = if b.registered { b.name.to_string() } else { format!("{}: not added", b.name) };
                    ui::badge(name, if b.registered { Tone::Good } else { Tone::Plain }, cx)
                })))
            })
            .into_any_element()
    }

    fn install(&self, status: Option<&BridgeStatus>, cx: &mut Context<Self>) -> AnyElement {
        let t = Theme::get(cx);
        let folder = status.and_then(|s| s.extension_folder.clone());
        let step = |n: usize, title: &'static str, about: SharedString| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .py_2p5()
                .child(
                    div()
                        .flex_none()
                        .size(px(22.))
                        .rounded_full()
                        .bg(t.fill2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .child(n.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_sm().child(title))
                        .child(div().text_xs().text_color(t.ink2).child(about)),
                )
        };
        let found = folder.is_some();
        let where_: SharedString = match &folder {
            Some(f) => format!("Click Load unpacked and choose {f}").into(),
            None => "The extension's folder is missing from this build.".into(),
        };
        let rows = vec![
            step(1, "Open Chrome's extensions page", format!("Paste {ADDRESS} into the address bar and turn on Developer mode, top right").into())
                .child(
                    ui::button("copy", if self.copied { "Copied" } else { "Copy address" })
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.copy_address(cx))),
                )
                .into_any_element(),
            step(2, "Load the Sovirae extension", where_)
                .child(ui::button("folder", "Show folder").small().disabled(!found).on_click(|_, _, cx| {
                    State::act(cx, |s, cx| {
                        if let Err(e) = s.core.open_extension_folder() {
                            s.complain(e);
                            cx.notify();
                        }
                    })
                }))
                .into_any_element(),
            step(
                3,
                "Read something",
                "Select text on any page, right-click, and choose Read with Sovirae. The first time, allow Chrome in the question that appears here."
                    .into(),
            )
            .into_any_element(),
        ];
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(ui::section("Install the extension", Some("Needed once per browser profile."), cx))
            .child(ui::group(rows, cx))
            .into_any_element()
    }

    fn allowed(&self, status: Option<&BridgeStatus>, cx: &mut Context<Self>) -> AnyElement {
        let paired = status.map(|s| s.paired.clone()).unwrap_or_default();
        let name = |id: &str| if id == EXTENSION_ID { "Sovirae for Chrome" } else { "Another extension" };
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, id) in paired.iter().enumerate() {
            let (id, other) = (id.clone(), id != EXTENSION_ID);
            rows.push(
                ui::row(
                    name(&id),
                    Some(id.clone().into()),
                    div().flex().items_center().gap_2().when(other, |d| d.child(ui::badge("Not official", Tone::Warn, cx))).child(
                        ui::button(("revoke", i), "Revoke")
                            .small()
                            .accessibility_label(format!("Revoke {}", name(&id)))
                            .on_click(cx.listener(move |_, _, _, cx| Self::revoke(id.clone(), cx))),
                    ),
                    cx,
                )
                .into_any_element(),
            );
        }
        for (i, id) in status.map(|s| s.declined.clone()).unwrap_or_default().into_iter().enumerate() {
            rows.push(
                ui::row(
                    name(&id),
                    Some("Blocked until Sovirae restarts. Allow it to ask again.".into()),
                    ui::button(("again", i), "Allow again")
                        .small()
                        .accessibility_label(format!("Let {} ask again", name(&id)))
                        .on_click(cx.listener(move |_, _, _, cx| Self::allow_again(id.clone(), cx))),
                    cx,
                )
                .into_any_element(),
            );
        }
        if rows.is_empty() {
            rows.push(
                ui::row("No extension allowed yet", Some("You are asked the first time the extension connects.".into()), gpui::Empty, cx)
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(ui::section("Allowed extensions", Some("Only these can send text to Sovirae."), cx))
            .child(ui::group(rows, cx))
            .into_any_element()
    }
}

fn last_used(secs: Option<u64>) -> String {
    match secs {
        None => "Not used yet".into(),
        Some(s) if s < 60 => "Used just now".into(),
        Some(s) if s < 3600 => format!("Last used {} min ago", (s + 30) / 60),
        Some(s) => format!("Last used {} h ago", (s + 1800) / 3600),
    }
}

impl Render for Chrome {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Drawn only while the page is open, so each drawing plans the next look.
        self.refresh = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_secs(15)).await;
            cx.update(|cx| State::act(cx, |s, cx| s.load_bridge(cx)));
        }));
        let s = State::get(cx);
        let (on, matches) = (s.settings.chrome_bridge, s.settings.match_page_language);
        let status = s.bridge.clone();
        let status = status.as_ref();
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(self.connection(on, status, cx))
            .when(on, |d| d.child(self.install(status, cx)))
            .child(self.allowed(status, cx))
            .child(
                div().flex().flex_col().gap_2().child(ui::section("Reading web pages", None, cx)).child(ui::group(
                    [ui::row(
                        "Match the page's language",
                        Some("Reads a French page with a French voice from the same model, when there is one".into()),
                        ui::switch("match", "Match the page's language", matches, true, |on, _, cx| {
                            State::act(cx, |s, cx| s.set(json!({ "matchPageLanguage": on }), cx))
                        }),
                        cx,
                    )
                    .into_any_element()],
                    cx,
                )),
            )
    }
}
