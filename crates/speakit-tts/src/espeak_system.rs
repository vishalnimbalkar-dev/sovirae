//! Linux system voices through the `espeak-ng` command, the speech engine
//! most distributions ship (and the one speech-dispatcher uses by default).
//! It renders offline to a WAV file, which is resampled to the output rate.
//! The same espeak-ng also serves as Kokoro's phonemizer.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use crate::espeak::Phonemizer;
use crate::{resample::resample, CancelToken, Engine, Pcm, TtsError, VoiceInfo};

/// eSpeak NG's own female variant, applied with `<language>+f3`.
const FEMALE_VARIANT: &str = "+f3";

/// Languages whose voice is offered first, in this order.
const RECOMMENDED: &[&str] = &["en-us", "en-gb"];

pub struct EspeakEngine {
    espeak: Option<Phonemizer>,
    voices: OnceLock<Vec<VoiceInfo>>,
    counter: AtomicU64,
}

impl EspeakEngine {
    pub fn new() -> Self {
        let espeak = Phonemizer::find();
        if espeak.is_none() {
            log::warn!("espeak-ng was not found; install it (e.g. `sudo apt install espeak-ng`) for system voices");
        }
        Self { espeak, voices: OnceLock::new(), counter: AtomicU64::new(0) }
    }

    fn temp_path(&self) -> PathBuf {
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("sovirae-espeak-{}-{n}.wav", std::process::id()))
    }

    fn list(&self) -> Vec<VoiceInfo> {
        let Some(espeak) = &self.espeak else { return Vec::new() };
        let out = match espeak.command().arg("--voices").stdout(Stdio::piped()).stderr(Stdio::null()).output() {
            Ok(out) if out.status.success() => out,
            Ok(_) | Err(_) => {
                log::warn!("espeak-ng could not list its voices");
                return Vec::new();
            }
        };
        voices_from_listing(&String::from_utf8_lossy(&out.stdout))
    }
}

impl Default for EspeakEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Turns `espeak-ng --voices` output into voices: one per language, plus a
/// female variant of each, recommended languages first.
pub fn voices_from_listing(listing: &str) -> Vec<VoiceInfo> {
    let mut seen = std::collections::HashSet::new();
    let mut voices = Vec::new();
    for (language, gender, name) in listing.lines().filter_map(parse_voice_line) {
        if !seen.insert(language.clone()) {
            continue;
        }
        let rank = RECOMMENDED.iter().position(|r| *r == language);
        let tag = bcp47(&language);
        voices.push((
            rank,
            VoiceInfo {
                id: language.clone(),
                name: name.clone(),
                language: tag.clone(),
                gender,
                model: "system".into(),
                engine: "System voice".into(),
                recommended: rank.is_some(),
                approximate_pronunciation: false,
            },
        ));
        voices.push((
            rank,
            VoiceInfo {
                id: format!("{language}{FEMALE_VARIANT}"),
                name: format!("{name} (female)"),
                language: tag,
                gender: Some("female".into()),
                model: "system".into(),
                engine: "System voice".into(),
                recommended: false,
                approximate_pronunciation: false,
            },
        ));
    }
    voices.sort_by(|(ra, a), (rb, b)| {
        let rank = |r: &Option<usize>| r.unwrap_or(usize::MAX);
        rank(ra).cmp(&rank(rb)).then(b.recommended.cmp(&a.recommended)).then(a.name.cmp(&b.name))
    });
    voices.into_iter().map(|(_, v)| v).collect()
}

/// Parses one line of `espeak-ng --voices`, e.g.
/// ` 5  en-us           --/M      English_(America)  gmw/en-US   (en 10)`,
/// into (language, gender, display name).
pub fn parse_voice_line(line: &str) -> Option<(String, Option<String>, String)> {
    let mut cols = line.split_whitespace();
    cols.next()?.parse::<u32>().ok()?; // priority; skips the header
    let language = cols.next()?.to_string();
    let gender = match cols.next()?.rsplit('/').next()? {
        "M" => Some("male".to_string()),
        "F" => Some("female".to_string()),
        _ => None,
    };
    let name = cols.next()?.replace('_', " ");
    Some((language, gender, name))
}

/// eSpeak's lower-case language names as BCP-47 tags: `en-us` → `en-US`,
/// `cmn-latn-pinyin` → `cmn-Latn-pinyin`.
fn bcp47(language: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut private = false;
    for (i, part) in language.split('-').enumerate() {
        private |= part == "x";
        let p = if i == 0 || private {
            part.to_string()
        } else if part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            part.to_ascii_uppercase()
        } else if part.len() == 4 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut c = part.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        } else {
            part.to_string()
        };
        out.push(p);
    }
    out.join("-")
}

/// espeak-ng reads `[[ … ]]` as phoneme input; page text must never control
/// the engine, so break those delimiters apart.
fn neutralize_commands(text: &str) -> String {
    text.replace("[[", "[ [").replace("]]", "] ]")
}

impl Engine for EspeakEngine {
    fn id(&self) -> &'static str {
        "linux-system"
    }

    fn device(&self) -> &'static str {
        "CPU"
    }

    fn voices(&self) -> Result<Vec<VoiceInfo>, TtsError> {
        Ok(self.voices.get_or_init(|| self.list()).clone())
    }

    fn max_segment_chars(&self) -> usize {
        400
    }

    fn synthesize(&self, text: &str, voice: &str, sample_rate: u32, cancel: &CancelToken) -> Result<Pcm, TtsError> {
        if cancel.is_cancelled() {
            return Err(TtsError::Cancelled);
        }
        let espeak = self.espeak.as_ref().ok_or(TtsError::Unsupported)?;
        let path = self.temp_path();
        // Plain text only: no SSML (`-m`) and UTF-8 input (`-b 1`).
        let mut child = espeak
            .command()
            .args(["-b", "1", "-v", voice, "-w"])
            .arg(&path)
            .arg("--stdin")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| TtsError::Engine(format!("espeak-ng could not start: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(neutralize_commands(text).as_bytes());
        }

        let status = loop {
            if cancel.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&path);
                return Err(TtsError::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(TtsError::Engine(e.to_string())),
            }
        };

        if !status.success() {
            let mut err = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut err);
            }
            let _ = std::fs::remove_file(&path);
            if err.contains("voice does not exist") {
                return Err(TtsError::UnknownVoice(voice.to_string()));
            }
            return Err(TtsError::Engine(err.trim().to_string()));
        }

        let pcm = std::fs::File::open(&path)
            .map_err(|e| TtsError::Engine(e.to_string()))
            .and_then(|f| crate::pcm_from_wav(std::io::BufReader::new(f)));
        let _ = std::fs::remove_file(&path);
        let pcm = pcm?;
        Ok(Pcm { samples: resample(&pcm.samples, pcm.sample_rate, sample_rate), sample_rate })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = "\
Pty Language       Age/Gender VoiceName          File                 Other Languages
 5  af              --/M      Afrikaans          gmw/af
 5  en-gb           --/M      English_(Great_Britain) gmw/en            (en 2)
 5  en-us           --/M      English_(America)  gmw/en-US            (en 3)
 5  cmn-latn-pinyin --/M      Chinese_Pinyin     sit/cmn-Latn-pinyin
 5  yue             --/M      Chinese_(Cantonese) sit/yue
 5  yue             --/M      Chinese_(Cantonese_latin_jyutping) sit/yue-Latn-jyutping
";

    #[test]
    fn parses_voice_lines() {
        assert_eq!(
            parse_voice_line(" 5  en-us           --/M      English_(America)  gmw/en-US            (en 3)"),
            Some(("en-us".into(), Some("male".into()), "English (America)".into()))
        );
        assert_eq!(parse_voice_line("Pty Language       Age/Gender VoiceName"), None);
        assert_eq!(parse_voice_line(""), None);
    }

    #[test]
    fn lists_each_language_once_with_a_female_variant() {
        let voices = voices_from_listing(LISTING);
        let ids: Vec<&str> = voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(&ids[..4], ["en-us", "en-us+f3", "en-gb", "en-gb+f3"]);
        assert_eq!(voices.len(), 10, "duplicate yue listed once");
        assert!(voices[0].recommended && !voices[1].recommended);
        assert_eq!(voices[1].gender.as_deref(), Some("female"));
        assert_eq!(voices[0].language, "en-US");
        assert!(voices.iter().any(|v| v.language == "cmn-Latn-pinyin"));
        assert!(voices.iter().all(|v| !v.id.contains(':')), "system IDs never look like model voices");
    }

    #[test]
    fn neutralizes_phoneme_input() {
        assert_eq!(neutralize_commands("a [[h@'loU]] b"), "a [ [h@'loU] ] b");
    }

    #[test]
    #[ignore = "invokes the real espeak-ng"]
    fn synthesizes_offline() {
        let e = EspeakEngine::new();
        let voice = e.voices().unwrap().into_iter().next().expect("espeak-ng installed");
        assert_eq!(voice.id, "en-us");
        let pcm = e.synthesize("Hello world.", &voice.id, 48_000, &CancelToken::default()).unwrap();
        assert_eq!(pcm.sample_rate, 48_000);
        assert!(pcm.duration_ms() > 300);
        assert!(matches!(
            e.synthesize("Hi.", "nonexistent", 48_000, &CancelToken::default()),
            Err(TtsError::UnknownVoice(_))
        ));
    }
}
