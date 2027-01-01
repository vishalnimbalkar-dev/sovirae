//! Where the floating player sits.

use gpui::{point, px, size, Bounds, Pixels, Point, Size};

/// Gap kept to the edges of the screen when the player snaps there.
pub const MARGIN: f32 = 16.0;
/// Let go closer than this to an edge, the player moves to it.
const REACH: f32 = 56.0;
/// GNOME reports the whole screen, with its top bar.
const TOP: f32 = if cfg!(target_os = "linux") { 32.0 } else { 0.0 };

/// Bottom centre of a screen, above a dock.
pub fn default(area: Bounds<Pixels>, size: Size<Pixels>) -> Bounds<Pixels> {
    let origin = point(area.center().x - size.width / 2.0, area.bottom() - size.height - px(96.));
    Bounds { origin, size }
}

/// The screen most of `window` is on, or the nearest one.
fn screen(window: Bounds<Pixels>, screens: &[Bounds<Pixels>]) -> Option<Bounds<Pixels>> {
    let centre = window.center();
    let distance = |s: &Bounds<Pixels>| {
        let dx = (f32::from(s.left() - centre.x)).max(f32::from(centre.x - s.right())).max(0.0);
        let dy = (f32::from(s.top() - centre.y)).max(f32::from(centre.y - s.bottom())).max(0.0);
        dx * dx + dy * dy
    };
    screens.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).copied()
}

/// Moves `window` fully onto a screen that exists.
pub fn clamp(window: Bounds<Pixels>, screens: &[Bounds<Pixels>]) -> Bounds<Pixels> {
    let Some(s) = screen(window, screens) else { return window };
    let x = window.left().min(s.right() - window.size.width).max(s.left());
    let y = window.top().min(s.bottom() - window.size.height).max(s.top() + px(TOP));
    Bounds { origin: point(x, y), size: window.size }
}

/// Where the player goes when it is let go: to an edge or corner it is near,
/// otherwise nowhere.
pub fn snap(window: Bounds<Pixels>, screens: &[Bounds<Pixels>]) -> Option<Point<Pixels>> {
    let s = screen(window, screens)?;
    let near = |gap: Pixels| f32::from(gap) < REACH;
    let (mut x, mut y) = (window.left(), window.top());
    if near(window.left() - s.left()) {
        x = s.left() + px(MARGIN);
    } else if near(s.right() - window.right()) {
        x = s.right() - window.size.width - px(MARGIN);
    }
    if near(window.top() - s.top() - px(TOP)) {
        y = s.top() + px(TOP + MARGIN);
    } else if near(s.bottom() - window.bottom()) {
        y = s.bottom() - window.size.height - px(MARGIN);
    }
    let to = point(x, y);
    let moved = f32::from((to.x - window.left()).abs() + (to.y - window.top()).abs());
    (moved > 1.0).then_some(to)
}

/// `window` at a new height: it grows away from the nearer screen edge, so
/// the controls under the pointer stay where they are.
pub fn resized(window: Bounds<Pixels>, height: Pixels, screens: &[Bounds<Pixels>]) -> Bounds<Pixels> {
    let low = screen(window, screens).is_some_and(|s| window.center().y > s.center().y);
    let y = if low { window.bottom() - height } else { window.top() };
    clamp(Bounds { origin: point(window.left(), y), size: size(window.size.width, height) }, screens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: size(px(400.), px(100.)) }
    }

    fn screens() -> Vec<Bounds<Pixels>> {
        vec![
            Bounds { origin: point(px(0.), px(0.)), size: size(px(1920.), px(1080.)) },
            Bounds { origin: point(px(1920.), px(0.)), size: size(px(1280.), px(800.)) },
        ]
    }

    #[test]
    fn a_player_from_a_missing_screen_comes_back() {
        assert_eq!(clamp(at(500., 500.), &screens()), at(500., 500.));
        assert_eq!(clamp(at(2000., 100.), &screens()), at(2000., 100.), "the second screen counts");
        assert_eq!(clamp(at(5000., 300.), &screens()), at(2800., 300.));
        assert_eq!(clamp(at(100., 2000.), &screens()), at(100., 980.));
        assert_eq!(clamp(at(100., 100.), &[]), at(100., 100.));
    }

    #[test]
    fn it_snaps_only_near_an_edge() {
        assert_eq!(snap(at(700., 500.), &screens()), None);
        let right = snap(at(1490., 500.), &screens()).unwrap();
        assert_eq!(right, point(px(1920. - 400. - MARGIN), px(500.)));
        let corner = snap(at(10., 975.), &screens()).unwrap();
        assert_eq!(corner, point(px(MARGIN), px(1080. - 100. - MARGIN)));
        let settled = Bounds { origin: corner, size: at(0., 0.).size };
        assert_eq!(snap(settled, &screens()), None, "a snapped player stays put");
    }

    #[test]
    fn it_grows_away_from_the_nearer_edge() {
        let up = resized(at(100., 900.), px(420.), &screens());
        assert_eq!((up.bottom(), up.size.height), (px(1000.), px(420.)));
        let down = resized(at(100., 100.), px(420.), &screens());
        assert_eq!(down.top(), px(100.));
        assert_eq!(resized(up, px(100.), &screens()).bottom(), px(1000.), "and back");
    }
}
