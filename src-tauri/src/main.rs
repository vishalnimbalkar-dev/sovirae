// Prevents an extra console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    prefer_x11();
    speakit_lib::run()
}

/// Wayland gives apps no global shortcuts, no always-on-top, and no say in
/// window position, all of which the floating player needs. Run under
/// XWayland instead, unless the user chose a GDK backend themselves.
#[cfg(target_os = "linux")]
fn prefer_x11() {
    if std::env::var_os("GDK_BACKEND").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        // Single-threaded here: nothing else reads the environment yet.
        std::env::set_var("GDK_BACKEND", "x11");
    }
}
