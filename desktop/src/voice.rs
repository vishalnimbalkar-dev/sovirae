//! Each voice's own shape and colours, derived from its id so they are the
//! same on every computer and every start.

use gpui::{rgb, Rgba};

/// Highest harmonic used by a shape, plus one.
const HARMONICS: usize = 9;

/// Light accent, dark accent, second colour.
const PAIRS: [[u32; 3]; 8] = [
    [0x6a45e8, 0xae9bff, 0xf07ac0],
    [0x0a6bdc, 0x62b4ff, 0x3fd8d0],
    [0x0b7a7e, 0x55d6d1, 0x9be57e],
    [0xc42a72, 0xff8cbe, 0xffb45e],
    [0xa25a00, 0xffc154, 0xff7e5f],
    [0x27803f, 0x74df91, 0xd9e25a],
    [0xcb3a2c, 0xff9080, 0xffc861],
    [0x3d50d6, 0x9aa8ff, 0x58c8ff],
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pair: [u32; 3],
    pub amplitude: [f32; HARMONICS],
    pub phase: [f32; HARMONICS],
}

impl Look {
    /// `None` is the default voice before one is chosen.
    pub fn of(voice: Option<&str>) -> Self {
        let id = voice.unwrap_or("heart");
        let hash = fnv(id);
        let mut next = random(hash);
        let main = 3 + (hash >> 7) as usize % 5;
        let mut amplitude = [0.0; HARMONICS];
        let phase = std::array::from_fn(|_| next() * std::f32::consts::TAU);
        amplitude[main] = 0.15 + next() * 0.06;
        amplitude[2 + (next() * 2.99) as usize] += 0.06;
        amplitude[if main > 5 { 2 } else { main + 2 }] += 0.05 * next() + 0.02;
        // Heart is the first voice people hear and carries the brand colour.
        let pair = if id.contains("heart") { 0 } else { 1 + (hash >> 16) as usize % (PAIRS.len() - 1) };
        Self { pair: PAIRS[pair], amplitude, phase }
    }

    /// The accent for controls: readable as text on the window background.
    pub fn accent(&self, dark: bool) -> Rgba {
        rgb(self.pair[dark as usize])
    }

    pub fn second(&self) -> Rgba {
        rgb(self.pair[2])
    }
}

fn fnv(s: &str) -> u32 {
    s.bytes().fold(2166136261, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

fn random(mut state: u32) -> impl FnMut() -> f32 {
    move || {
        state = state.wrapping_add(0x9e3779b9);
        let mut z = state;
        z = (z ^ (z >> 16)).wrapping_mul(0x85ebca6b);
        z = (z ^ (z >> 13)).wrapping_mul(0xc2b2ae35);
        (z ^ (z >> 16)) as f32 / u32::MAX as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Rgba) -> f32 {
        let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn a_voice_always_looks_the_same() {
        assert_eq!(Look::of(Some("kokoro:af_bella")), Look::of(Some("kokoro:af_bella")));
        assert_ne!(Look::of(Some("kokoro:af_bella")), Look::of(Some("kokoro:am_adam")));
        assert_eq!(Look::of(None).accent(false), Look::of(Some("kokoro:af_heart")).accent(false));
    }

    #[test]
    fn accents_are_readable_in_light_and_dark() {
        for pair in PAIRS {
            assert!(contrast(rgb(pair[0]), rgb(0xffffff)) >= 4.5, "{:06x} on white", pair[0]);
            assert!(contrast(rgb(pair[1]), rgb(0x1c1c1f)) >= 4.5, "{:06x} on dark", pair[1]);
            assert!(contrast(rgb(pair[1]), rgb(0x15131c)) >= 4.5, "dark text on {:06x}", pair[1]);
        }
    }
}
