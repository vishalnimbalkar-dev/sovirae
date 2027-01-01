//! Narrow UI → Rust commands. The UI never owns playback state; the work is
//! done in `speakit-app`.

use serde::Serialize;
use serde_json::Value;
use speakit_app::shortcuts::require_modifier;
use speakit_app::{
    App, BridgeStatus, DocumentView, Feature, ModelView, PlaybackSnapshot, ProcessorStatus, Project, ProjectSummary,
    Settings, ShortcutStatus, TestResult, VoiceInfo,
};
use tauri::{AppHandle, Manager, State};

use crate::shortcuts;
use crate::AppState;

/// Runs work that blocks away from the threads that serve the UI.
async fn blocking<T: Send + 'static>(app: &AppHandle, work: impl FnOnce(App) -> T + Send + 'static) -> Result<T, String> {
    let app = app.state::<AppState>().app.clone();
    tauri::async_runtime::spawn_blocking(move || work(app)).await.map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitialState {
    settings: Settings,
    snapshot: PlaybackSnapshot,
    platform: &'static str,
    engine: &'static str,
}

#[tauri::command]
pub fn get_state(state: State<'_, AppState>) -> InitialState {
    InitialState {
        settings: state.app.settings(),
        snapshot: state.app.snapshot(),
        platform: std::env::consts::OS,
        engine: state.app.system_engine(),
    }
}

#[tauri::command]
pub fn processor_status(state: State<'_, AppState>) -> ProcessorStatus {
    state.app.processor_status()
}

#[tauri::command]
pub fn speak_text(state: State<'_, AppState>, text: String, truncate: Option<bool>) {
    state.app.speak_text(text, truncate.unwrap_or(false));
}

#[tauri::command]
pub fn speak_clipboard(state: State<'_, AppState>, truncate: Option<bool>) {
    state.app.speak_clipboard(truncate.unwrap_or(false));
}

/// Paste button on the Read screen: reads the clipboard only when clicked.
#[tauri::command]
pub async fn read_clipboard_text() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(speakit_app::read_clipboard_text).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn control(state: State<'_, AppState>, action: String, value: Option<f64>) -> Result<(), String> {
    state.app.control(&action, value)
}

#[tauri::command]
pub async fn list_voices(app: AppHandle) -> Result<Vec<VoiceInfo>, String> {
    blocking(&app, |app| app.voices()).await?
}

#[tauri::command]
pub fn preview_voice(state: State<'_, AppState>, voice: String) {
    state.app.preview_voice(voice);
}

#[tauri::command]
pub fn get_document(state: State<'_, AppState>) -> Option<DocumentView> {
    state.app.document()
}

/// Applies a partial settings object, persists it, and performs side effects.
#[tauri::command]
pub fn update_settings(state: State<'_, AppState>, patch: Value) -> Result<Settings, String> {
    state.app.update_settings(patch)
}

#[tauri::command]
pub async fn get_shortcuts(app: AppHandle) -> Vec<ShortcutStatus> {
    shortcuts::status(&app)
}

#[tauri::command]
pub async fn set_shortcut(app: AppHandle, action: String, binding: Option<String>) -> Result<Vec<ShortcutStatus>, String> {
    if let Some(b) = &binding {
        require_modifier(b)?;
        shortcuts::parse(b)?;
    }
    app.state::<AppState>().app.set_shortcut(&action, binding)?;
    let a = app.clone();
    tauri::async_runtime::spawn_blocking(move || shortcuts::apply(&a)).await.map_err(|e| e.to_string())?;
    Ok(shortcuts::status(&app))
}

/// Temporarily releases all global shortcuts while the recorder listens.
#[tauri::command]
pub async fn suspend_shortcuts(app: AppHandle, suspended: bool) -> Result<(), String> {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let a = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if suspended {
            let _ = a.global_shortcut().unregister_all();
            a.state::<AppState>().shortcuts.forget_all();
        } else {
            shortcuts::apply(&a);
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn player_expand(app: AppHandle, state: State<'_, AppState>, expanded: bool) {
    if let Some(w) = app.get_webview_window("player") {
        let collapsed = state.app.settings().player_height();
        let (width, height) = if expanded { (620.0, 500.0) } else { (520.0, collapsed) };
        let _ = w.set_resizable(expanded);
        let _ = w.set_size(tauri::LogicalSize::new(width, height));
        crate::platform::set_player_keyable(&w, expanded);
        crate::clamp_player(&app, &w);
    }
}

/// Hides the player when it only showed a notice and no reading exists.
#[tauri::command]
pub fn dismiss_player(app: AppHandle, state: State<'_, AppState>) {
    if state.app.snapshot().session_id == 0 {
        crate::hide_player(&app);
    }
}

#[tauri::command]
pub fn open_main(app: AppHandle, screen: Option<String>) {
    crate::show_main(&app, screen.as_deref());
}

#[tauri::command]
pub fn exit_app(app: AppHandle) {
    crate::exit(&app);
}

// ---- Models ----

#[tauri::command]
pub async fn list_models(app: AppHandle) -> Vec<ModelView> {
    blocking(&app, |app| app.models()).await.unwrap_or_default()
}

#[tauri::command]
pub fn download_model(state: State<'_, AppState>, model: String, artifact: String) -> Result<(), String> {
    state.app.download_model(&model, &artifact)
}

#[tauri::command]
pub fn cancel_download(state: State<'_, AppState>, model: String) {
    state.app.cancel_download(&model);
}

#[tauri::command]
pub fn remove_model(state: State<'_, AppState>, model: String) -> Result<(), String> {
    state.app.remove_model(&model)
}

// ---- Chrome bridge ----

#[tauri::command]
pub async fn bridge_status(app: AppHandle) -> BridgeStatus {
    app.state::<AppState>().app.bridge_status()
}

#[tauri::command]
pub async fn bridge_test(app: AppHandle) -> Result<TestResult, String> {
    blocking(&app, |app| app.bridge_test()).await
}

#[tauri::command]
pub fn bridge_revoke(state: State<'_, AppState>, id: String) {
    state.app.bridge_revoke(&id);
}

#[tauri::command]
pub fn bridge_allow_again(state: State<'_, AppState>, id: String) {
    state.app.bridge_allow_again(&id);
}

/// Shows the unpacked extension folder in Finder or Explorer for "Load unpacked".
#[tauri::command]
pub fn open_extension_folder(state: State<'_, AppState>) -> Result<(), String> {
    state.app.open_extension_folder()
}

/// Uncaught UI errors land in the app log so a blank window can be
/// diagnosed after the fact (spec §14).
#[tauri::command]
pub fn report_ui_error(message: String) {
    log::error!("ui: {message}");
}

// ---- Studio ----

#[tauri::command]
pub fn studio_list(state: State<'_, AppState>) -> Vec<ProjectSummary> {
    state.app.studio_list()
}

#[tauri::command]
pub fn studio_create(state: State<'_, AppState>, name: String) -> Result<Project, String> {
    state.app.studio_create(&name)
}

#[tauri::command]
pub fn studio_get(state: State<'_, AppState>, id: String) -> Result<Project, String> {
    state.app.studio_get(&id)
}

#[tauri::command]
pub fn studio_rename(state: State<'_, AppState>, id: String, name: String) -> Result<Project, String> {
    state.app.studio_rename(&id, &name)
}

#[tauri::command]
pub fn studio_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.app.studio_delete(&id)
}

#[tauri::command]
pub fn studio_save_script(state: State<'_, AppState>, id: String, text: String, new_version: bool) -> Result<Project, String> {
    state.app.studio_save_script(&id, text, new_version)
}

#[tauri::command]
pub fn studio_select_version(state: State<'_, AppState>, id: String, version: u32) -> Result<Project, String> {
    state.app.studio_select_version(&id, version)
}

#[tauri::command]
pub fn studio_delete_version(state: State<'_, AppState>, id: String, version: u32) -> Result<Project, String> {
    state.app.studio_delete_version(&id, version)
}

#[tauri::command]
pub fn studio_set_voice(state: State<'_, AppState>, id: String, voice: String) -> Result<Project, String> {
    state.app.studio_set_voice(&id, &voice)
}

#[tauri::command]
pub fn studio_features(state: State<'_, AppState>, voice: Option<String>) -> Vec<Feature> {
    state.app.studio_features(voice.as_deref())
}

#[tauri::command]
pub fn studio_generate(state: State<'_, AppState>, id: String, scope: String) -> Result<Project, String> {
    state.app.studio_generate(&id, &scope)
}

#[tauri::command]
pub fn studio_cancel(state: State<'_, AppState>, id: String) {
    state.app.studio_cancel(&id);
}

/// One generated paragraph as a WAV file, for the in-app player.
#[tauri::command]
pub async fn studio_audio(app: AppHandle, id: String, paragraph: usize) -> Result<tauri::ipc::Response, String> {
    blocking(&app, move |app| app.studio_audio(&id, paragraph)).await?.map(tauri::ipc::Response::new)
}

/// Saves the first part or the whole project as one WAV file; returns the
/// path, or `None` when the user cancelled the dialog.
#[tauri::command]
pub async fn studio_export(app: AppHandle, id: String, scope: String) -> Result<Option<String>, String> {
    blocking(&app, move |app| app.studio_export(&id, &scope)).await?
}
