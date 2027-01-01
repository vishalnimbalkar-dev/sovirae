//! Isolated Phonon inference process (spec §5.1, §8.2), for Gradium's
//! Phonon checkpoints (`gradium/phonon-31m-en`) with precomputed voices.
//!
//! Inference is Gradium's `ptts` runtime. The desktop app starts this worker
//! with a fixed model, config, tokenizer, thread count, and sampling options,
//! sends one JSON request per line on stdin, and reads binary frames from
//! stdout. If inference hangs or crashes, the app kills the process and the
//! UI keeps running. The protocol is the Pocket TTS worker's, so the app
//! drives both the same way.
//!
//! Frame: u64 request id | u32 status | u32 length | payload (little-endian)
//!   status 0: `length` f32 samples of mono audio at the model's rate
//!   status 1: `length` bytes of UTF-8 error text
//!   status 2: ready (sent once after the model loads); payload is the
//!             UTF-8 name of the device in use (`CPU`)

use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use ptts::checkpoint::read_config;
use ptts::preprocess::Lang;
use ptts::synth::{DeviceKind, Quant, SpeechOptions, Synth, SynthBuilder};
use serde::Deserialize;

#[derive(Deserialize)]
struct Request {
    id: u64,
    text: String,
    /// Absolute path to a precomputed voice embedding (safetensors).
    voice: String,
    /// Fixed seed for reproducible output; random when absent.
    seed: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    temperature: f32,
    /// Text tokens per generated chunk; `None` keeps the runtime's default.
    max_tokens_per_chunk: Option<usize>,
}

impl Default for Options {
    fn default() -> Self {
        Self { temperature: 0.3, max_tokens_per_chunk: None }
    }
}

struct Worker {
    tts: Synth,
    options: Options,
    /// Voice files registered with the runtime, keyed by path.
    voices: HashSet<String>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let (Some(model), Some(config), Some(tokenizer)) =
        (arg("--model").map(PathBuf::from), arg("--config").map(PathBuf::from), arg("--tokenizer").map(PathBuf::from))
    else {
        eprintln!("usage: sovirae-phonon-worker --model <model.gguf> --config <config.json> --tokenizer <tokenizer.json> [--threads <n>] [--options <json>]");
        std::process::exit(2);
    };
    let threads = arg("--threads").and_then(|t| t.parse::<usize>().ok()).unwrap_or(2).max(1);
    // Sizes the global pool, so it must come before the first tensor op.
    xn::set_num_threads(threads);
    std::env::set_var("VECLIB_MAXIMUM_THREADS", threads.to_string());

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let options = match arg("--options").map(|o| serde_json::from_str::<Options>(&o)).transpose() {
        Ok(o) => o.unwrap_or_default(),
        Err(e) => {
            write_error(&mut out, 0, &format!("invalid model options: {e}"));
            std::process::exit(1);
        }
    };
    let mut worker = match Worker::load(&model, &config, &tokenizer, options) {
        Ok(w) => w,
        Err(e) => {
            write_error(&mut out, 0, &format!("The voice model could not be loaded: {e}"));
            std::process::exit(1);
        }
    };
    write_frame(&mut out, 0, 2, b"CPU");

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let req: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                write_error(&mut out, 0, &format!("invalid request: {e}"));
                continue;
            }
        };
        match worker.synthesize(&req) {
            Ok(samples) => {
                let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
                write_frame(&mut out, req.id, 0, &bytes);
            }
            Err(e) => write_error(&mut out, req.id, &e),
        }
    }
}

fn write_frame(out: &mut impl Write, id: u64, status: u32, payload: &[u8]) {
    let len = if status == 0 { payload.len() / 4 } else { payload.len() } as u32;
    let mut header = Vec::with_capacity(16);
    header.extend_from_slice(&id.to_le_bytes());
    header.extend_from_slice(&status.to_le_bytes());
    header.extend_from_slice(&len.to_le_bytes());
    // stdout carries protocol bytes only; a broken pipe means the app is gone.
    if out.write_all(&header).and_then(|_| out.write_all(payload)).and_then(|_| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn write_error(out: &mut impl Write, id: u64, message: &str) {
    write_frame(out, id, 1, message.as_bytes());
}

impl Worker {
    fn load(model: &Path, config: &Path, tokenizer: &Path, options: Options) -> Result<Self, String> {
        let config = read_config(config).map_err(|e| e.to_string())?;
        // English normalization reads numbers, amounts, and units aloud.
        let mut builder = SynthBuilder::new(config, model, Lang::En)
            .tokenizer_file(tokenizer)
            .device(DeviceKind::Cpu)
            .quant(quant_for(model))
            .temperature(options.temperature);
        if let Some(n) = options.max_tokens_per_chunk {
            builder = builder.max_tokens_per_chunk(n);
        }
        let tts = builder.build().map_err(|e| e.to_string())?;
        Ok(Self { tts, options, voices: HashSet::new() })
    }

    fn synthesize(&mut self, req: &Request) -> Result<Vec<f32>, String> {
        if !self.voices.contains(&req.voice) {
            self.tts
                .add_voice_file(&req.voice, Path::new(&req.voice))
                .map_err(|e| format!("voice file unreadable: {e}"))?;
            self.voices.insert(req.voice.clone());
        }
        let opts = SpeechOptions::default()
            .voice(req.voice.as_str())
            .temperature(self.options.temperature)
            .seed(req.seed.unwrap_or_else(seed));
        let mut audio = self.tts.say_with(&req.text, &opts).map_err(|e| e.to_string())?;
        limit_peak(&mut audio);
        Ok(audio)
    }
}

/// GGUF weights stay 8-bit on the CPU; anything else loads as f32.
fn quant_for(model: &Path) -> Quant {
    if model.extension().is_some_and(|e| e == "gguf") {
        Quant::Q80
    } else {
        Quant::F32
    }
}

/// The model occasionally overshoots full scale; scale such a segment down
/// rather than let playback clip.
fn limit_peak(audio: &mut [f32]) {
    const CEILING: f32 = 0.98;
    let peak = audio.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak > CEILING {
        let gain = CEILING / peak;
        audio.iter_mut().for_each(|s| *s *= gain);
    }
}

fn seed() -> u64 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    t.as_nanos() as u64 ^ (std::process::id() as u64) << 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_only_overshooting_segments() {
        let mut quiet = vec![0.5, -0.9];
        limit_peak(&mut quiet);
        assert_eq!(quiet, [0.5, -0.9]);
        let mut loud = vec![0.5, -1.4];
        limit_peak(&mut loud);
        assert!((loud[1] + 0.98).abs() < 1e-6 && (loud[0] - 0.35).abs() < 1e-6);
    }

    #[test]
    fn gguf_weights_stay_quantized() {
        assert_eq!(quant_for(Path::new("/m/model.q8.gguf")), Quant::Q80);
        assert_eq!(quant_for(Path::new("/m/model.safetensors")), Quant::F32);
    }

    #[test]
    fn options_default_and_parse() {
        let o: Options = serde_json::from_str(r#"{"temperature":0.5}"#).unwrap();
        assert_eq!((o.temperature, o.max_tokens_per_chunk), (0.5, None));
        let d: Options = serde_json::from_str("{}").unwrap();
        assert_eq!(d.temperature, 0.3);
    }
}
