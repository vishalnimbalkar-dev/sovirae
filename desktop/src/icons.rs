//! Sovirae's own icons, with the component library's set behind them.

use std::borrow::Cow;

use gpui::{svg, AssetSource, SharedString, Styled, Svg};
use gpui_kit::component::Icon;

macro_rules! icons {
    ($($name:ident => $file:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[allow(dead_code)]
        pub enum I { $($name),+ }

        impl I {
            pub fn path(self) -> &'static str {
                match self { $(I::$name => concat!("sovirae/", $file, ".svg")),+ }
            }
        }

        fn own(path: &str) -> Option<&'static [u8]> {
            match path {
                $(concat!("sovirae/", $file, ".svg") => Some(include_bytes!(concat!("../assets/icons/", $file, ".svg")).as_slice()),)+
                _ => None,
            }
        }
    };
}

icons! {
    Mark => "mark", Read => "read", Voice => "voice", Doc => "doc", Plus => "plus", Minus => "minus", Lock => "lock",
    Play => "play", Pause => "pause", Back => "b10", Forward => "f10", Close => "x", Expand => "expand",
    Shrink => "shrink", Float => "pip", Clipboard => "clip", Copy => "copy", Pen => "pen", Text => "aa",
    Sidebar => "side", Inspector => "insp", Share => "share", Chevrons => "chev", Check => "check",
    Appearance => "half", Settings => "gear", Speaker => "spk", Mute => "mute", Words => "abc", Keys => "key",
    Web => "web", Warn => "warn", Trash => "trash", Download => "down", Search => "search", Chip => "chip",
    Menu => "menu", More => "more", Performance => "rocket", Folder => "folder", Redo => "redo",
    Left => "left", Right => "right", Info => "info",
}

/// An icon sized by its caller; it takes the surrounding text colour.
pub fn icon(i: I) -> Svg {
    svg().path(i.path()).size_4().flex_none()
}

impl From<I> for Icon {
    fn from(i: I) -> Self {
        Icon::empty().path(i.path())
    }
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match own(path) {
            Some(bytes) => Ok(Some(Cow::Borrowed(bytes))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}
