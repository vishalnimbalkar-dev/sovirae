use std::sync::OnceLock;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, StandardItem};
use ksni::MenuItem;

use super::super::{emit, Event};
use crate::shell::Sender;

struct Tray {
    events: Sender,
    icon: ksni::Icon,
    paused: bool,
}

static HANDLE: OnceLock<Handle<Tray>> = OnceLock::new();

impl Tray {
    fn item(label: &str, event: Event) -> MenuItem<Self> {
        StandardItem {
            label: label.into(),
            activate: Box::new(move |tray: &mut Self, _token| emit(&tray.events, event.clone())),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        super::APP_ID.into()
    }
    fn title(&self) -> String {
        "Sovirae".into()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let title = if self.paused { "Sovirae: shortcuts paused" } else { "Sovirae" };
        ksni::ToolTip { title: title.into(), ..Default::default() }
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        emit(&self.events, Event::Open(None));
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            Self::item("Open Sovirae", Event::Open(None)),
            MenuItem::Separator,
            Self::item("Speak clipboard", Event::Action("speakClipboard")),
            Self::item("Play/Pause", Event::Action("playPause")),
            Self::item("Stop", Event::Action("stop")),
            MenuItem::Separator,
            CheckmarkItem {
                label: "Pause shortcuts".into(),
                checked: self.paused,
                activate: Box::new(|tray: &mut Self, _token| emit(&tray.events, Event::PauseShortcuts)),
                ..Default::default()
            }
            .into(),
            Self::item("Settings", Event::Open(Some("settings"))),
            MenuItem::Separator,
            Self::item("Quit Sovirae", Event::Quit),
        ]
    }
}

/// GNOME's top bar is dark in light and dark mode alike, so the icon is white.
fn icon() -> Result<ksni::Icon, image::ImageError> {
    let img = image::load_from_memory(include_bytes!("../../../assets/tray-light.png"))?.into_rgba8();
    let (width, height) = (img.width() as i32, img.height() as i32);
    let mut data = img.into_raw();
    for px in data.as_chunks_mut::<4>().0 {
        px.rotate_right(1); // RGBA to ARGB
    }
    Ok(ksni::Icon { width, height, data })
}

/// Off the main thread: registering waits for a reply from the desktop.
pub fn start(paused: bool, events: Sender) {
    std::thread::spawn(move || {
        let icon = match icon() {
            Ok(icon) => icon,
            Err(e) => return log::error!("tray icon: {e}"),
        };
        // At login the desktop's tray may start after Sovirae; the icon then
        // appears as soon as the tray does, and again when it restarts.
        match (Tray { events, icon, paused }).assume_sni_available(true).spawn() {
            Ok(handle) => {
                let _ = HANDLE.set(handle);
                log::info!("tray: ready");
            }
            Err(e) => log::warn!("tray: not available: {e}"),
        }
    });
}

/// Keeps the check mark and the tooltip in step with the setting.
pub fn set_paused(paused: bool) {
    // Waits for the tray's own thread.
    std::thread::spawn(move || {
        if let Some(handle) = HANDLE.get() {
            handle.update(|tray| tray.paused = paused);
        }
    });
}
