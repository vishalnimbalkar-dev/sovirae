//! Menu-bar/tray menu (spec §11.4). It never reads the clipboard on a timer.

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use std::sync::OnceLock;

use tauri::{AppHandle, Manager};

use crate::AppState;

const TRAY_ID: &str = "speakit";

static PAUSE_ITEM: OnceLock<CheckMenuItem<tauri::Wry>> = OnceLock::new();

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let paused = app.state::<AppState>().app.settings().hotkeys_paused;
    let pause_item = CheckMenuItem::with_id(app, "pause_hotkeys", "Pause shortcuts", true, paused, None::<&str>)?;
    let _ = PAUSE_ITEM.set(pause_item.clone());
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open Sovirae", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "speak_clipboard", "Speak clipboard", true, None::<&str>)?,
            &MenuItem::with_id(app, "toggle", "Play/Pause", true, None::<&str>)?,
            &MenuItem::with_id(app, "stop", "Stop", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &pause_item,
            &MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "exit", "Quit Sovirae", true, None::<&str>)?,
        ],
    )?;

    // macOS recolors a template icon to suit the menu bar. Linux panels show
    // the image as drawn, and GNOME's top bar is dark in light and dark mode
    // alike, so a black glyph is invisible there: Linux gets a white one.
    #[cfg(target_os = "linux")]
    let icon = Image::from_bytes(include_bytes!("../icons/tray-light@2x.png"))?;
    #[cfg(not(target_os = "linux"))]
    let icon = Image::from_bytes(include_bytes!("../icons/tray@2x.png"))?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .icon_as_template(true)
        .tooltip("Sovirae")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| {
            let state = app.state::<AppState>();
            match event.id.as_ref() {
                "open" => crate::show_main(app, None),
                "settings" => crate::show_main(app, Some("settings")),
                "speak_clipboard" => state.app.speak_clipboard(false),
                "toggle" => control(&state, "toggle"),
                "stop" => control(&state, "stop"),
                "pause_hotkeys" => {
                    let paused = !state.app.settings().hotkeys_paused;
                    let _ = state.app.update_settings(serde_json::json!({ "hotkeysPaused": paused }));
                }
                "exit" => crate::exit(app),
                _ => {}
            }
        })
        .build(app)?;
    Ok(())
}

fn control(state: &AppState, action: &str) {
    let _ = state.app.control(action, None);
}

/// Keeps the Pause hotkeys check mark in sync with settings.
pub fn sync(app: &AppHandle) {
    let paused = app.state::<AppState>().app.settings().hotkeys_paused;
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(if paused { "Sovirae: shortcuts paused" } else { "Sovirae" }));
    }
    if let Some(item) = PAUSE_ITEM.get() {
        let _ = item.set_checked(paused);
    }
}
