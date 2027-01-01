//! What GPUI does not provide: tray, global shortcuts, login item, single
//! instance, and a floating player that stays on top without taking focus.

use std::path::PathBuf;

use gpui::{App, WindowBackgroundAppearance};

use crate::shell::{Message, Sender};

mod hotkeys;
mod instance;
mod login;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(not(target_os = "linux"))]
mod native;
#[cfg(not(target_os = "linux"))]
use native as imp;

/// Sent from the tray and the shortcuts to the main thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Open the main window, on a screen if given.
    Open(Option<&'static str>),
    /// Run a shortcut's action, such as `playPause`.
    Action(&'static str),
    PauseShortcuts,
    /// A shortcut was registered, refused, or released.
    ShortcutsChanged,
    Quit,
}

/// Who decides which keys belong to Sovirae's global shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOwner {
    /// Sovirae registers the chords the user recorded in it.
    Sovirae,
    /// The desktop asks the user and keeps the keys (GNOME, KDE on Wayland).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Desktop,
}

/// Shortcuts granted together. Playback ones are given back when nothing is
/// read, so that the same keys keep their usual meaning in other apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeySet {
    Always,
    Reading,
}

/// What the user answered when the desktop asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Answer {
    #[default]
    Unasked,
    Granted,
    Refused,
}

/// One set as the desktop granted it.
#[derive(Debug, Clone, Default)]
pub struct Grant {
    pub answer: Answer,
    /// Action and the keys the desktop gave it.
    pub keys: Vec<(String, String)>,
    /// Why the desktop could not be asked.
    pub problem: Option<String>,
}

/// Actions Sovirae can run from anywhere. "Read selected text" joins them
/// when it works (spec step 8).
pub const ACTIONS: [(&str, KeySet); 7] = [
    ("speakClipboard", KeySet::Always),
    ("playPause", KeySet::Reading),
    ("skipBack", KeySet::Reading),
    ("skipForward", KeySet::Reading),
    ("speedUp", KeySet::Reading),
    ("slowDown", KeySet::Reading),
    ("stop", KeySet::Reading),
];

pub use hotkeys::check as check_chord;
pub use imp::{
    apply_shortcuts, ask_desktop, grant, key_owner, open_system_shortcuts, place_player, player_options, player_origin,
    prepare, prepare_player, set_keyable, set_topmost, settings_changed, shortcut_status, start, suspend_shortcuts,
};
pub use instance::first as first_instance;
pub use login::{allowed as login_item_allowed, set as set_start_at_login};

pub(crate) fn emit(tx: &Sender, event: Event) {
    // Fails only while quitting.
    let _ = tx.unbounded_send(Message::Platform(event));
}

/// The action's own name, kept for the whole run.
pub(crate) fn known_action(action: &str) -> Option<&'static str> {
    ACTIONS.iter().map(|(a, _)| *a).find(|a| *a == action)
}

/// Fills the Mac's menu bar. Windows and Linux have no such bar: the same
/// actions are in the window.
pub fn set_menus(_cx: &mut App) {
    #[cfg(target_os = "macos")]
    native::set_menus(_cx);
}

/// Development builds use the voice helpers built in the main workspace.
pub fn use_development_helpers() {
    let built = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/release");
    if cfg!(debug_assertions) && std::env::var_os(speakit_app::platform::BIN_DIR_VAR).is_none() && built.is_dir() {
        // Single-threaded here: nothing else reads the environment yet.
        std::env::set_var(speakit_app::platform::BIN_DIR_VAR, built);
    }
}

/// Files shipped with the app: the folder that holds `ext/`.
pub fn resources() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let dir = exe.parent()?;
    let mut places = vec![dir.to_path_buf(), dir.join("resources")];
    if cfg!(target_os = "macos") {
        places.push(dir.join("../Resources"));
    }
    if cfg!(target_os = "linux") {
        places.push(dir.join("../lib/Sovirae"));
    }
    if cfg!(debug_assertions) {
        places.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".."));
    }
    places.into_iter().find(|p| p.join("ext/manifest.json").is_file())
}

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// Where exported audio is offered to be saved first.
pub fn music_folder() -> PathBuf {
    let home = home().unwrap_or_default();
    [home.join("Music"), home.clone()].into_iter().find(|p| p.is_dir()).unwrap_or(home)
}

/// Mica on Windows 11 and blur on the Mac need a see-through sidebar, which
/// arrives with those systems' own checks; until then every window is solid.
pub fn window_background() -> WindowBackgroundAppearance {
    if cfg!(target_os = "linux") {
        // Rounded corners and the shadow are drawn inside the window.
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    }
}
