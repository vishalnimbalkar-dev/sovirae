//! An interface that records what it was told, and tests of the app through it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use crate::{App, AppEvent, Dirs, Options, Question, Settings, Shell};

#[derive(Default)]
pub struct TestShell {
    pub events: Mutex<Vec<AppEvent>>,
    pub questions: Mutex<Vec<Question>>,
    pub changes: Mutex<usize>,
    pub refuse_login: bool,
    pub save_to: Option<PathBuf>,
}

impl Shell for TestShell {
    fn event(&self, event: AppEvent) {
        self.events.lock().unwrap().push(event);
    }
    fn show_player(&self) {}
    fn hide_player(&self) {}
    fn main_focused(&self) -> bool {
        true
    }
    fn show_main(&self, _: Option<&str>) {}
    fn playback_active(&self, _: bool) {}
    fn set_start_at_login(&self, _: bool) -> Result<(), String> {
        if self.refuse_login { Err("no".into()) } else { Ok(()) }
    }
    fn settings_changed(&self, _: &Settings, _: &Settings) {
        *self.changes.lock().unwrap() += 1;
    }
    fn confirm(&self, question: Question) -> bool {
        self.questions.lock().unwrap().push(question);
        true
    }
    fn save_file(&self, _: &str) -> Option<PathBuf> {
        self.save_to.clone()
    }
}

/// Starts the app in `folder`, apart from any installed copy.
pub fn start(folder: &Path) -> (App, Arc<TestShell>) {
    start_with(folder, TestShell::default())
}

fn start_with(folder: &Path, shell: TestShell) -> (App, Arc<TestShell>) {
    let shell = Arc::new(shell);
    let dirs = Dirs { config: folder.into(), data: folder.into(), resources: None };
    let options = Options { models: None, socket: Some(folder.join("b.sock")), register_browsers: false, ..Default::default() };
    (App::start_with(dirs, options, shell.clone()), shell)
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sovirae-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn settings_are_saved_and_announced() {
    let dir = folder("settings");
    let (app, shell) = start(&dir);
    let next = app.update_settings(json!({ "rate": 9, "theme": "dark", "pairedExtensions": ["x"], "junk": 1 })).unwrap();
    assert_eq!((next.rate, next.theme.as_str()), (3.0, "dark"));
    assert!(next.paired_extensions.is_empty(), "pairings have their own commands");
    assert_eq!(*shell.changes.lock().unwrap(), 1);
    assert!(shell.events.lock().unwrap().iter().any(|e| matches!(e, AppEvent::Settings(s) if s.theme == "dark")));
    assert!(app.update_settings(json!(3)).is_err());
    app.shutdown();
    assert_eq!(start(&dir).0.settings().rate, 3.0, "read back from disk");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_login_item_changes_nothing() {
    let dir = folder("login");
    let (app, shell) = start_with(&dir, TestShell { refuse_login: true, ..Default::default() });
    let error = app.update_settings(json!({ "startAtLogin": true, "theme": "dark" })).unwrap_err();
    assert_eq!(error, "Start at login could not be changed: no");
    assert!(!app.settings().start_at_login && app.settings().theme == "system");
    assert_eq!(*shell.changes.lock().unwrap(), 0);
    app.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shortcuts_are_checked_before_saving() {
    let dir = folder("shortcuts");
    let (app, _) = start(&dir);
    assert_eq!(app.set_shortcut("stop", Some("X".into())).unwrap_err(), "Global shortcuts need at least one modifier key.");
    let taken = app.settings().shortcuts.play_pause.to_uppercase();
    assert_eq!(app.set_shortcut("stop", Some(taken)).unwrap_err(), "This shortcut is already used by Play/pause.");
    assert!(app.set_shortcut("dance", None).is_err());
    app.set_shortcut("stop", Some("Control+Alt+F9".into())).unwrap();
    assert_eq!(app.settings().shortcuts.stop, "Control+Alt+F9");
    app.set_shortcut("stop", None).unwrap();
    assert_eq!(app.settings().shortcuts.stop, crate::Shortcuts::default().stop);

    let wanted: Vec<_> = app.wanted_shortcuts().into_iter().map(|(a, _)| a).collect();
    assert_eq!(wanted, ["speakClipboard", "readSelection"], "playback keys only while reading");
    app.update_settings(json!({ "hotkeysPaused": true })).unwrap();
    assert!(app.wanted_shortcuts().is_empty());

    let rate = app.settings().rate;
    app.shortcut_pressed("speedUp");
    app.shortcut_pressed("speedUp");
    assert!((app.settings().rate - rate - 0.1).abs() < 0.01, "a repeat within 250 ms is ignored");
    app.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_interface_may_leave_out_read_selection() {
    let dir = folder("selection");
    let dirs = Dirs { config: dir.clone(), data: dir.clone(), resources: None };
    let options =
        Options { socket: Some(dir.join("b.sock")), register_browsers: false, read_selection: false, ..Default::default() };
    let app = App::start_with(dirs, options, Arc::new(TestShell::default()));
    let wanted: Vec<_> = app.wanted_shortcuts().into_iter().map(|(a, _)| a).collect();
    assert_eq!(wanted, ["speakClipboard"]);
    let unused = app.settings().shortcuts.read_selection;
    app.set_shortcut("speakClipboard", Some(unused)).expect("its keys are free for others");
    app.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn turned_away_extensions_are_listed_until_allowed_to_ask() {
    let dir = folder("declined");
    let (app, _) = start(&dir);
    let id = "abcdefghijklmnopabcdefghijklmnop";
    app.bridge_revoke(id);
    assert_eq!(app.bridge_status().declined, [id]);
    app.bridge_allow_again(id);
    assert!(app.bridge_status().declined.is_empty());
    app.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The whole pairing conversation over the socket, as the native host has it.
#[test]
#[cfg(unix)]
fn an_extension_pairs_over_its_own_socket() {
    use speakit_protocol::{read_frame, write_frame};
    use std::os::unix::net::UnixStream;
    let dir = folder("bridge");
    let (app, shell) = start(&dir);
    app.start_bridge();
    let mut socket = None;
    for _ in 0..200 {
        socket = UnixStream::connect(dir.join("b.sock")).ok();
        if socket.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut s = socket.expect("the bridge listens");
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let origin = format!("chrome-extension://{}/", crate::EXTENSION_ID);
    write_frame(&mut s, &json!({ "t": "attach", "origin": origin }).to_string()).unwrap();
    write_frame(&mut s, &json!({ "t": "hello", "v": 1, "ext": "test" }).to_string()).unwrap();
    let mut pairing = Vec::new();
    while pairing.last().map(String::as_str) != Some("paired") {
        let frame = read_frame(&mut s, 64 << 10).unwrap().expect("an answer");
        let v: serde_json::Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(v["t"], "hello.ack");
        pairing.push(v["pairing"].as_str().unwrap().to_string());
    }
    let questions = shell.questions.lock().unwrap();
    assert_eq!((questions.len(), questions[0].warning), (1, false), "asked once; the official extension is no warning");
    assert_eq!(app.settings().paired_extensions, [crate::EXTENSION_ID]);
    assert!(app.bridge_status().listening);
    drop(questions);
    app.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
