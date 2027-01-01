use gpui::{App, Context, Window};
use serde_json::json;

use super::slider::Saved;
use super::{Group, Item};
use crate::format;
use crate::state::State;
use crate::ui;

pub struct Playback {
    rate: Saved,
    volume: Saved,
}

impl Playback {
    pub fn new<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Self {
        Self {
            rate: Saved::new("Speed", (0.5, 3.0, 0.1), |s| s.settings.rate, State::set_rate, format::rate, window, cx),
            volume: Saved::new("Volume", (0.0, 1.0, 0.05), |s| s.settings.volume, State::set_volume, format::percent, window, cx),
        }
    }

    pub fn groups(&self, cx: &App) -> Vec<Group> {
        let s = &State::get(cx).settings;
        let toggle = |id: &'static str, key: &'static str, label: &'static str, on: bool| {
            ui::switch(id, label, on, true, move |on, _, cx| State::act(cx, |s, cx| s.set(json!({ key: on }), cx)))
        };
        vec![
            Group::new(vec![
                Item::row("Speed", "Keeps the voice's natural pitch", self.rate.element(170., cx), cx),
                Item::row("Volume", "Separate from the system volume", self.volume.element(170., cx), cx),
            ]),
            Group::titled("While reading", None, vec![
                Item::row("Scroll with the voice", "In the listening view and the floating player",
                    toggle("follow", "followReading", "Scroll with the voice", s.follow_reading), cx),
                Item::row("Skip to the start of a sentence", "Back and Forward land on a whole sentence near 10 seconds away",
                    toggle("snap", "sentenceSnap", "Skip to the start of a sentence", s.sentence_snap), cx),
                Item::row("Keep the floating player above other windows", "",
                    toggle("topmost", "playerTopmost", "Keep the floating player above other windows", s.player_topmost), cx),
            ]),
        ]
    }
}
