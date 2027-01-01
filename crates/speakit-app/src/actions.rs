//! Actions shared by shortcuts, the tray, and the interface.

use std::time::Duration;

use speakit_core::{SourceKind, SourceReference, SpeakRequest};

use crate::controller::{Command, Notice};
use crate::settings::round_rate;
use crate::shortcuts::display_binding;
use crate::App;

enum ClipboardText {
    Text(String),
    Empty,
    NotText,
    Busy,
}

/// Reads Unicode text with a short bounded retry for contention (spec §6.1).
/// Never modifies the clipboard.
fn read_clipboard() -> ClipboardText {
    let mut last = ClipboardText::Busy;
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(60));
        }
        let mut cb = match arboard::Clipboard::new() {
            Ok(cb) => cb,
            Err(_) => continue,
        };
        match cb.get_text() {
            Ok(t) if t.trim().is_empty() => return ClipboardText::Empty,
            Ok(t) => return ClipboardText::Text(t),
            Err(arboard::Error::ContentNotAvailable) => {
                // Distinguish an empty clipboard from non-text content.
                last = if cb.get_image().is_ok() { ClipboardText::NotText } else { ClipboardText::Empty };
                return last;
            }
            Err(arboard::Error::ClipboardOccupied) => last = ClipboardText::Busy,
            Err(_) => last = ClipboardText::NotText,
        }
    }
    last
}

/// Paste button on the Read screen: reads the clipboard only when clicked.
/// Can block briefly.
pub fn read_clipboard_text() -> Result<String, String> {
    match read_clipboard() {
        ClipboardText::Text(t) => Ok(t),
        ClipboardText::Empty => Err("Clipboard is empty. Copy some text and try again.".into()),
        ClipboardText::NotText => Err("Clipboard does not contain text.".into()),
        ClipboardText::Busy => Err("Clipboard is busy. Try again.".into()),
    }
}

impl App {
    fn notify_user(&self, code: &'static str, message: &str) {
        self.core().notify(&Notice { code, message: message.into(), action: None });
    }

    pub fn speak_clipboard(&self, truncate: bool) {
        let app = self.clone();
        // Clipboard access can block briefly; keep it off the main thread.
        std::thread::spawn(move || match read_clipboard() {
            ClipboardText::Text(text) => app.core().controller.send(Command::Speak {
                request: SpeakRequest {
                    text,
                    source: SourceReference { kind: SourceKind::Clipboard, display_name: Some("Clipboard".into()) },
                    language_hint: None,
                },
                truncate,
                reply: None,
            }),
            ClipboardText::Empty => app.notify_user("NO_TEXT", "Clipboard is empty. Copy some text and try again."),
            ClipboardText::NotText => app.notify_user("NOT_TEXT", "Clipboard does not contain text."),
            ClipboardText::Busy => app.notify_user("CLIPBOARD_BUSY", "Clipboard is busy. Try again."),
        });
    }

    /// Direct selection capture is delivered in step 8; until then explain the
    /// reliable fallback instead of guessing (spec §6.2, §11.2).
    pub fn read_selection(&self) {
        let chord = display_binding(&self.core().settings.lock().unwrap().shortcuts.speak_clipboard);
        self.notify_user(
            "CAPTURE_UNAVAILABLE",
            &format!("Reading a selection directly isn't available yet. Copy the text, then press {chord}."),
        );
    }

    pub(crate) fn change_rate(&self, delta: f32) {
        let core = self.core();
        let rate = {
            let mut s = core.settings.lock().unwrap();
            s.rate = round_rate(s.rate + delta);
            core.store.save(&s);
            s.rate
        };
        core.controller.send(Command::SetRate(rate));
    }
}
