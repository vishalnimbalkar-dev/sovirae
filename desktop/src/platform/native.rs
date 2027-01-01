//! macOS and Windows. GPUI's pop-up window is already above other windows.
//! On macOS it is also a non-activating panel; Windows needs `no_activate`.

use std::cell::RefCell;
use std::sync::Arc;

use gpui::{Bounds, Pixels, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions};
use speakit_app::{App, Settings, ShortcutStatus};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use super::{emit, hotkeys, login, Event, Grant, KeyOwner, KeySet};
use crate::shell::Sender;

struct Tray {
    icon: TrayIcon,
    pause: CheckMenuItem,
}

thread_local! {
    /// Dropping it removes the icon. Main thread only, as both systems require.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

pub fn prepare() {}

pub fn key_owner() -> KeyOwner {
    KeyOwner::Sovirae
}

pub fn start(core: &App, tx: Sender) {
    let settings = core.settings();
    if settings.start_at_login {
        login::refresh();
    }
    match tray(settings.hotkeys_paused, tx.clone()) {
        Ok(tray) => {
            TRAY.with_borrow_mut(|t| *t = Some(tray));
            log::info!("tray: ready");
        }
        Err(e) => log::warn!("tray: not available: {e}"),
    }
    hotkeys::start(core, tx);
}

pub fn apply_shortcuts(core: &App) {
    hotkeys::apply(core);
}

pub fn suspend_shortcuts(on: bool, core: &App) {
    hotkeys::suspend(on, core);
}

pub fn shortcut_status(core: &App) -> Vec<ShortcutStatus> {
    hotkeys::status(core)
}

/// Only desktops that own the keys are asked; see `KeyOwner`.
pub fn ask_desktop(_set: KeySet) {}

pub fn grant(_set: KeySet) -> Grant {
    Grant::default()
}

pub fn open_system_shortcuts() -> Result<(), String> {
    Err("Shortcuts are changed in Sovirae on this system.".into())
}

pub fn settings_changed(core: &App, old: &Settings, new: &Settings) {
    if old.hotkeys_paused != new.hotkeys_paused {
        TRAY.with_borrow(|t| {
            if let Some(t) = t {
                t.pause.set_checked(new.hotkeys_paused);
                let _ = t.icon.set_tooltip(Some(tooltip(new.hotkeys_paused)));
            }
        });
        hotkeys::apply(core);
    }
}

fn tooltip(paused: bool) -> &'static str {
    if paused { "Sovirae: shortcuts paused" } else { "Sovirae" }
}

fn tray(paused: bool, events: Sender) -> Result<Tray, Box<dyn std::error::Error>> {
    let menu = Menu::new();
    let item = |label: &str| MenuItem::new(label, true, None);
    let (open, speak, toggle, stop) =
        (item("Open Sovirae"), item("Speak clipboard"), item("Play/Pause"), item("Stop"));
    let pause = CheckMenuItem::new("Pause shortcuts", true, paused, None);
    let (settings, quit) = (item("Settings\u{2026}"), item("Quit Sovirae"));
    let line = PredefinedMenuItem::separator;
    menu.append_items(&[&open, &line(), &speak, &toggle, &stop, &line(), &pause, &settings, &line(), &quit])?;
    let actions = [
        (open.id().clone(), Event::Open(None)),
        (speak.id().clone(), Event::Action("speakClipboard")),
        (toggle.id().clone(), Event::Action("playPause")),
        (stop.id().clone(), Event::Action("stop")),
        (pause.id().clone(), Event::PauseShortcuts),
        (settings.id().clone(), Event::Open(Some("settings"))),
        (quit.id().clone(), Event::Quit),
    ];
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if let Some((_, event)) = actions.iter().find(|(id, _)| *id == e.id) {
            emit(&events, event.clone());
        }
    })));
    let img = image::load_from_memory(include_bytes!("../../assets/tray-template.png"))?.into_rgba8();
    let (width, height) = img.dimensions();
    let icon = Icon::from_rgba(img.into_raw(), width, height)?;
    let builder = TrayIconBuilder::new().with_tooltip(tooltip(paused)).with_menu(Box::new(menu));
    // A template image is recoloured to suit the menu bar.
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(icon);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(icon);
    Ok(Tray { icon: builder.build()?, pause })
}

/// The Mac's menu bar. The playback items work without a window, too.
#[cfg(target_os = "macos")]
pub fn set_menus(cx: &mut gpui::App) {
    use crate::app::open_main;
    use crate::main_window::{
        CloseWindow, GoRead, GoSettings, GoStudio, GoVoices, NewProject, PlayPause, Quit, SkipBack, SkipForward,
    };
    use crate::state::State;
    use gpui::{actions, Menu, MenuItem as Item, OsAction, SystemMenuType};
    use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

    actions!(sovirae_menu, [Hide, HideOthers, ShowAll, Minimize, Zoom, SpeakClipboard, Stop, OpenWindow]);

    fn run(action: &'static str, cx: &mut gpui::App) {
        State::get(cx).core.clone().shortcut_pressed(action);
    }
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &OpenWindow, cx| open_main(None, cx));
    cx.on_action(|_: &GoSettings, cx| open_main(Some("settings"), cx));
    cx.on_action(|_: &GoRead, cx| open_main(Some("read"), cx));
    cx.on_action(|_: &GoVoices, cx| open_main(Some("voices"), cx));
    cx.on_action(|_: &SpeakClipboard, cx| run("speakClipboard", cx));
    cx.on_action(|_: &PlayPause, cx| run("playPause", cx));
    cx.on_action(|_: &SkipBack, cx| run("skipBack", cx));
    cx.on_action(|_: &SkipForward, cx| run("skipForward", cx));
    cx.on_action(|_: &Stop, cx| run("stop", cx));
    fn front(cx: &mut gpui::App, f: impl FnOnce(&mut Window) + 'static) {
        if let Some(window) = cx.active_window() {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| f(window));
            });
        }
    }
    cx.on_action(|_: &Minimize, cx| front(cx, |w| w.minimize_window()));
    cx.on_action(|_: &Zoom, cx| front(cx, |w| w.zoom_window()));
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-h", Hide, None),
        gpui::KeyBinding::new("alt-cmd-h", HideOthers, None),
        gpui::KeyBinding::new("cmd-m", Minimize, None),
        gpui::KeyBinding::new("cmd-0", OpenWindow, None),
    ]);

    let menu = |name: &str, items: Vec<Item>| Menu { name: name.to_string().into(), items, disabled: false };
    cx.set_menus([
        menu("Sovirae", vec![
            Item::action("Settings\u{2026}", GoSettings),
            Item::separator(),
            Item::os_submenu("Services", SystemMenuType::Services),
            Item::separator(),
            Item::action("Hide Sovirae", Hide),
            Item::action("Hide Others", HideOthers),
            Item::action("Show All", ShowAll),
            Item::separator(),
            Item::action("Quit Sovirae", Quit),
        ]),
        menu("File", vec![
            Item::action("New Studio Project", NewProject),
            Item::action("Speak Clipboard", SpeakClipboard),
            Item::separator(),
            Item::action("Close Window", CloseWindow),
        ]),
        menu("Edit", vec![
            Item::os_action("Undo", Undo, OsAction::Undo),
            Item::os_action("Redo", Redo, OsAction::Redo),
            Item::separator(),
            Item::os_action("Cut", Cut, OsAction::Cut),
            Item::os_action("Copy", Copy, OsAction::Copy),
            Item::os_action("Paste", Paste, OsAction::Paste),
            Item::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        menu("Playback", vec![
            Item::action("Play/Pause", PlayPause),
            Item::action("Stop", Stop),
            Item::separator(),
            Item::action("Back 10 Seconds", SkipBack),
            Item::action("Forward 10 Seconds", SkipForward),
        ]),
        menu("Window", vec![
            Item::action("Minimize", Minimize),
            Item::action("Zoom", Zoom),
            Item::separator(),
            Item::action("Sovirae", OpenWindow),
            Item::action("Read", GoRead),
            Item::action("Voices", GoVoices),
            Item::action("Studio", GoStudio),
        ]),
    ]);
}

pub fn player_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

pub fn prepare_player(window: &Window, topmost: bool) {
    #[cfg(windows)]
    if let Err(e) = no_activate::apply(window, false) {
        log::error!("player window: {e}");
    }
    set_topmost(window, topmost);
}

/// GPUI opens the player above other windows; the setting can lower it.
pub fn set_topmost(window: &Window, topmost: bool) {
    if let Err(e) = level(window, topmost) {
        log::error!("player window: {e}");
    }
}

#[cfg(target_os = "macos")]
fn level(window: &Window, topmost: bool) -> Result<(), Box<dyn std::error::Error>> {
    use objc2_app_kit::{NSFloatingWindowLevel, NSNormalWindowLevel, NSView};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window)?.as_raw() else {
        return Err("not an AppKit window".into());
    };
    // SAFETY: the view of a live window, used on the main thread at once.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let window = view.window().ok_or("the view has no window")?;
    window.setLevel(if topmost { NSFloatingWindowLevel } else { NSNormalWindowLevel });
    Ok(())
}

#[cfg(windows)]
fn level(window: &Window, topmost: bool) -> Result<(), Box<dyn std::error::Error>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };

    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)?.as_raw() else {
        return Err("not a Win32 window".into());
    };
    let place = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
    // SAFETY: a live window of this thread.
    unsafe {
        SetWindowPos(HWND(handle.hwnd.get() as *mut _), Some(place), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE)?;
    }
    Ok(())
}

/// Lets the player take the keyboard while its text is open. Both systems
/// give it back by themselves when the user clicks another app.
pub fn set_keyable(window: &Window, keyable: bool, _topmost: bool) {
    #[cfg(windows)]
    if let Err(e) = no_activate::apply(window, keyable) {
        log::error!("player window: {e}");
    }
    if keyable {
        window.activate_window();
    }
}

pub fn player_origin(window: &Window) -> gpui::Point<Pixels> {
    window.bounds().origin
}

/// Moves and sizes the player; `false` if this system cannot.
pub fn place_player(window: &Window, to: Bounds<Pixels>) -> bool {
    match place(window, to) {
        Ok(()) => {
            // Both systems report the new size at once, while GPUI is busy
            // with this call and cannot take it.
            window.on_next_frame(|window, cx| window.bounds_changed(cx));
            true
        }
        Err(e) => {
            log::error!("player window: {e}");
            false
        }
    }
}

#[cfg(target_os = "macos")]
fn place(window: &Window, to: Bounds<Pixels>) -> Result<(), Box<dyn std::error::Error>> {
    use objc2_app_kit::NSView;
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window)?.as_raw() else {
        return Err("not an AppKit window".into());
    };
    let (x, y) = (f32::from(to.origin.x) as f64, f32::from(to.origin.y) as f64);
    let (w, h) = (f32::from(to.size.width) as f64, f32::from(to.size.height) as f64);
    // SAFETY: the view of a live window, used on the main thread at once.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let window = view.window().ok_or("the view has no window")?;
    // The Mac measures up from the bottom, across all screens; GPUI down from
    // the top of the screen the window is on.
    let screen = window.screen().ok_or("the window is on no screen")?.frame();
    let origin = NSPoint::new(screen.origin.x + x, screen.origin.y + screen.size.height - y - h);
    window.setFrame_display(NSRect::new(origin, NSSize::new(w, h)), true);
    Ok(())
}

#[cfg(windows)]
fn place(window: &Window, to: Bounds<Pixels>) -> Result<(), Box<dyn std::error::Error>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)?.as_raw() else {
        return Err("not a Win32 window".into());
    };
    let scale = window.scale_factor();
    let px = |v: Pixels| (f32::from(v) * scale).round() as i32;
    let (x, y, w, h) = (px(to.origin.x), px(to.origin.y), px(to.size.width), px(to.size.height));
    // SAFETY: a live window of this thread.
    unsafe { SetWindowPos(HWND(handle.hwnd.get() as *mut _), None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER)? };
    Ok(())
}

/// Keeps typing in the user's app when the player is clicked. GPUI answers
/// every click with "activate", so the answer is replaced for this window.
#[cfg(windows)]
mod no_activate {
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, MA_NOACTIVATE, WM_MOUSEACTIVATE, WS_EX_NOACTIVATE,
    };

    /// `keyable` lets clicks activate the window again.
    pub fn apply(window: &Window, keyable: bool) -> Result<(), Box<dyn std::error::Error>> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)?.as_raw() else {
            return Err("not a Win32 window".into());
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        // SAFETY: a live window of this thread; the callback keeps no data.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let bit = WS_EX_NOACTIVATE.0 as isize;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if keyable { style & !bit } else { style | bit });
            SetWindowSubclass(hwnd, Some(answer), 1, keyable as usize).ok()?;
        }
        Ok(())
    }

    unsafe extern "system" fn answer(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _id: usize, keyable: usize) -> LRESULT {
        if msg == WM_MOUSEACTIVATE && keyable == 0 {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        // SAFETY: forwards the message unchanged.
        unsafe { DefSubclassProc(hwnd, msg, w, l) }
    }
}
