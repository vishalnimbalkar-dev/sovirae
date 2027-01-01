use gpui::App;
use serde_json::{json, Value};

use super::{Group, Item};
use crate::platform;
use crate::state::State;
use crate::ui;

const TRAY: &str = if cfg!(target_os = "macos") {
    "menu bar"
} else if cfg!(windows) {
    "system tray"
} else {
    "top bar"
};

pub fn groups(cx: &App) -> Vec<Group> {
    let state = State::get(cx);
    let s = &state.settings;
    let set = |patch: fn(bool) -> Value| move |on: bool, _: &mut gpui::Window, cx: &mut App| State::act(cx, |s, cx| s.set(patch(on), cx));
    let login_hint = if platform::login_item_allowed() {
        "Sovirae is ready when you are, without opening it first"
    } else if cfg!(feature = "installed") {
        "Move Sovirae to the Applications folder first: this copy runs from a disk image"
    } else {
        "Saved, but this development build is never opened at login. The installed app is."
    };
    vec![Group::new(vec![
        Item::row("Open at login", login_hint, ui::switch("login", "Open at login", s.start_at_login, true, set(|on| {
            // Starting hidden only makes sense together with this.
            if on { json!({ "startAtLogin": true }) } else { json!({ "startAtLogin": false, "startMinimized": false }) }
        })), cx).also("startup start automatically"),
        Item::row("Start without a window", format!("Only the {TRAY} icon appears. Needs Open at login."),
            ui::switch("minimized", "Start without a window", s.start_minimized, s.start_at_login, set(|on| json!({ "startMinimized": on }))), cx),
        Item::row("Keep running when the window closes", format!("Shortcuts and the {TRAY} icon stay available"),
            ui::switch("keep", "Keep running when the window closes", s.keep_running, true, set(|on| json!({ "keepRunning": on }))), cx)
            .also("background quit"),
    ])]
}
