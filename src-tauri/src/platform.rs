//! Platform adapters for behavior Tauri does not expose directly (spec §5.4).

use tauri::{Runtime, WebviewWindow};

/// Shows the floating player without activating SpeakIt or taking typing
/// focus from the application the user is working in.
pub fn show_passive<R: Runtime>(window: &WebviewWindow<R>) {
    #[cfg(target_os = "macos")]
    {
        let w = window.clone();
        let _ = window.run_on_main_thread(move || macos::order_front(&w));
    }
    #[cfg(windows)]
    windows::show_no_activate(window);
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        // GTK: a window that does not accept focus is shown without being
        // activated, so typing stays in the user's application.
        if !window.is_visible().unwrap_or(false) {
            let _ = window.set_focusable(false);
        }
        let _ = window.show();
    }
}

/// Lets the expanded player take keyboard focus when the user explicitly
/// asks for it (spec §10.3, §16).
pub fn set_player_keyable<R: Runtime>(window: &WebviewWindow<R>, keyable: bool) {
    #[cfg(target_os = "macos")]
    {
        if keyable {
            let w = window.clone();
            let _ = window.run_on_main_thread(move || macos::make_key(&w));
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window.set_focusable(keyable);
        if keyable {
            let _ = window.set_focus();
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2_app_kit::NSWindow;
    use tauri::{Runtime, WebviewWindow};

    fn ns_window<R: Runtime>(w: &WebviewWindow<R>) -> Option<&'static NSWindow> {
        let ptr = w.ns_window().ok()? as *const NSWindow;
        // SAFETY: Tauri returns the live NSWindow for this webview window;
        // it outlives these main-thread calls.
        unsafe { ptr.as_ref() }
    }

    pub fn order_front<R: Runtime>(w: &WebviewWindow<R>) {
        if let Some(win) = ns_window(w) {
            win.orderFrontRegardless();
        }
    }

    pub fn make_key<R: Runtime>(w: &WebviewWindow<R>) {
        if let Some(win) = ns_window(w) {
            win.makeKeyAndOrderFront(None);
        }
    }
}

#[cfg(windows)]
pub mod windows {
    use tauri::{Runtime, WebviewWindow};
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};

    /// Visibility and focusability go through Tauri so its window state
    /// stays true: it skips `hide()` for a window it thinks is hidden, and
    /// rewrites the window styles from that state on resize or topmost
    /// changes. The player is created with `focus: false`, so Tauri shows
    /// it with `SW_SHOWNOACTIVATE`; not focusable adds `WS_EX_NOACTIVATE`
    /// so clicks keep typing in the user's application.
    pub fn show_no_activate<R: Runtime>(w: &WebviewWindow<R>) {
        if !w.is_visible().unwrap_or(false) {
            let _ = w.set_focusable(false);
        }
        let _ = w.show();
        let Ok(hwnd) = w.hwnd() else { return };
        // SAFETY: plain window call on a live window handle. HWND_TOP raises
        // it within its band and leaves the topmost setting alone.
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
    }
}
