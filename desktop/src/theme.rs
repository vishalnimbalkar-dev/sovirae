//! Colours, type, and spacing. Everything on screen takes its colours from
//! here, and the component library's theme is set to the same values.

use gpui::{px, rgb, rgba, App, Global, Hsla, Rgba, SharedString, WindowAppearance};
use gpui_kit::component::{Theme as KitTheme, ThemeMode};

use crate::voice::Look;

#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: bool,
    pub look: Look,
    /// Text: main, secondary, and faint (decoration only, not for reading).
    pub ink: Rgba,
    pub ink2: Rgba,
    pub ink3: Rgba,
    pub content: Rgba,
    pub sidebar: Rgba,
    pub panel: Rgba,
    /// A raised control, such as the chosen part of a segmented control.
    pub raise: Rgba,
    pub line: Rgba,
    pub fill: Rgba,
    pub fill2: Rgba,
    /// The current voice's colour.
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub ok: Rgba,
    pub warn: Rgba,
    pub bad: Rgba,
    pub font: SharedString,
    pub serif: SharedString,
}

impl Global for Theme {}

impl Theme {
    pub fn get(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    /// The accent at reduced strength, for soft backgrounds.
    pub fn tint(&self, a: f32) -> Rgba {
        Rgba { a, ..self.accent }
    }

    fn new(dark: bool, look: Look, font: SharedString, serif: SharedString) -> Self {
        let accent = look.accent(dark);
        if dark {
            Self {
                dark, look, accent, font, serif,
                ink: rgb(0xf5f5f7), ink2: rgb(0xa6a6ad), ink3: rgb(0x7c7c84),
                content: rgb(0x1c1c1f), sidebar: rgb(0x26262b), panel: rgb(0x29292d), raise: rgb(0x55555d),
                line: rgba(0xffffff1a), fill: rgba(0xffffff13), fill2: rgba(0xffffff21),
                on_accent: rgb(0x15131c), ok: rgb(0x74d99a), warn: rgb(0xffc466), bad: rgb(0xff8f85),
            }
        } else {
            Self {
                dark, look, accent, font, serif,
                ink: rgb(0x1d1d1f), ink2: rgb(0x66666c), ink3: rgb(0x8e8e94),
                content: rgb(0xffffff), sidebar: rgb(0xf2f3f6), panel: rgb(0xf4f4f6), raise: rgb(0xffffff),
                line: rgba(0x00000017), fill: rgba(0x0000000d), fill2: rgba(0x00000016),
                on_accent: rgb(0xffffff), ok: rgb(0x1f7a45), warn: rgb(0x8f5400), bad: rgb(0xc22f25),
            }
        }
    }
}

/// Applies the chosen theme and voice to every window.
/// `preference` is the saved setting: `system`, `light`, or `dark`.
pub fn apply(preference: &str, voice: Option<&str>, cx: &mut App) {
    let dark = match preference {
        "light" => false,
        "dark" => true,
        _ => matches!(cx.window_appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    let (font, serif) = match cx.try_global::<Theme>() {
        Some(t) => (t.font.clone(), t.serif.clone()),
        None => (ui_font(cx), serif_font(cx)),
    };
    let t = Theme::new(dark, Look::of(voice), font, serif);
    let mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if cx.global::<KitTheme>().mode != mode {
        KitTheme::change(mode, None, cx);
    }
    KitTheme::update(cx, |k| {
        let c = |c: Rgba| Hsla::from(c);
        k.font_family = t.font.clone();
        k.radius = px(8.);
        k.radius_lg = px(12.);
        k.window_radius = px(12.);
        k.background = c(t.content);
        k.foreground = c(t.ink);
        k.muted = c(t.fill);
        k.muted_foreground = c(t.ink2);
        k.border = c(t.line);
        k.input = c(t.line);
        k.popover = c(if dark { rgb(0x303036) } else { rgb(0xffffff) });
        k.popover_foreground = c(t.ink);
        k.primary = c(t.accent);
        k.primary_foreground = c(t.on_accent);
        k.button_primary = c(t.accent);
        k.button_primary_hover = c(t.accent).opacity(0.88);
        k.button_primary_active = c(t.accent).opacity(0.76);
        k.button_primary_foreground = c(t.on_accent);
        k.secondary = c(t.fill);
        k.secondary_hover = c(t.fill2);
        k.secondary_active = c(t.fill2);
        k.secondary_foreground = c(t.ink);
        k.accent = c(t.fill);
        k.accent_foreground = c(t.ink);
        k.danger = c(t.bad);
        k.button_danger = c(t.bad);
        k.button_danger_hover = c(t.bad).opacity(0.88);
        k.button_danger_active = c(t.bad).opacity(0.76);
        k.button_danger_foreground = c(t.on_accent);
        k.ring = c(t.accent);
        k.caret = c(t.accent);
        k.selection = c(t.tint(0.28));
        k.slider_bar = c(t.accent);
        k.slider_thumb = c(rgb(0xffffff));
        k.switch = c(t.fill2);
        k.progress_bar = c(t.accent);
        k.link = c(t.accent);
        k.title_bar = c(t.content);
        k.title_bar_border = Hsla::transparent_black();
        k.sidebar = c(t.sidebar);
        k.window_border = c(t.line);
    });
    cx.set_global(t);
    cx.refresh_windows();
}

/// The system's own font on macOS and Windows. Linux desktops ship theirs as
/// one variable file, which GPUI draws in a single weight, so Inter comes
/// with the app there.
fn ui_font(cx: &App) -> SharedString {
    #[cfg(target_os = "linux")]
    {
        let fonts: [&[u8]; 2] = [
            include_bytes!("../assets/fonts/Inter-Regular.ttf"),
            include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
        ];
        match cx.text_system().add_fonts(fonts.map(std::borrow::Cow::Borrowed).to_vec()) {
            Ok(()) => return "Inter".into(),
            Err(e) => log::warn!("the app's font could not be loaded: {e:#}"),
        }
    }
    let _ = cx;
    ".SystemUIFont".into()
}

fn serif_font(cx: &App) -> SharedString {
    const SERIFS: [&str; 8] = [
        "New York", "Charter", "Cambria", "Georgia", "Source Serif 4", "Noto Serif", "Liberation Serif", "DejaVu Serif",
    ];
    first_installed(&SERIFS, cx).unwrap_or_else(|| ui_font(cx))
}

fn first_installed(names: &[&'static str], cx: &App) -> Option<SharedString> {
    let installed = cx.text_system().all_font_names();
    names.iter().find(|n| installed.iter().any(|i| i == *n)).map(|n| (*n).into())
}
