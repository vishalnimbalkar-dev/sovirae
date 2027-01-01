//! Starts the app, keeps its windows, and handles messages for the main thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures::channel::mpsc;
use futures::StreamExt;
use gpui::prelude::*;
use gpui::{point, px, size, AnyWindowHandle, App, Bounds, Entity, Global, QuitMode, WindowBounds, WindowOptions};
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::{TitleBar, WindowExt as _};
use speakit_app::{Dirs, Options, Question};

use crate::icons::Assets;
use crate::main_window::MainWindow;
use crate::platform::{self, Event};
use crate::player::{self, Player};
use crate::shell::{Message, Ui};
use crate::state::{Screen, State};
use crate::theme;

/// The installed app's identity: its folders, socket, and login item.
const INSTALLED: &str = "com.sovirae.desktop";
/// A development build keeps its own, so it can run beside the installed one.
#[cfg(not(feature = "installed"))]
pub const IDENTITY: &str = "com.sovirae.next";
#[cfg(feature = "installed")]
pub const IDENTITY: &str = INSTALLED;

struct Windows {
    main: Option<(AnyWindowHandle, Entity<MainWindow>)>,
    /// Windows open asynchronously; a second request must not open another.
    main_opening: bool,
    player: Option<(AnyWindowHandle, Entity<Player>)>,
    /// The app logic asked for the floating player; it is on screen while
    /// the main window is not in front.
    player_wanted: bool,
    player_opening: bool,
    main_focused: Arc<AtomicBool>,
}

impl Global for Windows {}

pub fn run() {
    let Some(mut dirs) = Dirs::standard(IDENTITY) else {
        log::error!("the home folder is unknown");
        std::process::exit(1);
    };
    dirs.resources = platform::resources();
    let mut options = Options { read_selection: false, ..Default::default() };
    if IDENTITY != INSTALLED {
        options.register_browsers = false;
        options.socket = Some(dirs.data.join("bridge.sock"));
        options.models = Dirs::standard(INSTALLED).map(|d| d.data.join("models"));
    }
    // `--minimized` comes from the login item, `--background` from Chrome's helper.
    let flag = |f: &str| std::env::args().any(|a| a == f);
    let (at_login, background) = (flag("--minimized"), flag("--background"));

    let (tx, mut rx) = mpsc::unbounded::<Message>();
    if !platform::first_instance(&tx) {
        log::info!("Sovirae is already running");
        return;
    }
    let app = gpui_platform::application().with_assets(Assets).with_quit_mode(QuitMode::Explicit);
    app.on_reopen(|cx| open_main(None, cx));
    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        let main_focused = Arc::new(AtomicBool::new(false));
        let shell = Arc::new(Ui { messages: tx.clone(), main_focused: main_focused.clone() });
        let core = speakit_app::App::start_with(dirs, options, shell);
        let settings = core.settings();
        theme::apply(&settings.theme, settings.voice.as_deref(), cx);
        State::init(core.clone(), cx);
        cx.set_global(Windows { main: None, main_opening: false, player: None, player_wanted: false, player_opening: false, main_focused });
        crate::main_window::bind_keys(cx);
        platform::set_menus(cx);
        log::info!("Sovirae {} started", env!("CARGO_PKG_VERSION"));
        core.start_bridge();
        platform::start(&core, tx);
        cx.spawn(async move |cx| {
            while let Some(message) = rx.next().await {
                cx.update(|cx| handle(message, cx));
            }
        })
        .detach();
        cx.on_app_quit(move |_| {
            core.shutdown();
            async {}
        })
        .detach();
        // For the test bench: read this text, or the file after `@`, at once.
        #[cfg(debug_assertions)]
        if let Ok(text) = std::env::var("SOVIRAE_SAY") {
            let file = text.strip_prefix('@').and_then(|path| std::fs::read_to_string(path).ok());
            State::get(cx).core.speak_text(file.unwrap_or(text), false);
        }
        if !(background || at_login && settings.start_minimized) {
            // Not raised: the desktop's question about shortcuts may be in front.
            open_main_window(None, false, cx);
        }
    });
}

fn handle(message: Message, cx: &mut App) {
    match message {
        Message::App(event) => State::act(cx, |s, cx| s.receive(event, cx)),
        Message::Platform(event) => match event {
            Event::Open(screen) => open_main(screen, cx),
            Event::Action(action) => State::get(cx).core.clone().shortcut_pressed(action),
            Event::PauseShortcuts => State::act(cx, |s, cx| {
                let paused = !s.settings.hotkeys_paused;
                s.set(serde_json::json!({ "hotkeysPaused": paused }), cx);
            }),
            Event::ShortcutsChanged => State::act(cx, |s, cx| {
                s.shortcuts = platform::shortcut_status(&s.core);
                cx.notify();
            }),
            Event::Quit => cx.quit(),
        },
        Message::ShowPlayer => {
            cx.global_mut::<Windows>().player_wanted = true;
            sync_player(cx);
        }
        Message::HidePlayer => hide_player(cx),
        Message::ShowMain(screen) => open_main(screen.as_deref(), cx),
        Message::Shortcuts => platform::apply_shortcuts(&State::get(cx).core.clone()),
        Message::SettingsChanged(both) => {
            let (old, new) = *both;
            if old.theme != new.theme || old.voice != new.voice {
                theme::apply(&new.theme, new.voice.as_deref(), cx);
            }
            platform::settings_changed(&State::get(cx).core.clone(), &old, &new);
            if old.player_topmost != new.player_topmost {
                with_player(cx, |_, window, _| platform::set_topmost(window, new.player_topmost));
            }
            State::act(cx, |s, cx| {
                s.settings = new;
                s.load_processor(cx);
                cx.notify();
            });
        }
        Message::Confirm(question, answer) => confirm(question, answer, cx),
        Message::SaveFile(name, answer) => {
            let folder = platform::music_folder();
            let chosen = cx.prompt_for_new_path(&folder, Some(&name));
            cx.spawn(async move |_| {
                let path = match chosen.await {
                    Ok(Ok(path)) => path,
                    Ok(Err(e)) => {
                        log::error!("save dialog: {e:#}");
                        None
                    }
                    Err(_) => None,
                };
                let _ = answer.send(path);
            })
            .detach();
        }
    }
}

/// Asks in the main window, opening it first if needed.
fn confirm(question: Question, answer: std::sync::mpsc::SyncSender<bool>, cx: &mut App) {
    open_main(None, cx);
    cx.spawn(async move |cx| {
        // The window opens asynchronously.
        for _ in 0..100 {
            if cx.update(|cx| cx.global::<Windows>().main.is_some()) {
                break;
            }
            cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
        }
        cx.update(|cx| {
            let Some((window, _)) = cx.global::<Windows>().main.clone() else {
                let _ = answer.send(false);
                return;
            };
            let _ = window.update(cx, |_, window, cx| {
                window.open_alert_dialog(cx, move |dialog, _, _| {
                    let (yes, no, closed) = (answer.clone(), answer.clone(), answer.clone());
                    let accept = if question.warning { ButtonVariant::Danger } else { ButtonVariant::Primary };
                    dialog
                        .title(question.title.clone())
                        .description(question.message.clone())
                        .button_props(
                            DialogButtonProps::default()
                                .ok_text(question.accept.clone())
                                .ok_variant(accept)
                                .cancel_text(question.decline.clone())
                                .show_cancel(true),
                        )
                        .on_ok(move |_, _, _| yes.try_send(true).is_ok() || true)
                        .on_cancel(move |_, _, _| no.try_send(false).is_ok() || true)
                        .on_close(move |_, _, _| {
                            let _ = closed.try_send(false);
                        })
                });
            });
        });
    })
    .detach();
}

/// Opens or raises the main window, on `screen` if given.
pub fn open_main(screen: Option<&str>, cx: &mut App) {
    open_main_window(screen, true, cx);
}

/// `raise` puts a newly opened window in front, whatever the desktop thinks.
fn open_main_window(screen: Option<&str>, raise: bool, cx: &mut App) {
    if let Some(screen) = screen {
        let screen = match screen {
            "voices" => Screen::Voices,
            "studio" => Screen::Studio(None),
            "settings" | "shortcuts" | "extension" => Screen::Settings,
            _ => Screen::Read,
        };
        State::act(cx, |s, cx| {
            s.screen = screen;
            cx.notify();
        });
    }
    if cx.global::<Windows>().main_opening {
        return;
    }
    if let Some((window, _)) = cx.global::<Windows>().main.clone() {
        if cx.windows().contains(&window) {
            // Later, since this may be running inside that window's own update.
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            });
            return;
        }
    }
    cx.global_mut::<Windows>().main_opening = true;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1120.), px(760.)), cx))),
        window_min_size: Some(size(px(760.), px(560.))),
        app_id: Some(IDENTITY.into()),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some("Sovirae".into()),
            traffic_light_position: Some(point(px(18.), px(19.))),
            ..TitleBar::title_bar_options()
        }),
        window_background: platform::window_background(),
        window_decorations: Some(gpui::WindowDecorations::Client),
        inactive_frame_interval: match std::env::var_os("SOVIRAE_MEASURE") {
            Some(_) => None,
            None => WindowOptions::default().inactive_frame_interval,
        },
        ..TitleBar::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| MainWindow::new(window, cx)));
    cx.spawn(async move |cx| match opening.await {
        Ok((window, view)) => {
            cx.update(|cx| {
                let windows = cx.global_mut::<Windows>();
                windows.main = Some((window, view));
                windows.main_opening = false;
                cx.activate(true);
            });
            // Asked for from the tray, it would open behind other windows.
            // The desktop raises only a window that is already on screen.
            if raise {
                cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
        }
        Err(e) => {
            log::error!("main window: {e:#}");
            cx.update(|cx| cx.global_mut::<Windows>().main_opening = false);
        }
    })
    .detach();
}

/// The main window is closing: quit, or stay in the tray (spec §11.4).
pub fn main_closed(cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    windows.main = None;
    windows.main_focused.store(false, Ordering::Relaxed);
    if !State::get(cx).settings.keep_running {
        cx.quit();
    }
    cx.defer(sync_player);
}

pub fn set_main_focused(focused: bool, cx: &mut App) {
    cx.global::<Windows>().main_focused.store(focused, Ordering::Relaxed);
    // Focus can pass through the main window on its way to another app.
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
        cx.update(sync_player);
    })
    .detach();
}

/// One player at a time: the bar while the main window is in front, the
/// floating window otherwise.
fn sync_player(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let s = State::get(cx);
    // A message that was dismissed in the main window needs no player.
    let something = s.snapshot.status != speakit_app::PlaybackStatus::Idle || s.notice.is_some();
    if windows.player_wanted && something && !windows.main_focused.load(Ordering::Relaxed) {
        show_player(cx);
    } else {
        close_player(cx);
    }
}

fn show_player(cx: &mut App) {
    if with_player(cx, |_, _, _| ()) {
        return;
    }
    if std::mem::replace(&mut cx.global_mut::<Windows>().player_opening, true) {
        return;
    }
    let opening = player::open(cx);
    cx.spawn(async move |cx| match opening.await {
        Ok((window, view)) => cx.update(|cx| {
            cx.global_mut::<Windows>().player = Some((window, view));
            cx.global_mut::<Windows>().player_opening = false;
            let topmost = State::get(cx).settings.player_topmost;
            with_player(cx, |_, window, _| platform::prepare_player(window, topmost));
            // Things may have changed while it opened.
            sync_player(cx);
        }),
        Err(e) => {
            log::error!("player window: {e:#}");
            cx.update(|cx| cx.global_mut::<Windows>().player_opening = false);
        }
    })
    .detach();
}

pub fn hide_player(cx: &mut App) {
    cx.global_mut::<Windows>().player_wanted = false;
    close_player(cx);
}

fn close_player(cx: &mut App) {
    if with_player(cx, |_, window, _| window.remove_window()) {
        // Its position may have changed.
        State::get(cx).core.save_settings();
    }
    cx.global_mut::<Windows>().player = None;
}

/// Runs `f` on the floating player if it is open.
fn with_player(cx: &mut App, f: impl FnOnce(&mut Player, &mut gpui::Window, &mut gpui::Context<Player>)) -> bool {
    let Some((window, view)) = cx.global::<Windows>().player.clone() else { return false };
    window.update(cx, |_, window, cx| view.update(cx, |v, cx| f(v, window, cx))).is_ok()
}
