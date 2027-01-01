//! Plays Studio recordings and measures their loudness for the waveforms.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use speakit_audio::{Player, QueuedSegment};
use speakit_tts::resample::resample;

/// Loudness steps kept for each recording, enough for the widest waveform.
const PEAKS: usize = 240;

fn decode(wav: &[u8]) -> Result<(Vec<f32>, u32), String> {
    let mut reader = hound::WavReader::new(wav).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let samples: Result<Vec<f32>, _> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect(),
        hound::SampleFormat::Int => {
            let full = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader.samples::<i32>().map(|s| s.map(|s| s as f32 / full)).collect()
        }
    };
    let samples = samples.map_err(|e| e.to_string())?;
    let channels = spec.channels.max(1) as usize;
    let mono = if channels == 1 { samples } else { samples.iter().step_by(channels).copied().collect() };
    Ok((mono, spec.sample_rate))
}

/// The loudest sample of each step, scaled so the loudest step is 1.
pub fn peaks(wav: &[u8]) -> Result<Vec<f32>, String> {
    let (samples, _) = decode(wav)?;
    let step = samples.len().div_ceil(PEAKS).max(1);
    let mut out: Vec<f32> = samples.chunks(step).map(|c| c.iter().fold(0.0f32, |a, s| a.max(s.abs()))).collect();
    let top = out.iter().fold(0.0f32, |a, v| a.max(*v));
    if top > 0.0 {
        out.iter_mut().for_each(|v| *v /= top);
    }
    Ok(out)
}

/// Recordings being played one after another.
pub struct Playback {
    player: Player,
    cancelled: AtomicBool,
    /// The recording that could not be read.
    unreadable: OnceLock<usize>,
}

/// Where the sound is: which recording, and how far into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    At { recording: usize, ms: f32 },
    Starting,
    Finished,
    /// Everything before this recording was played; it could not be read.
    Unreadable(usize),
    /// The output device went away.
    Lost,
}

impl Playback {
    /// Opens the output device; may block, so not for the main thread.
    pub fn open(volume: f32) -> Result<Arc<Self>, String> {
        let player = Player::new().map_err(|e| e.to_string())?;
        player.set_volume(volume);
        player.set_paused(false);
        Ok(Arc::new(Self { player, cancelled: AtomicBool::new(false), unreadable: OnceLock::new() }))
    }

    /// Adds the recordings in order, reading each one when it is its turn.
    /// One that cannot be read ends the sound there.
    pub fn feed(&self, recordings: &[usize], read: impl Fn(usize) -> Result<Vec<u8>, String>) {
        for &id in recordings {
            if self.cancelled.load(Ordering::Relaxed) {
                return;
            }
            match read(id).and_then(|wav| decode(&wav)) {
                Ok((samples, rate)) => {
                    let samples = resample(&samples, rate, self.player.sample_rate());
                    self.player.append(QueuedSegment { id, samples: samples.into(), start: 0 });
                }
                Err(e) => {
                    log::error!("studio: recording {id} could not be read: {e}");
                    let _ = self.unreadable.set(id);
                    break;
                }
            }
        }
        self.player.end_stream();
    }

    pub fn set_paused(&self, paused: bool) {
        self.player.set_paused(paused);
    }

    pub fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    pub fn place(&self) -> Place {
        let s = self.player.status();
        if s.device_lost {
            return Place::Lost;
        }
        if s.finished {
            return self.unreadable.get().map_or(Place::Finished, |id| Place::Unreadable(*id));
        }
        match s.position {
            Some(p) => Place::At { recording: p.segment, ms: p.offset as f32 * 1000.0 / self.player.sample_rate() as f32 },
            None => Place::Starting,
        }
    }

    /// Silences the sound and stops reading further recordings.
    pub fn stop(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.player.set_paused(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(samples: &[i16]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec { channels: 1, sample_rate: 24_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::new(&mut out, spec).unwrap();
        samples.iter().for_each(|s| w.write_sample(*s).unwrap());
        w.finalize().unwrap();
        out.into_inner()
    }

    #[test]
    fn peaks_show_loud_and_quiet_parts() {
        let mut samples = vec![0i16; 24_000];
        samples[12_000..].fill(16_000);
        let p = peaks(&wav(&samples)).unwrap();
        assert!(p.len() <= PEAKS && p[0] == 0.0 && *p.last().unwrap() == 1.0);
        assert!(peaks(b"not audio").is_err());
        assert_eq!(peaks(&wav(&[0; 10])).unwrap(), [0.0; 10]);
    }

    /// Silent, but it opens the real output device: run it by hand.
    #[test]
    #[ignore = "opens the audio device"]
    fn playing_follows_the_clock_and_pauses() {
        let second = wav(&[8_000; 24_000]);
        let p = Playback::open(0.0).unwrap();
        p.feed(&[4, 7], |_| Ok(second.clone()));
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        wait(600);
        let Place::At { recording: 4, ms } = p.place() else { panic!("{:?}", p.place()) };
        assert!((300.0..800.0).contains(&ms), "{ms}");
        p.set_paused(true);
        wait(150);
        let held = p.place();
        wait(300);
        assert_eq!(p.place(), held);
        p.set_paused(false);
        wait(800);
        assert!(matches!(p.place(), Place::At { recording: 7, .. }), "{:?}", p.place());
        wait(1200);
        assert_eq!(p.place(), Place::Finished);
    }

    /// Silent, but it opens the real output device: run it by hand.
    #[test]
    #[ignore = "opens the audio device"]
    fn a_broken_recording_is_reported_after_the_good_ones() {
        let good = wav(&[8_000; 12_000]);
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let p = Playback::open(0.0).unwrap();
        p.feed(&[0, 1, 2], |i| if i == 1 { Ok(b"broken".to_vec()) } else { Ok(good.clone()) });
        wait(250);
        assert!(matches!(p.place(), Place::At { recording: 0, .. } | Place::Starting), "{:?}", p.place());
        wait(1200);
        assert_eq!(p.place(), Place::Unreadable(1));
        let p = Playback::open(0.0).unwrap();
        p.feed(&[3], |_| Err("gone".into()));
        wait(600);
        assert_eq!(p.place(), Place::Unreadable(3));
    }
}
