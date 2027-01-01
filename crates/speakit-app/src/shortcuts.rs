//! Global shortcuts (spec §11), apart from registering them: that needs the
//! interface toolkit or the desktop. Read actions are always wanted;
//! playback actions only while a reading session exists, so ordinary editing
//! chords such as Ctrl+Shift+Arrow keep working in other apps the rest of
//! the time.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::controller::Command;
use crate::settings::Shortcuts;
use crate::App;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    pub action: &'static str,
    pub binding: String,
    pub playback_only: bool,
    pub registered: bool,
    pub error: Option<String>,
    /// Known uses of this chord elsewhere on this platform.
    pub conflict: Option<&'static str>,
}

/// When each action last ran, to ignore key repeat.
pub(crate) type LastFired = Mutex<HashMap<&'static str, Instant>>;

/// Chords the platform or common apps already use (spec §11.1).
pub fn known_conflict(binding: &str) -> Option<&'static str> {
    let b = binding.to_ascii_lowercase().replace("option", "alt").replace("cmd", "command");
    let table: &[(&str, &str)] = if cfg!(target_os = "macos") {
        &[
            ("command+alt+space", "Opens a Finder search window by default."),
            ("command+alt+arrowleft", "Switches tabs in Chrome, Safari, and many editors."),
            ("command+alt+arrowright", "Switches tabs in Chrome, Safari, and many editors."),
        ]
    } else {
        &[
            ("control+shift+arrowleft", "Selects text word by word in most editors."),
            ("control+shift+arrowright", "Selects text word by word in most editors."),
            ("control+shift+arrowup", "Selects or moves paragraphs and lines in Word and code editors."),
            ("control+shift+arrowdown", "Selects or moves paragraphs and lines in Word and code editors."),
            ("control+shift+r", "Hard reload in Chrome."),
            ("control+shift+s", "Save As in many applications."),
        ]
    };
    table.iter().find(|(k, _)| *k == b).map(|(_, v)| *v)
}

/// A chord without a modifier would take that key from every other app.
pub fn require_modifier(binding: &str) -> Result<(), String> {
    if binding.split('+').count() > 1 {
        Ok(())
    } else {
        Err("Global shortcuts need at least one modifier key.".into())
    }
}

/// Names shown in lists of shortcuts.
pub fn action_title(action: &str) -> &'static str {
    match action {
        "speakClipboard" => "Speak clipboard",
        "readSelection" => "Read selected text",
        "playPause" => "Play/pause",
        "skipBack" => "Skip back 10 seconds",
        "skipForward" => "Skip forward 10 seconds",
        "speedUp" => "Speed up",
        "slowDown" => "Slow down",
        "stop" => "Stop and hide player",
        _ => "",
    }
}

fn action_label(action: &str) -> &'static str {
    match action {
        "speakClipboard" => "Speak clipboard",
        "readSelection" => "Read selected text",
        "playPause" => "Play/pause",
        "skipBack" => "Skip back",
        "skipForward" => "Skip forward",
        "speedUp" => "Speed up",
        "slowDown" => "Slow down",
        "stop" => "Stop",
        _ => "another action",
    }
}

/// Readable platform label, e.g. "⌘⌥R" on macOS or "Ctrl+Shift+R".
pub fn display_binding(binding: &str) -> String {
    let parts: Vec<&str> = binding.split('+').collect();
    let mac = cfg!(target_os = "macos");
    let label = |p: &str| -> String {
        match p.to_ascii_lowercase().as_str() {
            "command" | "cmd" | "super" => if mac { "⌘".into() } else if cfg!(windows) { "Win".into() } else { "Super".into() },
            "alt" | "option" => if mac { "⌥".into() } else { "Alt".into() },
            "control" | "ctrl" => if mac { "⌃".into() } else { "Ctrl".into() },
            "shift" => if mac { "⇧".into() } else { "Shift".into() },
            "arrowleft" => "←".into(),
            "arrowright" => "→".into(),
            "arrowup" => "↑".into(),
            "arrowdown" => "↓".into(),
            other => {
                let o = other.strip_prefix("key").unwrap_or(other);
                let mut c = o.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        }
    };
    let labels: Vec<String> = parts.iter().map(|p| label(p)).collect();
    if mac { labels.concat() } else { labels.join("+") }
}

impl App {
    /// The shortcuts to have registered right now, as (action, binding).
    pub fn wanted_shortcuts(&self) -> Vec<(&'static str, String)> {
        let settings = self.settings();
        if settings.hotkeys_paused {
            return Vec::new();
        }
        let playback = self.playback_active();
        let entries = settings.shortcuts.entries();
        entries
            .iter()
            .filter(|(a, _, only)| (playback || !only) && (*a != "readSelection" || self.core().options.read_selection)).map(|(a, b, _)| (*a, b.to_string())).collect()
    }

    /// Every shortcut with the state its registration is in.
    pub fn shortcut_status(
        &self,
        registered: impl Fn(&str) -> bool,
        error: impl Fn(&str) -> Option<String>,
    ) -> Vec<ShortcutStatus> {
        let settings = self.settings();
        settings
            .shortcuts
            .entries()
            .into_iter()
            .map(|(action, binding, playback_only)| ShortcutStatus {
                action,
                binding: binding.to_string(),
                playback_only,
                registered: registered(action),
                error: error(action),
                conflict: known_conflict(binding),
            })
            .collect()
    }

    /// Saves a changed binding, or the default one for `None`. The shell
    /// checks beforehand that it can register the chord, and does so after.
    pub fn set_shortcut(&self, action: &str, binding: Option<String>) -> Result<(), String> {
        let binding = match binding {
            Some(b) => {
                require_modifier(&b)?;
                b
            }
            None => Shortcuts::default()
                .entries()
                .iter()
                .find(|(a, _, _)| *a == action)
                .map(|(_, b, _)| b.to_string())
                .ok_or("unknown action")?,
        };
        let core = self.core();
        let offered = |a: &str| a != "readSelection" || core.options.read_selection;
        let mut s = core.settings.lock().unwrap();
        let normalized = binding.to_ascii_lowercase();
        if let Some((other, _, _)) =
            s.shortcuts.entries().iter().find(|(a, b, _)| *a != action && offered(a) && b.to_ascii_lowercase() == normalized)
        {
            return Err(format!("This shortcut is already used by {}.", action_label(other)));
        }
        if !s.shortcuts.set(action, binding) {
            return Err("unknown action".into());
        }
        core.store.save(&s);
        Ok(())
    }

    /// Runs the action of a pressed shortcut.
    pub fn shortcut_pressed(&self, action: &str) {
        let core = self.core();
        let known = Shortcuts::default();
        let Some(action) = known.entries().iter().map(|(a, _, _)| *a).find(|a| *a == action) else { return };

        // Ignore repeats; limit held skip/speed keys to four actions per second.
        let min_gap = match action {
            "skipBack" | "skipForward" | "speedUp" | "slowDown" => Duration::from_millis(250),
            _ => Duration::from_millis(400),
        };
        {
            let mut last = core.last_fired.lock().unwrap();
            if last.get(action).is_some_and(|t| t.elapsed() < min_gap) {
                return;
            }
            last.insert(action, Instant::now());
        }

        match action {
            "speakClipboard" => self.speak_clipboard(false),
            "readSelection" => self.read_selection(),
            "playPause" => core.controller.send(Command::TogglePause),
            "stop" => core.controller.send(Command::Stop),
            "skipBack" | "skipForward" => {
                let snap = core.settings.lock().unwrap().sentence_snap;
                let delta_ms = if action == "skipBack" { -10_000 } else { 10_000 };
                core.controller.send(Command::Skip { delta_ms, snap });
            }
            "speedUp" | "slowDown" => self.change_rate(if action == "speedUp" { 0.1 } else { -0.1 }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::display_binding;

    #[test]
    fn labels_bindings() {
        if cfg!(target_os = "macos") {
            assert_eq!(display_binding("Command+Alt+R"), "⌘⌥R");
            assert_eq!(display_binding("Command+Alt+ArrowLeft"), "⌘⌥←");
        } else {
            assert_eq!(display_binding("Control+Shift+Space"), "Ctrl+Shift+Space");
        }
    }
}

