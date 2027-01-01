use gpui::{App, Context, Window};
use serde_json::json;

use super::slider::Saved;
use super::{Group, Item};
use crate::player::line;
use crate::state::State;
use crate::ui;

pub struct Appearance {
    size: Saved,
}

impl Appearance {
    pub fn new<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Self {
        Self {
            size: Saved::new(
                "Reading text size",
                (14.0, 28.0, 1.0),
                |s| s.settings.reading_font_size as f32,
                |s, v, cx| s.set(json!({ "readingFontSize": v as u8 }), cx),
                |v| format!("{v:.0} pt"),
                window,
                cx,
            ),
        }
    }

    pub fn groups(&self, cx: &App) -> Vec<Group> {
        let s = &State::get(cx).settings;
        let theme = match s.theme.as_str() {
            "light" => "light",
            "dark" => "dark",
            _ => "system",
        };
        let font = if s.reading_font == "sans" { "sans" } else { "serif" };
        vec![
            Group::new(vec![
                Item::row("Theme", "", ui::segmented(
                    "theme", "Theme",
                    &[("system", "System"), ("light", "Light"), ("dark", "Dark")],
                    theme,
                    |v, _, cx| State::act(cx, |s, cx| s.set(json!({ "theme": v }), cx)),
                    cx,
                ), cx).also("appearance colour mode"),
                Item::row("Reading font", "", ui::segmented(
                    "font", "Reading font",
                    &[("serif", "Serif"), ("sans", "Sans-serif")],
                    font,
                    |v, _, cx| State::act(cx, |s, cx| s.set(json!({ "readingFont": v }), cx)),
                    cx,
                ), cx),
                Item::row("Reading text size", "On the Read screen and in the player", self.size.element(150., cx), cx),
            ]),
            Group::titled(
                "Player line",
                Some("What the player shows while it reads."),
                vec![Item::new("player line waveform word ticker sentence steps live meter breathing", line::picker(cx))],
            ),
        ]
    }
}
