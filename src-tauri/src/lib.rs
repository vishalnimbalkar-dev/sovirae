//! SpeakIt desktop shell: Tauri startup, windows, tray, and the bridge
//! between `speakit-app` and the React UI.

mod commands;
mod platform;
mod shortcuts;
mod tray;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use speakit_app::{App, AppEvent, Dirs, Question, Settings, Shell};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, Runtime, WebviewWindow, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub struct AppState {
    pub app: App,
    pub shortcuts: shortcuts::ShortcutManager,
    /// The main window waits for its page to finish loading before it is
    /// shown, so a launch never presents a blank window.
    pub show_pending: AtomicBool,
}

struct TauriShell {
    app: AppHandle,
}

impl Shell for TauriShell {
    fn event(&self, event: AppEvent) {
        let app = &self.app;
        let _ = match event {
            AppEvent::Playback(snapshot) => app.emit("playback", snapshot),
            AppEvent::Notice(notice) => app.emit("notice", notice),
            AppEvent::Document(document) => app.emit("document", &*document),
            AppEvent::Envelope(envelope) => app.emit_to("player", "envelope", envelope),
            AppEvent::Settings(settings) => app.emit("settings", settings),
            AppEvent::Model(model) => app.emit("model", model),
            AppEvent::Bridge(status) => app.emit("bridge", status),
            AppEvent::Studio(project) => app.emit("studio", project),
        };
    }

    fn show_player(&self) {
        show_player(&self.app);
    }

    fn hide_player(&self) {
        hide_player(&self.app);
    }

    fn main_focused(&self) -> bool {
        self.app.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false)
    }

    fn show_main(&self, screen: Option<&str>) {
        show_main(&self.app, screen);
    }

    fn playback_active(&self, _active: bool) {
        shortcuts::apply(&self.app);
    }

    fn set_start_at_login(&self, on: bool) -> Result<(), String> {
        use tauri_plugin_autostart::ManagerExt;
        let al = self.app.autolaunch();
        if !on {
            al.disable().map_err(|e| e.to_string())
        } else if login_item_allowed() {
            al.enable().map_err(|e| e.to_string())
        } else {
            // Saved only; the installed app registers itself when it starts.
            log::info!("start at login saved; this build is not registered as the login item");
            Ok(())
        }
    }

    fn settings_changed(&self, old: &Settings, new: &Settings) {
        if new.hotkeys_paused != old.hotkeys_paused {
            let a = self.app.clone();
            std::thread::spawn(move || shortcuts::apply(&a));
            tray::sync(&self.app);
        }
        if new.player_topmost != old.player_topmost {
            if let Some(w) = self.app.get_webview_window("player") {
                let _ = w.set_always_on_top(new.player_topmost);
            }
        }
    }

    fn confirm(&self, question: Question) -> bool {
        self.app
            .dialog()
            .message(question.message)
            .title(question.title)
            .kind(if question.warning { MessageDialogKind::Warning } else { MessageDialogKind::Info })
            .buttons(MessageDialogButtons::OkCancelCustom(question.accept, question.decline))
            .blocking_show()
    }

    fn save_file(&self, suggested: &str) -> Option<PathBuf> {
        self.app
            .dialog()
            .file()
            .set_title("Save audio")
            .add_filter("WAV audio", &["wav"])
            .set_file_name(suggested)
            .blocking_save_file()?
            .into_path()
            .ok()
    }
}

pub(crate) fn show_player<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("player") {
        if !w.is_visible().unwrap_or(false) {
            clamp_player(app, &w);
        }
        platform::show_passive(&w);
    }
}

pub(crate) fn hide_player<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("player") {
        let _ = w.hide();
        let _ = app.emit("player-collapse", ());
        let height = app.try_state::<AppState>().map_or(112.0, |s| s.app.settings().player_height());
        let _ = w.set_size(tauri::LogicalSize::new(520.0, height));
        platform::set_player_keyable(&w, false);
    }
    if let Some(state) = app.try_state::<AppState>() {
        state.app.save_settings();
    }
}

/// Restores the remembered position, or bottom-centre of the primary
/// display, clamped to a display that still exists (spec §10.2).
pub(crate) fn clamp_player<R: Runtime>(app: &AppHandle<R>, w: &WebviewWindow<R>) {
    let Some(state) = app.try_state::<AppState>() else { return };
    let saved = state.app.settings().player_position;
    let monitors = w.available_monitors().unwrap_or_default();
    let size = w.outer_size().unwrap_or_default();
    let fits = |x: i32, y: i32| {
        monitors.iter().any(|m| {
            let (p, s) = (m.position(), m.size());
            x >= p.x && y >= p.y && x + 40 <= p.x + s.width as i32 && y + 40 <= p.y + s.height as i32
        })
    };
    if let Some((x, y)) = saved {
        let (x, y) = (x as i32, y as i32);
        if fits(x, y) {
            let _ = w.set_position(PhysicalPosition::new(x, y));
            return;
        }
    }
    if let Ok(Some(m)) = w.primary_monitor() {
        let area = m.work_area();
        let x = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
        let bottom_gap = (96.0 * m.scale_factor()) as i32;
        let y = area.position.y + area.size.height as i32 - size.height as i32 - bottom_gap;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
}

/// Whether this executable may be registered to start at login. Only an
/// installed release build qualifies: a development build loads its page
/// from the Vite dev server, which is not running after a restart (a blank
/// window), and a copy run from a disk image or a translocated path goes away.
pub(crate) fn login_item_allowed() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = exe.to_string_lossy();
    !(exe.starts_with("/Volumes/") || exe.contains("/AppTranslocation/"))
}

/// The login item stores the path of whichever build enabled it. Rewriting
/// it on each launch of an installed build keeps it pointing at that build.
fn sync_login_item<R: Runtime>(app: &AppHandle<R>) {
    use tauri_plugin_autostart::ManagerExt;
    if let Err(e) = app.autolaunch().enable() {
        log::warn!("start at login could not be refreshed: {e}");
    }
}

pub(crate) fn show_main<R: Runtime>(app: &AppHandle<R>, screen: Option<&str>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        if let Err(e) = w.show() {
            log::error!("main: show failed: {e}");
        }
        let _ = w.set_focus();
    }
    if let Some(screen) = screen {
        let _ = app.emit_to("main", "navigate", screen);
    }
}

pub(crate) fn exit<R: Runtime>(app: &AppHandle<R>) {
    if let Some(state) = app.try_state::<AppState>() {
        state.app.shutdown();
    }
    app.exit(0);
}

pub fn run() {
    let builder = tauri::Builder::default()
        // Single-instance must be registered first; a second launch focuses
        // the running app instead of starting another process.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, None)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(shortcuts::plugin())
        .plugin(tauri_plugin_dialog::init())
        // Diagnostics (spec §14): warnings and errors from the engines,
        // downloads, and the bridge go to the app's log directory
        // (Logs/com.sovirae.desktop on macOS, AppData\Local\...\logs on
        // Windows), capped so the file never grows unbounded.
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir { file_name: Some("sovirae".into()) }),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stderr),
                ])
                .level(log::LevelFilter::Info)
                .level_for("tao", log::LevelFilter::Warn)
                .level_for("wry", log::LevelFilter::Warn)
                .max_file_size(2 << 20)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
                .build(),
        )
        .setup(|app| {
            let handle = app.handle().clone();
            let dirs = Dirs {
                config: app.path().app_config_dir()?,
                data: app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from(".")),
                resources: app.path().resource_dir().ok(),
            };
            let core = App::start(dirs, Arc::new(TauriShell { app: handle.clone() }));
            let settings = core.settings();
            // `--background` comes from the Chrome host starting the app on demand.
            let start_hidden = (settings.start_minimized && std::env::args().any(|a| a == "--minimized"))
                || std::env::args().any(|a| a == "--background");
            let topmost = settings.player_topmost;
            if settings.start_at_login && login_item_allowed() {
                sync_login_item(&handle);
            }
            app.manage(AppState {
                app: core.clone(),
                shortcuts: Default::default(),
                show_pending: AtomicBool::new(!start_hidden),
            });

            log::info!("Sovirae {} started", app.package_info().version);
            tray::create(&handle)?;

            if let Some(player) = app.get_webview_window("player") {
                let _ = player.set_always_on_top(topmost);
            }
            // Shown from `on_page_load` below; if the page never reports a
            // finished load, the window still appears so the failure is seen.
            if !start_hidden {
                let h = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(2500));
                    if h.try_state::<AppState>().is_some_and(|s| s.show_pending.swap(false, Ordering::SeqCst)) {
                        log::warn!("main: page did not finish loading; showing anyway");
                        show_main(&h, None);
                    }
                });
            }
            // Registration round-trips through the main thread.
            let h = handle.clone();
            std::thread::spawn(move || shortcuts::apply(&h));
            core.start_bridge();
            Ok(())
        })
        // A window that never reports a finished load, or whose WebKit
        // content process died, is the cause of a blank window; both are
        // logged, and a dead content process is reloaded.
        .on_page_load(|webview, payload| match payload.event() {
            tauri::webview::PageLoadEvent::Started => log::info!("{}: loading {}", webview.label(), payload.url()),
            tauri::webview::PageLoadEvent::Finished => {
                log::info!("{}: loaded {}", webview.label(), payload.url());
                let pending = webview.label() == "main"
                    && webview
                        .try_state::<AppState>()
                        .is_some_and(|s| s.show_pending.swap(false, Ordering::SeqCst));
                if pending {
                    show_main(webview.app_handle(), None);
                }
            }
        });
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        log::warn!("{}: web content process terminated; reloading", webview.label());
        if let Err(e) = webview.reload() {
            log::error!("{}: reload failed: {e}", webview.label());
        }
    });
    builder
        .on_window_event(|window, event| match (window.label(), event) {
            ("main", WindowEvent::CloseRequested { api, .. }) => {
                let app = window.app_handle();
                let keep = app.state::<AppState>().app.settings().keep_running;
                if keep {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    exit(app);
                }
            }
            ("player", WindowEvent::Moved(pos)) => {
                let app = window.app_handle();
                if window.is_visible().unwrap_or(false) {
                    if let Some(state) = app.try_state::<AppState>() {
                        state.app.set_player_position(Some((pos.x as f64, pos.y as f64)));
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::speak_text,
            commands::speak_clipboard,
            commands::read_clipboard_text,
            commands::control,
            commands::list_voices,
            commands::preview_voice,
            commands::get_document,
            commands::update_settings,
            commands::processor_status,
            commands::get_shortcuts,
            commands::set_shortcut,
            commands::suspend_shortcuts,
            commands::player_expand,
            commands::dismiss_player,
            commands::open_main,
            commands::exit_app,
            commands::report_ui_error,
            commands::list_models,
            commands::download_model,
            commands::cancel_download,
            commands::remove_model,
            commands::bridge_status,
            commands::bridge_test,
            commands::bridge_revoke,
            commands::bridge_allow_again,
            commands::open_extension_folder,
            commands::studio_list,
            commands::studio_create,
            commands::studio_get,
            commands::studio_rename,
            commands::studio_delete,
            commands::studio_save_script,
            commands::studio_select_version,
            commands::studio_delete_version,
            commands::studio_set_voice,
            commands::studio_features,
            commands::studio_generate,
            commands::studio_cancel,
            commands::studio_audio,
            commands::studio_export,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Sovirae")
        .run(|app, event| match event {
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { has_visible_windows, .. } => {
                if !has_visible_windows {
                    show_main(app, None);
                }
            }
            RunEvent::ExitRequested { code: None, api, .. } => {
                // Closing windows leaves the tray running; only Exit quits.
                let keep = app.state::<AppState>().app.settings().keep_running;
                if keep {
                    api.prevent_exit();
                }
            }
            _ => {}
        });
}
