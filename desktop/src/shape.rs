//! Draws a voice's shape: three outlines that turn slowly against each
//! other and swell with the speech level.

use std::f32::consts::TAU;

use gpui::{
    canvas, linear_color_stop, linear_gradient, point, px, Background, Bounds, Hsla, IntoElement, PathBuilder, Pixels,
    Rgba, Styled, Window,
};

use crate::voice::Look;

/// One outline: size, turn, and how far the harmonics reach.
#[derive(Clone, Copy)]
struct Ring {
    scale: f32,
    spin: f32,
    reach: f32,
}

fn rings(time: f32, level: f32) -> [Ring; 3] {
    let reach = 0.95 + level * 0.55;
    [
        Ring { scale: 1.13 + level * 0.13, spin: time * 0.5 + 0.9, reach: reach * 1.1 },
        Ring { scale: 1.05 + level * 0.07, spin: -time * 0.6 + 0.4, reach: reach * 1.05 },
        Ring { scale: 0.92 + level * 0.03, spin: time * 0.4, reach },
    ]
}

/// Distance from the centre, relative to the resting radius.
fn radius(look: &Look, ring: Ring, angle: f32) -> f32 {
    let mut r = 1.0;
    for k in 2..look.amplitude.len() {
        let turn = ring.spin * if k % 2 == 1 { 1.0 } else { -0.8 };
        r += look.amplitude[k] * ring.reach * (k as f32 * angle + look.phase[k] + turn).cos();
    }
    r * ring.scale
}

/// The shape, filling whatever box the caller gives it.
pub fn voice_shape(look: Look, dark: bool, time: f32, level: f32) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, _| paint(bounds, &look, dark, time, level, window)).size_full()
}

fn paint(bounds: Bounds<Pixels>, look: &Look, dark: bool, time: f32, level: f32, window: &mut Window) {
    let width = f32::from(bounds.size.width.min(bounds.size.height));
    let (a, b) = (look.accent(dark), look.second());
    let [outer, middle, inner] = rings(time, level.clamp(0.0, 1.0));
    fill(bounds, look, outer, width, alpha(b, 0.32).into(), window);
    fill(bounds, look, middle, width, alpha(a, 0.4).into(), window);
    let blend = linear_gradient(135.0, linear_color_stop(b, 0.15), linear_color_stop(a, 0.75));
    fill(bounds, look, inner, width, blend, window);
}

fn alpha(c: Rgba, a: f32) -> Hsla {
    Hsla::from(Rgba { a, ..c })
}

fn fill(bounds: Bounds<Pixels>, look: &Look, ring: Ring, width: f32, colour: Background, window: &mut Window) {
    let points = if width < 90.0 { 72 } else { 180 };
    let centre = bounds.center();
    let mut path = PathBuilder::fill();
    for i in 0..points {
        let angle = i as f32 / points as f32 * TAU;
        let r = width * 0.3 * radius(look, ring, angle);
        let turned = angle + ring.spin * 0.25;
        let p = point(centre.x + px(r * turned.cos()), centre.y + px(r * turned.sin()));
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    path.close();
    match path.build() {
        Ok(path) => window.paint_path(path, colour),
        Err(e) => log::warn!("voice shape: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_close_and_stay_inside_their_box() {
        for id in ["kokoro:af_heart", "kokoro:am_adam", "system:en+f3", "pocket:alba", "phonon:zoey", ""] {
            let look = Look::of(Some(id));
            for step in 0..60 {
                for level in [0.0, 0.5, 1.0] {
                    for ring in rings(step as f32 * 0.4, level) {
                        assert!((radius(&look, ring, 0.0) - radius(&look, ring, TAU)).abs() < 1e-3);
                        for i in 0..72 {
                            let r = 0.3 * radius(&look, ring, i as f32 / 72.0 * TAU);
                            assert!(r > 0.1 && r < 0.6, "{id}: radius {r}");
                        }
                    }
                }
            }
        }
    }
}
