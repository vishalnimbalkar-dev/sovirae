//! The app's shared state and what an interface can ask of it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use serde::Serialize;
use serde_json::Value;
use speakit_core::{PlaybackSnapshot, SourceKind, SourceReference, SpeakRequest};
use speakit_tts::{Engine, Registry, VoiceInfo};

use crate::controller::{self, Command, Controller, DocumentView, Envelope, Host, Notice};
use crate::models::{self, ModelView};
use crate::settings::{round_rate, Processor, Settings, Store};
use crate::studio::{self, Feature, Project, ProjectSummary};
use crate::{bridge, platform, shortcuts, BridgeStatus, TestResult};

/// Folders the app keeps its files in.
#[derive(Debug, Clone)]
pub struct Dirs {
    /// Holds `settings.json`.
    pub config: PathBuf,
    /// Holds `models/` and `studio/`.
    pub data: PathBuf,
    /// Files shipped with the app; holds `ext/`.
    pub resources: Option<PathBuf>,
}

impl Dirs {
    /// The usual per-user folders for an app called `name`, the same ones
    /// Tauri uses. `SOVIRAE_DATA_NAME` replaces the name, so a development
    /// build can keep its files apart. `None` when the home folder is unknown.
    pub fn standard(name: &str) -> Option<Self> {
        let var = |v: &str| std::env::var_os(v).map(PathBuf::from).filter(|p| p.is_absolute());
        let name = std::env::var("SOVIRAE_DATA_NAME").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| name.into());
        let (config, data) = if cfg!(windows) {
            let roaming = var("APPDATA")?;
            (roaming.clone(), roaming)
        } else if cfg!(target_os = "macos") {
            let support = var("HOME")?.join("Library/Application Support");
            (support.clone(), support)
        } else {
            let under_home = |rel: &str| var("HOME").map(|h| h.join(rel));
            (
                var("XDG_CONFIG_HOME").or_else(|| under_home(".config"))?,
                var("XDG_DATA_HOME").or_else(|| under_home(".local/share"))?,
            )
        };
        Some(Self { config: config.join(&name), data: data.join(&name), resources: None })
    }
}

/// How this copy of the app shares the computer with others. The default is
/// the installed app; a development build running beside it needs its own
/// socket and must leave the browsers' registration alone.
#[derive(Debug, Clone)]
pub struct Options {
    /// Models folder, when not `models/` in the data folder.
    pub models: Option<PathBuf>,
    /// Bridge socket, when not the usual one. The native host uses it when
    /// started with `SOVIRAE_BRIDGE_SOCKET` set to the same path.
    pub socket: Option<PathBuf>,
    /// Register the native host with the user's browsers.
    pub register_browsers: bool,
    /// Offer "Read selected text" as a shortcut. It only explains itself until
    /// spec step 8, so the new interface leaves it out.
    pub read_selection: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { models: None, socket: None, register_browsers: true, read_selection: true }
    }
}

/// Something the interface shows has changed.
#[derive(Debug, Clone)]
pub enum AppEvent {
    Playback(PlaybackSnapshot),
    Notice(Notice),
    Document(Arc<DocumentView>),
    Envelope(Envelope),
    Settings(Box<Settings>),
    Model(Box<ModelView>),
    Bridge(Box<BridgeStatus>),
    Studio(Box<Project>),
}

/// A yes-or-no question for the user.
#[derive(Debug, Clone)]
pub struct Question {
    pub title: String,
    pub message: String,
    pub accept: String,
    pub decline: String,
    /// Saying yes needs care; show it as a warning.
    pub warning: bool,
}

/// What the app needs from its interface. Calls come from any thread, and
/// `event` may arrive while the app holds a lock: pass it on and return, and
/// do not call the [`App`] from inside it.
pub trait Shell: Send + Sync + 'static {
    fn event(&self, event: AppEvent);
    /// Shows the floating player without taking focus.
    fn show_player(&self);
    fn hide_player(&self);
    fn main_focused(&self) -> bool;
    /// Opens the main window, on `screen` if given.
    fn show_main(&self, screen: Option<&str>);
    /// A reading started or ended: register or release playback shortcuts.
    fn playback_active(&self, active: bool);
    /// Registers or removes the login item. An error keeps the old setting.
    fn set_start_at_login(&self, _on: bool) -> Result<(), String> {
        Ok(())
    }
    /// Settings were saved; apply those the interface owns.
    fn settings_changed(&self, old: &Settings, new: &Settings);
    /// Asks the user and waits. Never called on the main thread.
    fn confirm(&self, question: Question) -> bool;
    /// Asks where to save a WAV file and waits; `None` when cancelled.
    fn save_file(&self, suggested: &str) -> Option<PathBuf>;
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessorStatus {
    /// This build can run downloaded voices on the GPU.
    pub gpu_available: bool,
    /// Why the GPU was requested but the CPU is in use.
    pub fallback: Option<String>,
}

pub(crate) struct Core {
    pub dirs: Dirs,
    pub options: Options,
    pub shell: Arc<dyn Shell>,
    pub controller: Controller,
    pub engine: Arc<Registry>,
    pub models: models::ModelManager,
    pub settings: Mutex<Settings>,
    pub store: Store,
    pub snapshot: Mutex<PlaybackSnapshot>,
    pub document: Mutex<Option<Arc<DocumentView>>>,
    pub playback_active: AtomicBool,
    pub last_fired: shortcuts::LastFired,
    pub bridge: bridge::Bridge,
    pub studio: studio::Studio,
}

impl Core {
    pub fn models_dir(&self) -> PathBuf {
        models_dir(&self.dirs, &self.options)
    }

    pub fn socket_path(&self) -> Option<PathBuf> {
        self.options.socket.clone().or_else(speakit_protocol::socket_path)
    }

    pub fn notify(&self, notice: &Notice) {
        notify(&*self.shell, notice);
    }
}

fn models_dir(dirs: &Dirs, options: &Options) -> PathBuf {
    options.models.clone().unwrap_or_else(|| dirs.data.join("models"))
}

/// Notices go to every window; the player appears passively so shortcut
/// errors are visible even when no reading is active (spec §15).
fn notify(shell: &dyn Shell, notice: &Notice) {
    shell.event(AppEvent::Notice(notice.clone()));
    if !shell.main_focused() {
        shell.show_player();
    }
}

/// Passes the controller's callbacks on. `core` is weak because the core
/// owns the controller.
struct AppHost {
    core: Weak<Core>,
    shell: Arc<dyn Shell>,
}

impl Host for AppHost {
    fn snapshot(&self, snapshot: &PlaybackSnapshot) {
        let core = self.core.upgrade();
        if let Some(core) = &core {
            *core.snapshot.lock().unwrap() = snapshot.clone();
        }
        self.shell.event(AppEvent::Playback(snapshot.clone()));
        if let Some(core) = core {
            bridge::on_snapshot(&App(core), snapshot);
        }
    }

    fn notice(&self, notice: &Notice) {
        notify(&*self.shell, notice);
    }

    fn document(&self, document: &DocumentView) {
        let document = Arc::new(document.clone());
        if let Some(core) = self.core.upgrade() {
            *core.document.lock().unwrap() = Some(document.clone());
        }
        self.shell.event(AppEvent::Document(document));
    }

    fn envelope(&self, envelope: &Envelope) {
        self.shell.event(AppEvent::Envelope(envelope.clone()));
    }

    fn show_player(&self) {
        self.shell.show_player();
    }

    fn hide_player(&self) {
        self.shell.hide_player();
    }

    fn playback_active(&self, active: bool) {
        if let Some(core) = self.core.upgrade() {
            core.playback_active.store(active, Ordering::Release);
        }
        self.shell.playback_active(active);
    }
}

/// The running app. Clones share it.
#[derive(Clone)]
pub struct App(Arc<Core>);

impl App {
    /// Loads the settings, registers the voices, and starts the playback
    /// session. The Chrome bridge waits for [`App::start_bridge`].
    pub fn start(dirs: Dirs, shell: Arc<dyn Shell>) -> Self {
        Self::start_with(dirs, Options::default(), shell)
    }

    pub fn start_with(dirs: Dirs, options: Options, shell: Arc<dyn Shell>) -> Self {
        let store = Store::new(dirs.config.clone());
        let settings = store.load();
        let engine = Arc::new(Registry::new(speakit_tts::system_engine()));
        let installed = speakit_models::Store::new(models_dir(&dirs, &options));
        models::register_installed(&installed, &engine, settings.resource_profile, settings.processor);
        Self(Arc::new_cyclic(|core| {
            let controller = controller::spawn(
                engine.clone() as Arc<dyn Engine>,
                controller::Config {
                    match_language: settings.match_page_language,
                    rate: settings.rate,
                    volume: settings.volume,
                    voice: settings.voice.clone(),
                    profile: settings.resource_profile,
                    pronunciations: settings.pronunciations.clone(),
                },
                AppHost { core: core.clone(), shell: shell.clone() },
            );
            Core {
                dirs,
                options,
                shell,
                controller,
                engine,
                models: Default::default(),
                snapshot: Mutex::new(PlaybackSnapshot::idle(settings.rate, settings.volume)),
                settings: Mutex::new(settings),
                store,
                document: Mutex::new(None),
                playback_active: AtomicBool::new(false),
                last_fired: Default::default(),
                bridge: Default::default(),
                studio: Default::default(),
            }
        }))
    }

    pub(crate) fn core(&self) -> &Core {
        &self.0
    }

    /// Stops playback and the voices, and saves the settings.
    pub fn shutdown(&self) {
        self.0.controller.send(Command::Shutdown);
        self.save_settings();
    }

    // ---- Settings ----

    pub fn settings(&self) -> Settings {
        self.0.settings.lock().unwrap().clone()
    }

    /// Applies a partial settings object, persists it, and performs side effects.
    pub fn update_settings(&self, patch: Value) -> Result<Settings, String> {
        let core = self.core();
        let before = self.settings();
        let mut merged = serde_json::to_value(&before).map_err(|e| e.to_string())?;
        let (Value::Object(target), Value::Object(patch)) = (&mut merged, patch) else {
            return Err("settings patch must be an object".into());
        };
        for (k, v) in patch {
            // Shortcuts and pairings change only through their own commands.
            if k != "shortcuts" && k != "pairedExtensions" && target.contains_key(&k) {
                target.insert(k, v);
            }
        }
        let mut next: Settings = serde_json::from_value(merged).map_err(|e| e.to_string())?;
        next.rate = round_rate(next.rate);
        let next = next.sanitize();

        if next.start_at_login != before.start_at_login {
            if let Err(e) = core.shell.set_start_at_login(next.start_at_login) {
                return Err(format!("Start at login could not be changed: {e}"));
            }
        }
        *core.settings.lock().unwrap() = next.clone();
        core.store.save(&next);

        let c = &core.controller;
        if next.rate != before.rate {
            c.send(Command::SetRate(next.rate));
        }
        if next.volume != before.volume {
            c.send(Command::SetVolume(next.volume));
        }
        if next.match_page_language != before.match_page_language {
            c.send(Command::SetMatchLanguage(next.match_page_language));
        }
        if next.chrome_bridge != before.chrome_bridge {
            self.start_bridge();
        }
        if next.voice != before.voice {
            c.send(Command::SetVoice(next.voice.clone()));
        }
        if next.pronunciations != before.pronunciations {
            c.send(Command::SetPronunciations(next.pronunciations.clone()));
        }
        if next.resource_profile != before.resource_profile {
            c.send(Command::SetProfile(next.resource_profile));
            core.engine.set_threads(models::threads_for(next.resource_profile));
            core.engine.set_parallel(models::parallel_for(next.resource_profile));
            core.engine.set_below_normal(models::below_normal_for(next.resource_profile));
        }
        if next.processor != before.processor {
            core.engine.set_gpu(next.processor == Processor::Gpu);
        }
        core.shell.settings_changed(&before, &next);
        core.shell.event(AppEvent::Settings(Box::new(next.clone())));
        Ok(next)
    }

    /// Remembers where the player is; [`App::save_settings`] writes it.
    pub fn set_player_position(&self, position: Option<(f64, f64)>) {
        self.0.settings.lock().unwrap().player_position = position;
    }

    pub fn save_settings(&self) {
        self.0.store.save(&self.0.settings.lock().unwrap());
    }

    // ---- Playback ----

    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.0.snapshot.lock().unwrap().clone()
    }

    pub fn document(&self) -> Option<DocumentView> {
        self.0.document.lock().unwrap().as_deref().cloned()
    }

    /// A reading exists, so playback shortcuts are wanted.
    pub fn playback_active(&self) -> bool {
        self.0.playback_active.load(Ordering::Acquire)
    }

    pub fn speak_text(&self, text: String, truncate: bool) {
        self.0.controller.send(Command::Speak {
            request: SpeakRequest {
                text,
                source: SourceReference { kind: SourceKind::Manual, display_name: Some("Read screen".into()) },
                language_hint: None,
            },
            truncate,
            reply: None,
        });
    }

    /// `play`, `pause`, `toggle`, `stop`, `skip` (ms), `seekSegment`,
    /// `seekFraction`, `rate`, or `volume`.
    pub fn control(&self, action: &str, value: Option<f64>) -> Result<(), String> {
        let c = &self.0.controller;
        let value = value.filter(|v| v.is_finite());
        match action {
            "play" => c.send(Command::Play),
            "pause" => c.send(Command::Pause),
            "toggle" => c.send(Command::TogglePause),
            "stop" => c.send(Command::Stop),
            "skip" => {
                let delta_ms = value.unwrap_or(10_000.0) as i64;
                let snap = self.0.settings.lock().unwrap().sentence_snap;
                c.send(Command::Skip { delta_ms: delta_ms.clamp(-600_000, 600_000), snap });
            }
            "seekSegment" => {
                let i = value.filter(|v| *v >= 0.0).ok_or("invalid segment")?;
                c.send(Command::SeekSegment(i as usize));
            }
            "seekFraction" => c.send(Command::SeekFraction(value.ok_or("invalid position")?)),
            "rate" => {
                let r = value.ok_or("invalid rate")?;
                self.update_settings(serde_json::json!({ "rate": r }))?;
            }
            "volume" => {
                let v = value.ok_or("invalid volume")?;
                self.update_settings(serde_json::json!({ "volume": v }))?;
            }
            _ => return Err(format!("unknown action {action}")),
        }
        Ok(())
    }

    // ---- Voices and models ----

    /// ID of the operating system's voice engine.
    pub fn system_engine(&self) -> &'static str {
        self.0.engine.system_id()
    }

    /// Blocks while the system's voices are listed.
    pub fn voices(&self) -> Result<Vec<VoiceInfo>, String> {
        self.0.engine.voices().map_err(|e| e.to_string())
    }

    pub fn preview_voice(&self, voice: String) {
        self.0.controller.send(Command::Preview(voice));
    }

    pub fn processor_status(&self) -> ProcessorStatus {
        ProcessorStatus {
            gpu_available: speakit_tts::kokoro::GPU_AVAILABLE,
            fallback: self.0.engine.gpu_fallback(),
        }
    }

    /// Blocks while the models folder is read.
    pub fn models(&self) -> Vec<ModelView> {
        models::list(self)
    }

    /// Starts a download after the user chose it; one download at a time.
    pub fn download_model(&self, model: &str, artifact: &str) -> Result<(), String> {
        models::download(self, model, artifact)
    }

    pub fn cancel_download(&self, model: &str) {
        models::cancel(self, model);
    }

    /// Deletes a downloaded model. If one of its voices is selected, readings
    /// fall back to the system voice; a reading in progress is stopped first.
    pub fn remove_model(&self, model: &str) -> Result<(), String> {
        models::remove(self, model)
    }

    // ---- Studio ----

    pub fn studio_list(&self) -> Vec<ProjectSummary> {
        studio::list(self)
    }

    pub fn studio_create(&self, name: &str) -> Result<Project, String> {
        studio::create(self, name)
    }

    pub fn studio_get(&self, id: &str) -> Result<Project, String> {
        studio::get(self, id)
    }

    pub fn studio_rename(&self, id: &str, name: &str) -> Result<Project, String> {
        studio::rename(self, id, name)
    }

    pub fn studio_delete(&self, id: &str) -> Result<(), String> {
        studio::delete(self, id)
    }

    /// Saves the script into the current iteration, or as a new one.
    pub fn studio_save_script(&self, id: &str, text: String, new_version: bool) -> Result<Project, String> {
        studio::save_script(self, id, text, new_version)
    }

    pub fn studio_select_version(&self, id: &str, version: u32) -> Result<Project, String> {
        studio::select_version(self, id, version)
    }

    pub fn studio_delete_version(&self, id: &str, version: u32) -> Result<Project, String> {
        studio::delete_version(self, id, version)
    }

    pub fn studio_set_voice(&self, id: &str, voice: &str) -> Result<Project, String> {
        studio::set_voice(self, id, voice.into())
    }

    /// Markers available for scripts read by `voice`.
    pub fn studio_features(&self, voice: Option<&str>) -> Vec<Feature> {
        studio::features(self, voice)
    }

    /// Starts generating: `preview` (the first part), `rest` (after accepting
    /// it), or `all` (everything again).
    pub fn studio_generate(&self, id: &str, scope: &str) -> Result<Project, String> {
        studio::generate(self, id, scope)
    }

    pub fn studio_cancel(&self, id: &str) {
        studio::cancel(self, id);
    }

    /// One generated paragraph as a WAV file.
    pub fn studio_audio(&self, id: &str, paragraph: usize) -> Result<Vec<u8>, String> {
        studio::audio(self, id, paragraph)
    }

    /// Saves the first part (`preview`) or the whole project as one WAV file.
    /// Blocks on [`Shell::save_file`]; `None` when the user cancelled.
    pub fn studio_export(&self, id: &str, scope: &str) -> Result<Option<String>, String> {
        studio::export(self, id, scope)
    }

    // ---- Chrome bridge ----

    /// Starts or stops the bridge to match the setting, in the background.
    pub fn start_bridge(&self) {
        let app = self.clone();
        std::thread::spawn(move || bridge::apply_enabled(&app));
    }

    pub fn bridge_status(&self) -> BridgeStatus {
        bridge::status(self)
    }

    /// Runs the path Chrome uses; blocks for up to seven seconds.
    pub fn bridge_test(&self) -> TestResult {
        bridge::test_connection(self)
    }

    pub fn bridge_revoke(&self, id: &str) {
        bridge::revoke(self, id);
    }

    pub fn bridge_allow_again(&self, id: &str) {
        bridge::forget_decline(self, id);
    }

    /// The folder to load as an unpacked extension.
    pub fn extension_folder(&self) -> Option<PathBuf> {
        bridge::extension_folder(self)
    }

    /// Shows the unpacked extension folder in the file manager for "Load unpacked".
    pub fn open_extension_folder(&self) -> Result<(), String> {
        let folder = self.extension_folder().ok_or("The extension folder is missing from this build.")?;
        platform::open_folder(&folder).map_err(|e| e.to_string())
    }
}

/// Friendly name for a stored voice ID, e.g. `kokoro:af_heart` → `Heart`.
pub fn voice_display(id: &str) -> String {
    match id.split_once(':') {
        Some((_, v)) => {
            let name = v.split_once('_').map_or(v, |(_, n)| n);
            let mut c = name.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
        None => id.split(" (").next().unwrap_or(id).to_string(),
    }
}
