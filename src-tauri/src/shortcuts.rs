//! Registers global shortcuts (spec §11). Which ones are wanted, and what
//! they do, is decided in `speakit-app`.

use std::collections::HashMap;
use std::sync::Mutex;

use speakit_app::ShortcutStatus;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::AppState;

#[derive(Default)]
pub struct ShortcutManager {
    /// action → registered shortcut
    active: Mutex<HashMap<&'static str, Shortcut>>,
    errors: Mutex<HashMap<&'static str, String>>,
    apply_lock: Mutex<()>,
}

impl ShortcutManager {
    /// Records that every shortcut was released outside `apply`.
    pub fn forget_all(&self) {
        let _serial = self.apply_lock.lock().unwrap();
        self.active.lock().unwrap().clear();
    }
}

pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                on_pressed(app, shortcut);
            }
        })
        .build()
}

pub fn parse(binding: &str) -> Result<Shortcut, String> {
    binding.parse::<Shortcut>().map_err(|e| e.to_string())
}

/// Registers exactly the shortcuts the current state calls for.
pub fn apply<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<AppState>() else { return };
    let gs = app.global_shortcut();

    let mut desired: HashMap<&'static str, Shortcut> = HashMap::new();
    let mut errors = HashMap::new();
    for (action, binding) in state.app.wanted_shortcuts() {
        match parse(&binding) {
            Ok(s) => {
                desired.insert(action, s);
            }
            Err(e) => {
                errors.insert(action, e);
            }
        }
    }

    // Registration round-trips through the main thread, where the key
    // handler also runs, so never hold `active` while registering.
    let _serial = state.shortcuts.apply_lock.lock().unwrap();
    let mut current = state.shortcuts.active.lock().unwrap().clone();
    let stale: Vec<&'static str> = current
        .iter()
        .filter(|(a, s)| desired.get(*a) != Some(*s))
        .map(|(a, _)| *a)
        .collect();
    for action in stale {
        if let Some(s) = current.remove(action) {
            let _ = gs.unregister(s);
        }
    }
    for (action, shortcut) in desired {
        if current.contains_key(action) {
            continue;
        }
        if current.values().any(|s| *s == shortcut) {
            errors.insert(action, "Another Sovirae action already uses this shortcut.".into());
            continue;
        }
        match gs.register(shortcut) {
            Ok(()) => {
                current.insert(action, shortcut);
            }
            Err(e) => {
                log::warn!("shortcut {action} could not be registered: {e}");
                errors.insert(action, "Another application is using this shortcut, or the system denied it.".into());
            }
        }
    }
    *state.shortcuts.active.lock().unwrap() = current;
    *state.shortcuts.errors.lock().unwrap() = errors;
}

pub fn status<R: Runtime>(app: &AppHandle<R>) -> Vec<ShortcutStatus> {
    let state = app.state::<AppState>();
    let active = state.shortcuts.active.lock().unwrap();
    let errors = state.shortcuts.errors.lock().unwrap();
    state.app.shortcut_status(|a| active.contains_key(a), |a| errors.get(a).cloned())
}

fn on_pressed<R: Runtime>(app: &AppHandle<R>, shortcut: &Shortcut) {
    let Some(state) = app.try_state::<AppState>() else { return };
    let action = {
        let active = state.shortcuts.active.lock().unwrap();
        active.iter().find(|(_, s)| *s == shortcut).map(|(a, _)| *a)
    };
    if let Some(action) = action {
        state.app.shortcut_pressed(action);
    }
}
