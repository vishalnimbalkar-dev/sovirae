//! Shapes that move only while there is a reason to: a pointer on them or a
//! voice speaking. They slow to a stop and rest where they stopped.

use std::time::{Duration, Instant};

use gpui::{App, SharedString, Window};

/// Loudness given to a shape under the pointer.
const HOVER: f32 = 0.4;
/// A pointer left resting on a shape does not keep it moving for ever. This
/// also covers a pointer whose leaving the system did not report.
const HOVER_FOR: Duration = Duration::from_secs(6);
const STILL: f32 = 0.004;

struct Moving {
    id: SharedString,
    time: f32,
    level: f32,
    target: f32,
    /// When a hovered shape comes to rest on its own.
    until: Option<Instant>,
}

#[derive(Default)]
pub struct Motion {
    shapes: Vec<Moving>,
    last: Option<Instant>,
}

impl Motion {
    /// How strongly the shape should move from now on, 0–1.
    pub fn set(&mut self, id: &str, target: f32) {
        self.change(id, target, None);
    }

    /// The pointer came to the shape or left it.
    pub fn hover(&mut self, id: &str, over: bool) {
        let until = over.then(|| Instant::now() + HOVER_FOR);
        self.change(id, if over { HOVER } else { 0.0 }, until);
    }

    fn change(&mut self, id: &str, target: f32, until: Option<Instant>) {
        match self.shapes.iter_mut().find(|m| m.id == id) {
            Some(m) => (m.target, m.until) = (target, until),
            None if target > 0.0 => {
                self.shapes.push(Moving { id: id.to_string().into(), time: 0.0, level: 0.0, target, until })
            }
            None => {}
        }
    }

    /// Time and level to draw the shape with.
    pub fn of(&self, id: &str) -> (f32, f32) {
        self.shapes.iter().find(|m| m.id == id).map_or((0.0, 0.0), |m| (m.time, m.level))
    }

    /// Moves everything on. Asks for another frame only if something moves.
    pub fn step(&mut self, window: &Window, cx: &App) {
        let now = Instant::now();
        // After a rest the first step is short, not the length of the rest.
        let dt = self.last.map_or(0.0, |l| (now - l).as_secs_f32()).min(0.05);
        self.last = Some(now);
        // Leaving the window is not reported to the shape itself.
        let gone = !window.is_window_hovered();
        for m in self.shapes.iter_mut().filter(|m| m.until.is_some_and(|u| gone || now > u)) {
            (m.target, m.until) = (0.0, None);
        }
        if cx.reduce_motion() {
            self.shapes.clear();
        } else if self.advance(dt) {
            window.request_animation_frame();
        }
    }

    fn advance(&mut self, dt: f32) -> bool {
        let mut busy = false;
        for m in &mut self.shapes {
            let pace = if m.target > m.level { 14.0 } else { 6.0 };
            m.level += (m.target - m.level) * (dt * pace).min(1.0);
            if m.target == 0.0 && m.level < STILL {
                m.level = 0.0;
                continue;
            }
            m.time += dt * m.level.sqrt() * 2.4;
            busy = true;
        }
        busy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_come_to_rest_where_they_are() {
        let mut m = Motion::default();
        assert!(!m.advance(0.016));
        m.hover("a", true);
        for _ in 0..60 {
            assert!(m.advance(0.016));
        }
        let (time, level) = m.of("a");
        assert!(time > 0.5 && level > 0.3);
        m.hover("a", false);
        let frames = (0..1000).take_while(|_| m.advance(0.016)).count();
        assert!(frames < 90, "{frames} frames to stop");
        assert!(m.of("a").0 >= time && m.of("a").1 == 0.0);
        assert_eq!(m.of("b"), (0.0, 0.0));
    }
}
