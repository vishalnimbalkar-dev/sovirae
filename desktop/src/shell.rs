//! Connects the app logic to the interface. Its calls come from any thread,
//! so each one becomes a message for the main thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Arc;

use futures::channel::mpsc::UnboundedSender;
use speakit_app::{AppEvent, Question, Settings, Shell};

use crate::platform;

#[derive(Debug)]
pub enum Message {
    App(AppEvent),
    Platform(platform::Event),
    ShowPlayer,
    HidePlayer,
    ShowMain(Option<String>),
    /// Shortcuts to register may have changed.
    Shortcuts,
    SettingsChanged(Box<(Settings, Settings)>),
    Confirm(Question, SyncSender<bool>),
    SaveFile(String, SyncSender<Option<PathBuf>>),
}

pub type Sender = UnboundedSender<Message>;

pub struct Ui {
    pub messages: Sender,
    /// Kept by the main window; asked for from other threads.
    pub main_focused: Arc<AtomicBool>,
}

impl Ui {
    fn send(&self, message: Message) {
        // Fails only while quitting, when nothing is left to show.
        let _ = self.messages.unbounded_send(message);
    }
}

impl Shell for Ui {
    fn event(&self, event: AppEvent) {
        self.send(Message::App(event));
    }
    fn show_player(&self) {
        self.send(Message::ShowPlayer);
    }
    fn hide_player(&self) {
        self.send(Message::HidePlayer);
    }
    fn main_focused(&self) -> bool {
        self.main_focused.load(Ordering::Relaxed)
    }
    fn show_main(&self, screen: Option<&str>) {
        self.send(Message::ShowMain(screen.map(Into::into)));
    }
    fn playback_active(&self, _active: bool) {
        self.send(Message::Shortcuts);
    }
    fn set_start_at_login(&self, on: bool) -> Result<(), String> {
        platform::set_start_at_login(on)
    }
    fn settings_changed(&self, old: &Settings, new: &Settings) {
        self.send(Message::SettingsChanged(Box::new((old.clone(), new.clone()))));
    }
    fn confirm(&self, question: Question) -> bool {
        let (tx, rx) = sync_channel(1);
        self.send(Message::Confirm(question, tx));
        // A closed window or a quitting app counts as no.
        rx.recv().unwrap_or(false)
    }
    fn save_file(&self, suggested: &str) -> Option<PathBuf> {
        let (tx, rx) = sync_channel(1);
        self.send(Message::SaveFile(suggested.into(), tx));
        rx.recv().ok().flatten()
    }
}
