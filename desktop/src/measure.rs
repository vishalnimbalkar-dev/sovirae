//! Frame times for `SOVIRAE_MEASURE=<seconds>`: prints one line, then quits.

use std::time::{Duration, Instant};

/// Frames in the first second include window setup and are left out.
const WARM_UP: Duration = Duration::from_secs(1);

pub struct Measure {
    started: Instant,
    last: Option<Instant>,
    length: Duration,
    frames_ms: Vec<f32>,
}

impl Measure {
    pub fn from_env() -> Option<Self> {
        let secs: f32 = std::env::var("SOVIRAE_MEASURE").ok()?.parse().ok()?;
        Some(Self { started: Instant::now(), last: None, length: Duration::try_from_secs_f32(secs).ok()?, frames_ms: Vec::new() })
    }

    /// Records a frame; returns the summary once the run is over.
    pub fn frame(&mut self) -> Option<String> {
        let now = Instant::now();
        let ran = now - self.started;
        if let Some(last) = self.last.replace(now) {
            if ran > WARM_UP {
                self.frames_ms.push((now - last).as_secs_f32() * 1000.0);
            }
        }
        (ran > WARM_UP + self.length).then(|| summary(&mut self.frames_ms))
    }
}

fn summary(frames_ms: &mut [f32]) -> String {
    if frames_ms.is_empty() {
        return "no frames".into();
    }
    frames_ms.sort_by(f32::total_cmp);
    let at = |q: f32| frames_ms[((frames_ms.len() - 1) as f32 * q).round() as usize];
    let mean = frames_ms.iter().sum::<f32>() / frames_ms.len() as f32;
    format!(
        "frames {} | {:.1} fps | median {:.1} ms | p99 {:.1} ms | worst {:.1} ms",
        frames_ms.len(), 1000.0 / mean, at(0.5), at(0.99), at(1.0)
    )
}

#[cfg(test)]
mod tests {
    use super::summary;

    #[test]
    fn summary_reports_the_spread() {
        let mut frames: Vec<f32> = vec![16.0; 99];
        frames.push(50.0);
        let s = summary(&mut frames);
        assert!(s.contains("frames 100") && s.contains("median 16.0") && s.contains("worst 50.0"), "{s}");
        assert_eq!(summary(&mut []), "no frames");
    }
}
