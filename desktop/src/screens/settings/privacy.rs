use gpui::App;

use super::{Group, Item};
use crate::ui::{badge, Tone};

pub fn groups(cx: &App) -> Vec<Group> {
    vec![Group::new(vec![
        Item::row("Reading history", "Text you read is never saved. Studio projects stay on this computer until you delete them.",
            badge("Off", Tone::Plain, cx), cx),
        Item::row("Audio", "Kept in memory for the current reading only", badge("Memory only", Tone::Plain, cx), cx),
        Item::row("Diagnostic log", "Problems only, never the text you read", badge("Problems only", Tone::Plain, cx), cx),
        Item::row("Internet", "Used only to download the voices you choose", badge("Downloads only", Tone::Plain, cx), cx)
            .also("network online offline"),
    ])]
}
