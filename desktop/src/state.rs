//! What the windows show: a copy of the app's data that changes only on the
//! main thread, and the actions that change it.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{App, AppContext as _, Context, Entity, Global, SharedString};
use serde_json::{json, Value};
use speakit_app::{
    AppEvent, BridgeStatus, DocumentView, Envelope, ModelView, Notice, PlaybackSnapshot, PlaybackStatus,
    ProcessorStatus, Project, ProjectSummary, Settings, ShortcutStatus, VoiceInfo,
};

use crate::format;
use crate::player::speech::Speech;
use crate::timeline::Timeline;
use crate::voice::Look;

/// How far the playhead may run past the last report. When reports stop
/// there is no sound, so it must stop too.
const MAX_LEAD_MS: f32 = 500.0;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Screen {
    #[default]
    Read,
    Voices,
    /// A Studio project by id; `None` before there is one.
    Studio(Option<String>),
    Settings,
}

pub struct State {
    pub core: speakit_app::App,
    pub screen: Screen,
    pub settings: Settings,
    pub snapshot: PlaybackSnapshot,
    reported: Instant,
    pub document: Option<Arc<DocumentView>>,
    envelopes: HashMap<usize, Envelope>,
    /// Those of the reading before: a voice preview interrupts a paused one,
    /// and finished audio is not described again when it goes on.
    earlier: Option<(u64, HashMap<usize, Envelope>)>,
    pub timeline: Rc<Timeline>,
    /// The document's sentences.
    pub speech: Rc<Speech>,
    /// The full-window listening view is open.
    pub listening: bool,
    /// Volume to return to after muting.
    audible: f32,
    pub voices: Vec<VoiceInfo>,
    pub models: Vec<ModelView>,
    pub processor: Option<ProcessorStatus>,
    pub bridge: Option<BridgeStatus>,
    pub projects: Vec<ProjectSummary>,
    /// Projects opened since the start, by id.
    pub open: HashMap<String, Project>,
    pub shortcuts: Vec<ShortcutStatus>,
    pub notice: Option<Notice>,
    /// The Read screen's text; it lives only while the app runs (spec §4.1).
    pub draft: SharedString,
    /// The reading that was started from the draft.
    pub draft_session: Option<u64>,
    /// The Read screen's listening panel is open, where there is room for it.
    pub read_panel: bool,
}

struct Handle(Entity<State>);
impl Global for Handle {}

impl State {
    pub fn init(core: speakit_app::App, cx: &mut App) -> Entity<State> {
        let state = cx.new(|_| State {
            screen: Screen::default(),
            settings: core.settings(),
            snapshot: core.snapshot(),
            reported: Instant::now(),
            document: core.document().map(Into::into),
            envelopes: HashMap::new(),
            earlier: None,
            timeline: Rc::default(),
            speech: Rc::default(),
            listening: false,
            audible: 0.8,
            voices: Vec::new(),
            models: Vec::new(),
            processor: None,
            bridge: None,
            projects: Vec::new(),
            open: HashMap::new(),
            shortcuts: Vec::new(),
            notice: None,
            draft: SharedString::default(),
            draft_session: None,
            read_panel: true,
            core,
        });
        cx.set_global(Handle(state.clone()));
        state.update(cx, |s, cx| {
            s.load_voices(cx);
            s.load_projects(cx);
        });
        state
    }

    pub fn entity(cx: &App) -> Entity<State> {
        cx.global::<Handle>().0.clone()
    }

    pub fn get(cx: &App) -> &State {
        cx.global::<Handle>().0.read(cx)
    }

    /// Runs `f` on the state from a control's callback.
    pub fn act(cx: &mut App, f: impl FnOnce(&mut State, &mut Context<State>)) {
        Self::entity(cx).update(cx, f);
    }

    /// Work that may block runs elsewhere; `done` gets the result back here.
    pub fn work<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(speakit_app::App) -> T + Send + 'static,
        done: impl FnOnce(&mut State, T, &mut Context<State>) + 'static,
    ) {
        let core = self.core.clone();
        let task = cx.background_spawn(async move { work(core) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            // The state lives as long as the app; this fails only on exit.
            let _ = this.update(cx, |s, cx| {
                done(s, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_voices(&mut self, cx: &mut Context<Self>) {
        self.work(cx, |core| (core.voices(), core.models()), |s, (voices, models), _| {
            match voices {
                Ok(v) => s.voices = v,
                Err(e) => s.complain(e),
            }
            s.models = models;
        });
        self.load_processor(cx);
    }

    pub fn load_processor(&mut self, cx: &mut Context<Self>) {
        self.work(cx, |core| core.processor_status(), |s, p, _| s.processor = Some(p));
    }

    pub fn load_projects(&mut self, cx: &mut Context<Self>) {
        self.work(cx, |core| core.studio_list(), |s, list, _| s.projects = list);
    }

    pub fn load_bridge(&mut self, cx: &mut Context<Self>) {
        self.work(cx, |core| core.bridge_status(), |s, b, _| s.bridge = Some(b));
    }

    /// Shows a problem at the top of the screen.
    pub fn complain(&mut self, message: impl Into<String>) {
        self.notice = Some(Notice { code: "INTERFACE", message: message.into(), action: None });
    }

    /// Something the app logic reported.
    pub fn receive(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::Playback(snapshot) => {
                if snapshot.session_id != self.snapshot.session_id {
                    // A reading that worked makes an old problem moot.
                    self.notice = None;
                }
                if snapshot.status.is_active() {
                    // The speed shortcuts change it without a settings event.
                    self.settings.rate = snapshot.rate;
                }
                if snapshot.status != self.snapshot.status {
                    log::debug!("playback: {:?}", snapshot.status);
                }
                self.listening &= snapshot.status.is_active();
                self.snapshot = snapshot;
                self.reported = Instant::now();
            }
            AppEvent::Notice(notice) => self.notice = Some(notice),
            AppEvent::Document(doc) => {
                let current = self.document.as_ref().map(|d| d.session_id);
                if current != Some(doc.session_id) {
                    let known = match self.earlier.take() {
                        Some((session, known)) if session == doc.session_id => known,
                        _ => HashMap::new(),
                    };
                    let old = std::mem::replace(&mut self.envelopes, known);
                    self.earlier = current.map(|session| (session, old));
                }
                self.timeline = Rc::new(Timeline::build(&doc, &self.envelopes));
                self.speech = Rc::new(Speech::build(&doc));
                self.document = Some(doc);
            }
            AppEvent::Envelope(envelope) => {
                if let Some(doc) = self.document.as_ref().filter(|d| d.session_id == envelope.session_id) {
                    self.envelopes.insert(envelope.segment, envelope);
                    self.timeline = Rc::new(Timeline::build(doc, &self.envelopes));
                }
            }
            AppEvent::Settings(settings) => self.settings = *settings,
            AppEvent::Model(model) => {
                let old = self.models.iter().position(|m| m.id == model.id);
                let changed = old.is_none_or(|i| {
                    self.models[i].installed_artifact != model.installed_artifact
                        || self.models[i].voices_missing != model.voices_missing
                });
                match old {
                    Some(i) => self.models[i] = *model,
                    None => self.models.push(*model),
                }
                if changed {
                    self.load_voices(cx);
                }
            }
            AppEvent::Bridge(status) => self.bridge = Some(*status),
            AppEvent::Studio(project) => {
                self.open.insert(project.id.clone(), *project);
                self.load_projects(cx);
            }
        }
        cx.notify();
    }

    // ---- Playback ----

    pub fn active(&self) -> bool {
        self.snapshot.status.is_active()
    }

    pub fn playing(&self) -> bool {
        self.snapshot.status == PlaybackStatus::Playing
    }

    /// Source time in milliseconds, moving between reports while playing.
    pub fn position_ms(&self) -> f32 {
        let at = self.snapshot.position_ms as f32;
        if !self.playing() {
            return at;
        }
        at + (self.reported.elapsed().as_secs_f32() * 1000.0).min(MAX_LEAD_MS) * self.snapshot.rate
    }

    /// Speech loudness right now, 0–1.
    pub fn level(&self) -> f32 {
        if self.playing() { self.timeline.level(self.position_ms()).unwrap_or(0.0) } else { 0.0 }
    }

    /// What the player says instead of a time, if it is not simply playing.
    pub fn status_text(&self) -> Option<SharedString> {
        Some(match self.snapshot.status {
            PlaybackStatus::LoadingVoice => "Loading voice…".into(),
            PlaybackStatus::Preparing => "Preparing text…".into(),
            PlaybackStatus::Buffering => "Buffering audio…".into(),
            PlaybackStatus::Recovering => "Reconnecting audio…".into(),
            PlaybackStatus::Error => {
                self.snapshot.message.clone().unwrap_or_else(|| "Something went wrong.".into()).into()
            }
            _ => return None,
        })
    }

    pub fn control(&mut self, action: &str, value: Option<f64>, cx: &mut Context<Self>) {
        if let Err(e) = self.core.control(action, value) {
            self.complain(e);
        }
        cx.notify();
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.control("toggle", None, cx);
    }

    pub fn set_rate(&mut self, rate: f32, cx: &mut Context<Self>) {
        self.set(json!({ "rate": rate }), cx);
    }

    pub fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.set(json!({ "volume": volume }), cx);
    }

    /// Goes to a source time. The playhead moves at once, ahead of the report.
    pub fn seek_ms(&mut self, ms: f32, cx: &mut Context<Self>) {
        let total = self.snapshot.duration_ms.max(1) as f32;
        let ms = ms.clamp(0.0, total);
        self.control("seekFraction", Some((ms / total) as f64), cx);
        self.snapshot.position_ms = ms as u64;
        self.reported = Instant::now();
    }

    /// Goes to the start of a sentence, by its place in the document.
    pub fn seek_sentence(&mut self, sentence: usize, cx: &mut Context<Self>) {
        let Some(span) = self.speech.sentences.get(sentence).map(|s| s.spans.start) else { return };
        let Some((segment, ms)) = self.timeline.spans.get(span).map(|s| (s.segment, s.start_ms)) else { return };
        self.control("seekSegment", Some(segment as f64), cx);
        self.snapshot.position_ms = ms as u64;
        self.reported = Instant::now();
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if self.settings.volume > 0.0 {
            self.audible = self.settings.volume;
            self.set_volume(0.0, cx);
        } else {
            self.set_volume(self.audible.max(0.05), cx);
        }
    }

    /// Opens or closes the full-window listening view.
    pub fn listen(&mut self, open: bool, cx: &mut Context<Self>) {
        self.listening = open && self.active();
        cx.notify();
    }

    // ---- Settings ----

    /// Saves the given settings; names and values as in `settings.json`.
    pub fn set(&mut self, patch: Value, cx: &mut Context<Self>) {
        match self.core.update_settings(patch) {
            Ok(settings) => self.settings = settings,
            Err(e) => self.complain(e),
        }
        cx.notify();
    }

    /// The chosen voice, or the one the engine falls back to.
    pub fn voice(&self) -> Option<&VoiceInfo> {
        let chosen = self.settings.voice.as_deref();
        self.voices
            .iter()
            .find(|v| Some(v.id.as_str()) == chosen)
            .or_else(|| self.voices.iter().find(|v| v.model == "system" && v.recommended))
            .or(self.voices.first())
    }

    /// A voice's shape and colours. The default voice wears the brand's until
    /// a voice is chosen, like the rest of the window.
    pub fn look(&self, id: &str) -> Look {
        let is_default = self.settings.voice.is_none() && self.voice().is_some_and(|v| v.id == id);
        Look::of((!is_default).then_some(id))
    }

    pub fn voice_name(&self) -> SharedString {
        match self.voice() {
            Some(v) => format::voice_name(&v.name).to_string().into(),
            None => "Voice".into(),
        }
    }

    pub fn model_name(&self, id: &str) -> SharedString {
        self.models.iter().find(|m| m.id == id).map_or("System voices".into(), |m| m.name.clone().into())
    }

    /// Where the chosen voice runs, in a few words.
    pub fn runs_on(&self) -> SharedString {
        let system = self.voice().is_none_or(|v| v.model == "system");
        let gpu = self.settings.processor == speakit_app::Processor::Gpu
            && self.processor.as_ref().is_some_and(|p| p.gpu_available && p.fallback.is_none());
        match (system, gpu) {
            (true, _) => "Runs on the CPU, by the system".into(),
            (_, true) => "Runs on the GPU".into(),
            _ => "Runs on the CPU".into(),
        }
    }
}
