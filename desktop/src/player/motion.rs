//! Movement that starts on a change and stops by itself, so nothing is
//! redrawn while the player is still.

use std::time::Instant;

/// Longest step taken at once, so a stall does not make things jump.
const MAX_STEP: f32 = 0.05;

fn step(last: &mut Option<Instant>) -> f32 {
    let now = Instant::now();
    last.replace(now).map_or(1.0 / 60.0, |l| (now - l).as_secs_f32()).min(MAX_STEP)
}

/// A value pulled to its target by a slightly bouncy spring.
#[derive(Clone, Debug)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    velocity: f32,
    /// Stiffness and damping.
    pull: (f32, f32),
    last: Option<Instant>,
}

impl Spring {
    /// For things that open and close.
    pub fn new(value: f32) -> Self {
        Self { value, target: value, velocity: 0.0, pull: (210.0, 26.0), last: None }
    }

    /// Without bounce, for scrolling.
    pub fn smooth(value: f32) -> Self {
        Self { pull: (46.0, 13.6), ..Self::new(value) }
    }

    pub fn jump(&mut self, value: f32) {
        (self.value, self.target, self.velocity, self.last) = (value, value, 0.0, None);
    }

    pub fn moving(&self) -> bool {
        (self.value - self.target).abs() > 0.002 || self.velocity.abs() > 0.01
    }

    /// Moves on by the time since the last call; `true` while still moving.
    /// `still` skips to the end, for people who asked for less motion.
    pub fn tick(&mut self, still: bool) -> bool {
        if still || !self.moving() {
            self.jump(self.target);
            return false;
        }
        let dt = step(&mut self.last);
        self.advance(dt);
        true
    }

    fn advance(&mut self, dt: f32) {
        // Small fixed steps keep a stiff spring stable at any frame rate.
        let steps = (dt / 0.004).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as usize {
            self.velocity += (self.pull.0 * (self.target - self.value) - self.pull.1 * self.velocity) * h;
            self.value += self.velocity * h;
        }
    }
}

/// Drives a voice shape: it turns slowly while idle in a reading, and faster
/// and wider while the voice is loud.
#[derive(Clone, Debug, Default)]
pub struct Pulse {
    pub time: f32,
    pub level: f32,
    last: Option<Instant>,
}

impl Pulse {
    /// `true` while the shape should be drawn again.
    pub fn tick(&mut self, loudness: f32, running: bool, still: bool) -> bool {
        if still || (!running && self.level < 0.004) {
            (self.level, self.last) = (0.0, None);
            return false;
        }
        let dt = step(&mut self.last);
        let target = if running { loudness } else { 0.0 };
        // Rises at once with the voice and falls more slowly.
        let speed = if target > self.level { 26.0 } else { 11.0 };
        self.level += (target - self.level) * (dt * speed).min(1.0);
        self.time += dt * (0.25 + self.level * 2.1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_arrive_and_stop() {
        for mut s in [Spring::new(0.0), Spring::smooth(0.0)] {
            s.target = 1.0;
            let mut top: f32 = 0.0;
            for _ in 0..120 {
                s.advance(1.0 / 60.0);
                top = top.max(s.value);
            }
            assert!(!s.moving(), "{s:?}");
            assert!((s.value - 1.0).abs() < 0.003 && top < 1.06, "{top}");
        }
    }

    #[test]
    fn less_motion_skips_to_the_end() {
        let mut s = Spring::new(0.0);
        s.target = 1.0;
        assert!(!s.tick(true));
        assert_eq!(s.value, 1.0);
        let mut p = Pulse::default();
        assert!(!p.tick(1.0, true, true));
        assert!(!p.tick(1.0, false, false), "a paused, quiet shape is still");
        assert!(p.tick(1.0, true, false));
    }
}
