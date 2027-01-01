//! Data-driven model catalog (spec §7.4).
//!
//! Models live in `catalog/models.json`. Adding a Hugging Face model whose
//! family is already supported is a catalog entry: pin the revision, list
//! every file with its exact byte size and SHA-256, and describe its voices.
//! A new family also needs an engine adapter in `speakit-tts`.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

const CATALOG_JSON: &str = include_str!("../catalog/models.json");

/// Engine adapters that exist in this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Family {
    Kokoro,
    Pocket,
    /// Gradium's Phonon, run by its `ptts` runtime.
    Phonon,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSpec {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub id: String,
    pub label: String,
    pub description: String,
    pub file: FileSpec,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSpec {
    pub id: String,
    pub label: String,
    /// BCP-47 tag such as `en-US`.
    pub language: String,
    /// `female`, `male`, or absent when the provider does not say.
    pub gender: Option<String>,
    /// Phonemizer language (an espeak-ng voice such as `en-us` or `cmn`),
    /// for families that phonemize text.
    #[serde(default)]
    pub g2p: String,
    /// `approximate` when this build's phonemizer is not the model's
    /// reference pipeline for the language.
    pub pronunciation: Option<String>,
    /// License of the recording the voice was made from, when it differs
    /// from the model's (SPDX ID, or `unverified`).
    pub license: Option<String>,
    pub file: FileSpec,
}

/// A script marker the model itself understands, such as `[laugh]`
/// for models trained with non-verbal tags. The Studio lists them and
/// passes them through to the engine unchanged.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureSpec {
    /// The word inside the brackets, e.g. `laugh`.
    pub id: String,
    pub label: String,
    pub description: String,
    /// How to write it in a script, e.g. `[laugh]`.
    pub example: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: String,
    pub name: String,
    pub family: Family,
    /// Voice IDs of this model are `<voicePrefix>:<voice id>`.
    pub voice_prefix: String,
    pub description: String,
    pub repo: String,
    pub revision: String,
    /// Repository the voice files come from, when it is not `repo`
    /// (Phonon publishes its voices separately).
    pub voices_repo: Option<String>,
    /// Commit of `voices_repo`; required with it.
    pub voices_revision: Option<String>,
    pub license: String,
    pub license_url: String,
    pub card_url: String,
    /// Sample rate of the waveform the model produces.
    pub sample_rate: u32,
    /// External tools the family needs, e.g. `espeak-ng`.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Files every artifact needs, e.g. a tokenizer.
    #[serde(default)]
    pub files: Vec<FileSpec>,
    /// Engine settings for this model, passed to its worker as JSON.
    #[serde(default)]
    pub options: serde_json::Map<String, serde_json::Value>,
    pub artifacts: Vec<Artifact>,
    pub voices: Vec<VoiceSpec>,
    /// Script markers this model honours (none for models that read plain
    /// text; the Studio then offers only app-level markers such as pauses).
    #[serde(default)]
    pub features: Vec<FeatureSpec>,
}

impl ModelSpec {
    pub fn url(&self, path: &str) -> String {
        format!("https://huggingface.co/{}/resolve/{}/{}", self.repo, self.revision, path)
    }

    /// Download URL of a voice file, from the voices repository if the
    /// model has one.
    pub fn voice_url(&self, path: &str) -> String {
        match (&self.voices_repo, &self.voices_revision) {
            (Some(repo), Some(revision)) => format!("https://huggingface.co/{repo}/resolve/{revision}/{path}"),
            _ => self.url(path),
        }
    }

    pub fn voices_bytes(&self) -> u64 {
        self.voices.iter().map(|v| v.file.bytes).sum()
    }

    pub fn artifact(&self, id: &str) -> Option<&Artifact> {
        self.artifacts.iter().find(|a| a.id == id)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogFile {
    schema_version: u32,
    models: Vec<ModelSpec>,
}

/// Every downloadable model in this build.
pub fn models() -> &'static [ModelSpec] {
    static CATALOG: OnceLock<Vec<ModelSpec>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let file: CatalogFile = serde_json::from_str(CATALOG_JSON).expect("models.json is valid");
        assert_eq!(file.schema_version, 1, "unsupported catalog schema");
        file.models
    })
}

pub fn find(id: &str) -> Option<&'static ModelSpec> {
    models().iter().find(|m| m.id == id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn catalog_is_well_formed() {
        let models = models();
        assert!(!models.is_empty());
        let mut ids = HashSet::new();
        let mut prefixes = HashSet::new();
        for m in models {
            assert!(ids.insert(&m.id), "duplicate model id {}", m.id);
            assert!(prefixes.insert(&m.voice_prefix), "duplicate voice prefix {}", m.voice_prefix);
            assert!(!m.voice_prefix.contains(':') && !m.voice_prefix.is_empty());
            assert_eq!(m.revision.len(), 40, "{}: pin a full commit", m.id);
            assert_eq!(m.voices_repo.is_some(), m.voices_revision.is_some(), "{}: voices repo needs a revision", m.id);
            if let Some(r) = &m.voices_revision {
                assert_eq!(r.len(), 40, "{}: pin a full voices commit", m.id);
            }
            assert!(!m.artifacts.is_empty() && !m.voices.is_empty(), "{}", m.id);
            let files = m.artifacts.iter().map(|a| &a.file).chain(&m.files).chain(m.voices.iter().map(|v| &v.file));
            for f in files {
                assert_eq!(f.sha256.len(), 64, "{}", f.path);
                assert!(f.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", f.path);
                assert!(f.bytes > 0, "{}", f.path);
                assert!(!f.path.contains(".."), "{}", f.path);
            }
            let mut voice_ids = HashSet::new();
            // Support files land next to the model file, so names must differ.
            let mut names: Vec<&str> = m.files.iter().map(|f| f.path.rsplit('/').next().unwrap()).collect();
            names.extend(m.artifacts.iter().map(|a| a.file.path.rsplit('/').next().unwrap()));
            assert_eq!(names.len(), names.iter().collect::<HashSet<_>>().len(), "{}: file names collide", m.id);
            for v in &m.voices {
                assert!(voice_ids.insert(&v.id), "{}: duplicate voice {}", m.id, v.id);
                // BCP-47: a language, optionally with a region (`en`, `en-US`).
                let (lang, region) = v.language.split_once('-').unwrap_or((&v.language, "US"));
                assert!(matches!(lang.len(), 2 | 3) && lang.chars().all(|c| c.is_ascii_lowercase()), "{}: {}", m.id, v.language);
                assert!(region.len() == 2 && region.chars().all(|c| c.is_ascii_uppercase()), "{}: {}", m.id, v.language);
                assert!(matches!(v.gender.as_deref(), None | Some("female") | Some("male")));
                if m.family == Family::Kokoro {
                    assert!(!v.g2p.is_empty(), "{}: {} needs a phonemizer language", m.id, v.id);
                }
                assert!(matches!(v.pronunciation.as_deref(), None | Some("approximate")));
                if let Some(l) = &v.license {
                    assert!(!l.is_empty() && !l.contains(' '), "{}: {} license {l}", m.id, v.id);
                }
            }
            if m.family == Family::Pocket {
                assert_eq!(m.files.len(), 1, "{}: needs its tokenizer", m.id);
                assert!(m.files[0].path.ends_with("tokenizer.json"), "{}", m.id);
                assert!(m.voices.iter().all(|v| v.file.path.ends_with(".safetensors")), "{}", m.id);
            }
        }
        let k = find("kokoro-82m-v1.0").unwrap();
        assert_eq!(k.voice_prefix, "kokoro");
        assert!(k.voices.iter().any(|v| v.id == "af_heart" && v.gender.as_deref() == Some("female")));
        // Every published Kokoro voice is listed, not only English ones.
        assert_eq!(k.voices.len(), 55);
        for id in ["am_echo", "am_eric", "ef_dora", "jf_alpha", "zf_xiaoxiao", "hf_alpha", "pm_alex"] {
            assert!(k.voices.iter().any(|v| v.id == id), "missing {id}");
        }

        // Pocket TTS: English only (2026-12-17, user request), one model with
        // Kyutai's 27 voices, Kyutai's default voice first.
        let pocket: Vec<_> = models.iter().filter(|m| m.family == Family::Pocket).collect();
        assert_eq!(pocket.len(), 1);
        let en = find("pocket-tts-en").unwrap();
        assert_eq!(en.family, Family::Pocket);
        assert_eq!(en.voice_prefix, "pocket-en");
        assert_eq!(en.voices.len(), 27);
        assert_eq!(en.voices[0].id, "alba");
        assert!(en.voices.iter().all(|v| v.language == "en" && v.license.is_some()));
        // Recordings from non-commercial datasets are marked as such.
        for id in ["cosette", "jean"] {
            assert_eq!(en.voices.iter().find(|v| v.id == id).unwrap().license.as_deref(), Some("CC-BY-NC-4.0"));
        }
        assert_eq!(en.voice_url("a.safetensors"), en.url("a.safetensors"));

        // Phonon 31M English: q8 GGUF weights with their config and
        // tokenizer; voices come from Gradium's separate voices repository.
        let p = find("phonon-31m-en").unwrap();
        assert_eq!(p.family, Family::Phonon);
        assert_eq!(p.voice_prefix, "phonon-en");
        assert_eq!(p.license, "Apache-2.0");
        let support: Vec<&str> = p.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(support, ["config.json", "tokenizer.json"]);
        assert_eq!(p.artifacts.len(), 1);
        assert!(p.artifacts[0].file.path.ends_with(".gguf"));
        assert_eq!(p.voices.len(), 37);
        assert!(p.voices.iter().all(|v| v.language.starts_with("en") && v.file.path.ends_with(".safetensors")));
        assert!(p.voice_url(&p.voices[0].file.path).starts_with("https://huggingface.co/gradium/phonon-voices/resolve/0ee17205"));
        assert!(p.url("config.json").starts_with("https://huggingface.co/gradium/phonon-31m-en/resolve/92741c5b"));

        // English only: every downloadable voice outside Kokoro is English.
        assert!(models.iter().filter(|m| m.family != Family::Kokoro).flat_map(|m| &m.voices).all(|v| v.language.starts_with("en")));
    }
}
