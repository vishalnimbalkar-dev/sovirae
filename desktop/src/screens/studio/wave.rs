//! A recording's waveform under its paragraph.

use std::rc::Rc;

use gpui::{canvas, fill, point, px, size, Bounds, IntoElement, Pixels, Rgba, Styled, Window};

const STEP: f32 = 4.4;
const BAR: f32 = 2.6;

/// Fills its box. `played` is how much of it has been heard, 0–1.
pub fn waveform(peaks: Rc<[f32]>, played: Option<f32>, on: Rgba, off: Rgba) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, _| paint(bounds, &peaks, played, on, off, window)).size_full()
}

/// A paragraph without a recording: a quiet dotted line in its place.
pub fn dots(colour: Rgba) -> impl IntoElement {
    waveform(Rc::from([0.0f32].as_slice()), None, colour, colour)
}

fn paint(bounds: Bounds<Pixels>, peaks: &[f32], played: Option<f32>, on: Rgba, off: Rgba, window: &mut Window) {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let bars = (width / STEP) as usize;
    for (i, level) in resampled(peaks, bars).enumerate() {
        let h = (level * height * 0.9).max(BAR);
        let at = point(bounds.origin.x + px(i as f32 * STEP), bounds.center().y - px(h / 2.0));
        let heard = played.is_none_or(|p| i as f32 / bars as f32 <= p);
        let bar = fill(Bounds { origin: at, size: size(px(BAR), px(h)) }, if heard { on } else { off });
        window.paint_quad(bar.corner_radii(px(BAR / 2.0)));
    }
}

/// The loudest value within each of `bars` equal parts.
fn resampled(peaks: &[f32], bars: usize) -> impl Iterator<Item = f32> + '_ {
    let n = peaks.len();
    (0..if n == 0 { 0 } else { bars }).map(move |i| {
        let from = i * n / bars;
        let to = ((i + 1) * n / bars).max(from + 1).min(n);
        peaks[from..to].iter().fold(0.0f32, |a, v| a.max(*v))
    })
}

#[cfg(test)]
mod tests {
    use super::resampled;

    #[test]
    fn bars_keep_the_loudest_moments() {
        assert_eq!(resampled(&[0.1, 0.9, 0.2, 0.3], 2).collect::<Vec<_>>(), [0.9, 0.3]);
        assert_eq!(resampled(&[0.5], 3).collect::<Vec<_>>(), [0.5, 0.5, 0.5]);
        assert_eq!(resampled(&[], 3).count(), 0);
    }
}
