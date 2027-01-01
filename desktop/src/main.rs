//! Sovirae's desktop app on GPUI (spec step 17).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod format;
mod icons;
mod logging;
mod main_window;
mod measure;
mod platform;
mod player;
mod screens;
mod shape;
mod shell;
mod state;
mod studio_audio;
mod theme;
mod timeline;
mod ui;
mod voice;

fn main() {
    logging::start();
    platform::prepare();
    platform::use_development_helpers();
    app::run();
}
