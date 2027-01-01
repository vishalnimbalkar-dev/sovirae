//! Global shortcuts that Sovirae registers itself: macOS, Windows, and X11.
//! Used on the main thread only.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use speakit_app::{App, ShortcutStatus};

use super::{emit, known_action, Event};
use crate::shell::Sender;

const TAKEN: &str = "Another application is using this shortcut, or the system denied it.";

#[derive(Default)]
struct Hotkeys {
    manager: Option<GlobalHotKeyManager>,
    /// Why nothing can be registered at all.
    problem: Option<String>,
    active: HashMap<&'static str, HotKey>,
    errors: HashMap<&'static str, String>,
    suspended: bool,
    events: Option<Sender>,
}

thread_local! {
    static HOTKEYS: RefCell<Hotkeys> = RefCell::default();
}

/// Which action a pressed key belongs to; read on the listening thread.
static PRESSED: Mutex<Vec<(u32, &'static str)>> = Mutex::new(Vec::new());

pub fn start(core: &App, events: Sender) {
    let tx = events.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        if e.state() != HotKeyState::Pressed {
            return;
        }
        let action = PRESSED.lock().unwrap().iter().find(|(id, _)| *id == e.id()).map(|(_, a)| *a);
        if let Some(action) = action {
            emit(&tx, Event::Action(action));
        }
    }));
    HOTKEYS.with_borrow_mut(|h| {
        h.events = Some(events);
        match GlobalHotKeyManager::new() {
            Ok(m) => h.manager = Some(m),
            Err(e) => {
                log::warn!("shortcuts: not available: {e}");
                h.problem = Some("The system does not let Sovirae register shortcuts.".into());
            }
        }
    });
    apply(core);
}

/// Registers exactly the shortcuts the current state calls for.
pub fn apply(core: &App) {
    let wanted = core.wanted_shortcuts();
    HOTKEYS.with_borrow_mut(|h| {
        let Some(manager) = &h.manager else { return };
        let mut desired: HashMap<&'static str, HotKey> = HashMap::new();
        h.errors.clear();
        if !h.suspended {
            for (action, binding) in &wanted {
                let Some(action) = known_action(action) else { continue };
                match binding.parse::<HotKey>() {
                    Ok(key) => {
                        desired.insert(action, key);
                    }
                    Err(e) => {
                        h.errors.insert(action, e.to_string());
                    }
                }
            }
        }
        h.active.retain(|action, key| {
            let keep = desired.get(action) == Some(key);
            if !keep {
                if let Err(e) = manager.unregister(*key) {
                    log::warn!("shortcut {action} could not be released: {e}");
                }
            }
            keep
        });
        for (action, key) in desired {
            if h.active.contains_key(action) {
                continue;
            }
            if h.active.values().any(|k| *k == key) {
                h.errors.insert(action, "Another Sovirae action already uses this shortcut.".into());
                continue;
            }
            match manager.register(key) {
                Ok(()) => {
                    h.active.insert(action, key);
                }
                Err(e) => {
                    log::warn!("shortcut {action} could not be registered: {e}");
                    h.errors.insert(action, TAKEN.into());
                }
            }
        }
        *PRESSED.lock().unwrap() = h.active.iter().map(|(a, k)| (k.id(), *a)).collect();
        if let Some(events) = &h.events {
            emit(events, Event::ShortcutsChanged);
        }
    });
}

/// Releases everything while a new chord is recorded.
pub fn suspend(on: bool, core: &App) {
    HOTKEYS.with_borrow_mut(|h| h.suspended = on);
    apply(core);
}

pub fn status(core: &App) -> Vec<ShortcutStatus> {
    HOTKEYS.with_borrow(|h| {
        core.shortcut_status(
            |a| h.active.contains_key(a),
            |a| h.errors.get(a).cloned().or_else(|| h.problem.clone()),
        )
    })
}

/// Whether the system could register this chord at all.
pub fn check(binding: &str) -> Result<(), String> {
    binding.parse::<HotKey>().map(|_| ()).map_err(|_| "That key cannot be used in a global shortcut.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_chords_can_be_registered() {
        for (action, binding, _) in speakit_app::Shortcuts::default().entries() {
            assert!(check(binding).is_ok(), "{action}: {binding}");
        }
        assert!(check("Control+Shift+Nonsense").is_err());
    }
}
