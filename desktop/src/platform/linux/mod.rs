//! Ubuntu: windows run on X11 (XWayland under Wayland), because GNOME gives
//! Wayland windows no way to stay on top or choose their position. X11 key
//! grabs do not fire while a Wayland app has focus, so in a Wayland session
//! shortcuts come from the desktop's GlobalShortcuts portal instead (spec
//! step 17).

mod player;
mod portal;
mod tray;

use std::sync::OnceLock;

use speakit_app::{App, Settings, ShortcutStatus};

use super::{hotkeys, login, KeyOwner};
use crate::shell::Sender;

pub use player::{place_player, player_options, player_origin, prepare_player, set_keyable, set_topmost};
pub use portal::{ask as ask_desktop, grant, open_system_shortcuts};

/// The desktop entry's name. The portal stores the shortcuts under it.
pub const APP_ID: &str = crate::app::IDENTITY;

/// Whether the desktop itself is Wayland, whatever our windows use.
static WAYLAND: OnceLock<bool> = OnceLock::new();

/// GPUI picks Wayland whenever `WAYLAND_DISPLAY` is set.
pub fn prepare() {
    let set = |v: &str| std::env::var_os(v).is_some_and(|v| !v.is_empty());
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let _ = WAYLAND.set(set("WAYLAND_DISPLAY") || session == "wayland");
    if !set("SOVIRAE_WAYLAND") && set("DISPLAY") {
        // Single-threaded here: nothing else reads the environment yet.
        std::env::remove_var("WAYLAND_DISPLAY");
    }
}

pub fn key_owner() -> KeyOwner {
    if *WAYLAND.get_or_init(|| false) { KeyOwner::Desktop } else { KeyOwner::Sovirae }
}

pub fn start(core: &App, tx: Sender) {
    if core.settings().start_at_login {
        login::refresh();
    }
    tray::start(core.settings().hotkeys_paused, tx.clone());
    match key_owner() {
        KeyOwner::Sovirae => hotkeys::start(core, tx),
        KeyOwner::Desktop => {
            portal::start(tx);
            portal::apply(core, false);
        }
    }
}

pub fn apply_shortcuts(core: &App) {
    match key_owner() {
        KeyOwner::Sovirae => hotkeys::apply(core),
        KeyOwner::Desktop => portal::apply(core, false),
    }
}

/// Releases every shortcut while a new one is recorded.
pub fn suspend_shortcuts(on: bool, core: &App) {
    match key_owner() {
        KeyOwner::Sovirae => hotkeys::suspend(on, core),
        KeyOwner::Desktop => portal::apply(core, on),
    }
}

pub fn shortcut_status(core: &App) -> Vec<ShortcutStatus> {
    match key_owner() {
        KeyOwner::Sovirae => hotkeys::status(core),
        KeyOwner::Desktop => portal::status(core),
    }
}

pub fn settings_changed(core: &App, old: &Settings, new: &Settings) {
    if old.hotkeys_paused != new.hotkeys_paused {
        tray::set_paused(new.hotkeys_paused);
        apply_shortcuts(core);
    }
}
