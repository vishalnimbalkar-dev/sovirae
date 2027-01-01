//! Voice models for the Voices screen (spec §4.2, §7.5): the built-in
//! system voices plus every downloadable model in the catalog.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use speakit_models::{Cancel, Family, Installed, ModelError, ModelSpec, Progress, Store};
use speakit_tts::espeak::Phonemizer;
use speakit_tts::kokoro::{KokoroConfig, KokoroEngine, KokoroVoice};
use speakit_tts::pocket::{PocketConfig, PocketEngine, PocketVoice};
use speakit_tts::{Engine, Registry};

use crate::settings::{Processor, ResourceProfile};
use crate::{App, AppEvent};

/// ID of the built-in system voice pseudo-model.
pub const SYSTEM_MODEL: &str = "system";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactView {
    pub id: String,
    pub label: String,
    pub description: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelView {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Built into the OS: nothing to download or delete.
    pub built_in: bool,
    /// Voice IDs of this model start with `<voicePrefix>:`; empty for system.
    pub voice_prefix: String,
    pub license: Option<String>,
    pub license_url: Option<String>,
    pub card_url: Option<String>,
    pub artifacts: Vec<ArtifactView>,
    pub voices_bytes: u64,
    pub voice_count: usize,
    /// Catalog voices not yet on disk for an installed model.
    pub voices_missing: usize,
    pub voices_missing_bytes: u64,
    pub installed_artifact: Option<String>,
    pub downloading: Option<String>,
    pub progress: Option<Progress>,
    /// Recent download speed in bytes per second, once it can be measured.
    pub bytes_per_second: Option<f64>,
    /// Estimated seconds left at the recent speed.
    pub seconds_left: Option<u64>,
    pub error: Option<String>,
    /// Requirements that are missing on this computer, e.g. `espeak-ng`.
    pub missing: Vec<String>,
}

struct Job {
    artifact: String,
    cancel: Cancel,
    progress: Option<Progress>,
    /// (time, bytes done) samples for a sliding-window speed.
    samples: VecDeque<(Instant, u64)>,
}

/// Averaging window for the displayed speed.
const SPEED_WINDOW: Duration = Duration::from_secs(4);

impl Job {
    fn record(&mut self, p: Progress) {
        let now = Instant::now();
        // A restart from zero (e.g. a new file after verification) or a
        // verify pass is not download throughput.
        if p.verifying || self.samples.back().is_some_and(|&(_, b)| p.done_bytes < b) {
            self.samples.clear();
        }
        if !p.verifying {
            self.samples.push_back((now, p.done_bytes));
        }
        while self.samples.len() > 2 && self.samples.front().is_some_and(|&(t, _)| now - t > SPEED_WINDOW) {
            self.samples.pop_front();
        }
        self.progress = Some(p);
    }

    fn speed(&self) -> Option<f64> {
        let (&(t0, b0), &(t1, b1)) = (self.samples.front()?, self.samples.back()?);
        let dt = (t1 - t0).as_secs_f64();
        (dt >= 0.75 && b1 > b0).then(|| (b1 - b0) as f64 / dt)
    }
}

#[derive(Default)]
pub struct ModelManager {
    /// One download at a time, keyed by model ID.
    job: Mutex<Option<(String, Job)>>,
    errors: Mutex<HashMap<String, String>>,
}

fn store(app: &App) -> Store {
    Store::new(app.core().models_dir())
}

/// The inference worker for a model family.
pub fn worker_bin(worker: &str) -> Option<PathBuf> {
    crate::platform::helper_bin(worker)
}

fn worker_for(family: Family) -> &'static str {
    match family {
        Family::Kokoro => "sovirae-kokoro-worker",
        Family::Pocket => "sovirae-pocket-worker",
        Family::Phonon => "sovirae-phonon-worker",
    }
}

fn cpu_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

/// Inference threads per worker for a profile (spec §8.2). Past about four
/// threads one worker stops getting faster, so Performance adds workers
/// (`parallel_for`) instead of threads.
pub fn threads_for(profile: ResourceProfile) -> usize {
    let p = cpu_threads();
    match profile {
        ResourceProfile::Eco => 2.min(p.saturating_sub(1)).max(1),
        ResourceProfile::Balanced => 4.min(p / 2).max(1),
        ResourceProfile::Performance => (p.saturating_sub(1) / parallel_for(profile)).clamp(1, 4),
    }
}

/// Eco and Balanced run workers below normal priority so foreground apps
/// stay responsive (spec §8.2); Performance competes as an equal.
pub fn below_normal_for(profile: ResourceProfile) -> bool {
    profile != ResourceProfile::Performance
}

/// Segments generated at once. Measured on a 12-thread i5-1334U with
/// Kokoro: 1 worker × 11 threads kept up with 0.64× speed, 3 × 3 with 1.02×.
pub fn parallel_for(profile: ResourceProfile) -> usize {
    match profile {
        ResourceProfile::Performance => (cpu_threads() / 4).clamp(1, 3),
        _ => 1,
    }
}

/// What this computer lacks to run a model family.
fn missing(model: &ModelSpec) -> Vec<String> {
    let mut out = Vec::new();
    if worker_bin(worker_for(model.family)).is_none() {
        out.push("voice engine".into());
    }
    if model.requires.iter().any(|r| r == "espeak-ng") && Phonemizer::find().is_none() {
        out.push("espeak-ng".into());
    }
    out
}

/// Builds the engine adapter for an installed model.
fn engine_for(model: &ModelSpec, installed: &Installed, profile: ResourceProfile, processor: Processor) -> Option<Arc<dyn Engine>> {
    match model.family {
        Family::Kokoro => {
            let voices = model
                .voices
                .iter()
                .map(|v| KokoroVoice {
                    id: v.id.clone(),
                    label: v.label.clone(),
                    language: v.language.clone(),
                    gender: v.gender.clone(),
                    g2p: v.g2p.clone(),
                    approximate_pronunciation: v.pronunciation.is_some(),
                    file: installed.voice_file(&v.id),
                })
                .collect();
            Some(Arc::new(KokoroEngine::new(KokoroConfig {
                model_id: model.id.clone(),
                model_name: model.name.clone(),
                voice_prefix: model.voice_prefix.clone(),
                model_file: installed.model_file.clone(),
                worker_bin: worker_bin(worker_for(model.family))?,
                voices,
                threads: threads_for(profile),
                parallel: parallel_for(profile),
                gpu: processor == Processor::Gpu,
                below_normal: below_normal_for(profile),
                model_rate: model.sample_rate,
            })))
        }
        Family::Pocket | Family::Phonon => {
            let voices = model
                .voices
                .iter()
                .map(|v| PocketVoice {
                    id: v.id.clone(),
                    label: v.label.clone(),
                    language: v.language.clone(),
                    gender: v.gender.clone(),
                    file: installed.voice_file(&v.id),
                })
                .collect();
            // Pocket TTS ships a tokenizer; Phonon a checkpoint config too.
            let support = |name: &str| model.files.iter().find(|f| f.path.ends_with(name)).map(|f| installed.support_file(f));
            let config = PocketConfig {
                model_id: model.id.clone(),
                model_name: model.name.clone(),
                voice_prefix: model.voice_prefix.clone(),
                model_file: installed.model_file.clone(),
                tokenizer_file: support("tokenizer.json")?,
                config_file: if model.family == Family::Phonon { Some(support("config.json")?) } else { None },
                worker_bin: worker_bin(worker_for(model.family))?,
                voices,
                threads: threads_for(profile),
                below_normal: below_normal_for(profile),
                options: model.options.clone(),
                model_rate: model.sample_rate,
            };
            Some(Arc::new(if model.family == Family::Phonon { PocketEngine::phonon(config) } else { PocketEngine::new(config) }))
        }
    }
}

/// Registers every installed model with the engine registry at startup.
pub(crate) fn register_installed(store: &Store, registry: &Registry, profile: ResourceProfile, processor: Processor) {
    for model in speakit_models::models() {
        if let Some(installed) = store.installed(model) {
            registry.set_model(&model.voice_prefix, engine_for(model, &installed, profile, processor));
        }
    }
}

fn system_view(app: &App) -> ModelView {
    let state = app.core();
    let voice_count = state
        .engine
        .voices()
        .map(|v| v.iter().filter(|v| v.model == SYSTEM_MODEL).count())
        .unwrap_or(0);
    let description = if cfg!(target_os = "macos") {
        "Built into macOS. No download needed.".to_string()
    } else if cfg!(windows) {
        "Built into Windows. No download needed.".to_string()
    } else if voice_count > 0 {
        "eSpeak NG, installed on this system. No download needed.".to_string()
    } else {
        "Needs eSpeak NG, which was not found. Install it (sudo apt install espeak-ng) and restart Sovirae.".to_string()
    };
    ModelView {
        id: SYSTEM_MODEL.into(),
        name: "System voices".into(),
        description,
        built_in: true,
        voice_prefix: String::new(),
        license: None,
        license_url: None,
        card_url: None,
        artifacts: Vec::new(),
        voices_bytes: 0,
        voice_count,
        voices_missing: 0,
        voices_missing_bytes: 0,
        installed_artifact: Some("built-in".into()),
        downloading: None,
        progress: None,
        bytes_per_second: None,
        seconds_left: None,
        error: None,
        missing: Vec::new(),
    }
}

fn model_view(app: &App, model: &ModelSpec) -> ModelView {
    let state = app.core();
    let store = store(app);
    let installed = store.installed(model);
    let missing_voices = store.missing_voices(model);
    let (downloading, progress, speed) = match state.models.job.lock().unwrap().as_ref() {
        Some((id, job)) if *id == model.id => (Some(job.artifact.clone()), job.progress, job.speed()),
        _ => (None, None, None),
    };
    let seconds_left = match (progress, speed) {
        (Some(p), Some(s)) if !p.verifying => Some((p.total_bytes.saturating_sub(p.done_bytes) as f64 / s).ceil() as u64),
        _ => None,
    };
    let error = state.models.errors.lock().unwrap().get(&model.id).cloned();
    ModelView {
        id: model.id.clone(),
        name: model.name.clone(),
        description: model.description.clone(),
        built_in: false,
        voice_prefix: model.voice_prefix.clone(),
        license: Some(model.license.clone()),
        license_url: Some(model.license_url.clone()),
        card_url: Some(model.card_url.clone()),
        artifacts: model
            .artifacts
            .iter()
            .map(|a| ArtifactView {
                id: a.id.clone(),
                label: a.label.clone(),
                description: a.description.clone(),
                bytes: a.file.bytes,
            })
            .collect(),
        voices_bytes: model.voices_bytes(),
        voice_count: model.voices.len(),
        voices_missing: missing_voices.len(),
        voices_missing_bytes: missing_voices.iter().map(|v| v.file.bytes).sum(),
        installed_artifact: installed.map(|i| i.marker.artifact_id),
        downloading,
        progress,
        bytes_per_second: speed,
        seconds_left,
        error,
        missing: missing(model),
    }
}

fn emit(app: &App, model: &ModelSpec) {
    app.core().shell.event(AppEvent::Model(Box::new(model_view(app, model))));
}

fn find(id: &str) -> Result<&'static ModelSpec, String> {
    speakit_models::find(id).ok_or_else(|| format!("unknown model {id}"))
}

pub(crate) fn list(app: &App) -> Vec<ModelView> {
    let mut all = vec![system_view(app)];
    all.extend(speakit_models::models().iter().map(|m| model_view(app, m)));
    all
}

/// Starts a download after the user chose it; one download at a time.
pub(crate) fn download(app: &App, model: &str, artifact: &str) -> Result<(), String> {
    let spec = find(model)?;
    if spec.artifact(artifact).is_none() {
        return Err("unknown model version".into());
    }
    let state = app.core();
    let cancel = {
        let mut job = state.models.job.lock().unwrap();
        if let Some((other, _)) = job.as_ref() {
            let name = speakit_models::find(other).map_or("another model", |m| m.name.as_str());
            return Err(format!("Wait for {name} to finish downloading."));
        }
        let cancel = Cancel::default();
        *job = Some((
            model.to_string(),
            Job { artifact: artifact.to_string(), cancel: cancel.clone(), progress: None, samples: VecDeque::new() },
        ));
        cancel
    };
    state.models.errors.lock().unwrap().remove(model);
    emit(app, spec);

    let app = app.clone();
    let artifact = artifact.to_string();
    std::thread::Builder::new()
        .name("model-download".into())
        .spawn(move || {
            let state = app.core();
            let mut last = Instant::now() - Duration::from_secs(1);
            let result = store(&app).install(spec, &artifact, &cancel, &mut |p| {
                if let Some((_, job)) = state.models.job.lock().unwrap().as_mut() {
                    job.record(p);
                }
                if last.elapsed() > Duration::from_millis(200) {
                    last = Instant::now();
                    emit(&app, spec);
                }
            });
            match result {
                Ok(installed) => {
                    let (profile, processor) = {
                        let s = state.settings.lock().unwrap();
                        (s.resource_profile, s.processor)
                    };
                    state.engine.set_model(&spec.voice_prefix, engine_for(spec, &installed, profile, processor));
                }
                Err(ModelError::Cancelled) => {}
                Err(e) => {
                    log::error!("{} download failed: {e}", spec.id);
                    state.models.errors.lock().unwrap().insert(spec.id.clone(), e.to_string());
                }
            }
            *state.models.job.lock().unwrap() = None;
            emit(&app, spec);
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn cancel(app: &App, model: &str) {
    if let Some((id, job)) = app.core().models.job.lock().unwrap().as_ref() {
        if *id == model {
            job.cancel.cancel();
        }
    }
}

/// Deletes a downloaded model. If one of its voices is selected, readings
/// fall back to the system voice; a reading in progress is stopped first.
pub(crate) fn remove(app: &App, model: &str) -> Result<(), String> {
    let spec = find(model)?;
    let state = app.core();
    if state.models.job.lock().unwrap().as_ref().is_some_and(|(id, _)| *id == model) {
        return Err("Cancel the download first.".into());
    }
    state.controller.send(crate::controller::Command::Stop);
    state.engine.set_model(&spec.voice_prefix, None);
    let prefix = format!("{}:", spec.voice_prefix);
    let uses_it = state.settings.lock().unwrap().voice.as_deref().is_some_and(|v| v.starts_with(&prefix));
    if uses_it {
        let _ = app.update_settings(serde_json::json!({ "voice": null }));
    }
    store(app).remove(spec).map_err(|e| e.to_string())?;
    state.models.errors.lock().unwrap().remove(model);
    emit(app, spec);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job { artifact: "a".into(), cancel: Cancel::default(), progress: None, samples: VecDeque::new() }
    }

    fn at(p: u64) -> Progress {
        Progress { done_bytes: p, total_bytes: 100_000_000, verifying: false }
    }

    #[test]
    fn measures_speed_over_a_sliding_window() {
        let mut j = job();
        let start = Instant::now();
        j.samples.push_back((start, 0));
        j.samples.push_back((start + Duration::from_secs(2), 20_000_000));
        let s = j.speed().unwrap();
        assert!((s - 10_000_000.0).abs() < 1.0, "{s}");
    }

    #[test]
    fn no_speed_until_enough_time_or_while_verifying() {
        let mut j = job();
        j.record(at(1_000));
        assert_eq!(j.speed(), None, "one sample is not a rate");
        j.record(Progress { done_bytes: 0, total_bytes: 1, verifying: true });
        assert!(j.samples.is_empty(), "verification resets the window");
    }
}
