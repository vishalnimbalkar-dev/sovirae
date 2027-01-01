//! Sovirae's app logic without an interface toolkit: settings, the playback
//! session, voice models, Studio, the Chrome bridge, and shortcut data. An
//! interface implements [`Shell`] and calls [`App`].

mod actions;
mod app;
mod bridge;
pub mod controller;
pub mod models;
pub mod platform;
pub mod settings;
pub mod shortcuts;
pub mod studio;
#[cfg(test)]
mod testing;

pub use actions::read_clipboard_text;
pub use app::{voice_display, App, AppEvent, Dirs, Options, ProcessorStatus, Question, Shell};
pub use bridge::{BridgeStatus, BrowserStatus, TestResult, EXTENSION_ID};
pub use controller::{DocumentView, Envelope, Notice};
pub use models::{ArtifactView, ModelView};
pub use settings::{Processor, ResourceProfile, Settings, Shortcuts};
pub use shortcuts::ShortcutStatus;
pub use speakit_core::{PlaybackSnapshot, PlaybackStatus, PronunciationRule, SourceKind, SourceReference};
pub use speakit_models::Progress;
pub use speakit_tts::VoiceInfo;
pub use studio::{Feature, Generated, Paragraph, ParagraphStatus, Project, ProjectSummary, Version};
