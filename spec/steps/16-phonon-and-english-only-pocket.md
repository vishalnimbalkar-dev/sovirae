# Step 16 — Phonon and English-only Pocket TTS

[Spec index](../README.md) · [All steps](README.md)

**Requested on 2026-12-17.** Restore Gradium's Phonon model, which the Windows 0.1.1 build had but this codebase lost because it was never pushed. Keep a single Pocket TTS model and support English only.

**Dependency:** [Step 6](06-add-neural-models-and-resource-profiles.md) (model catalog, engine registry, workers).

## Checklist

- [x] Catalog: `pocket-tts-en` is the only Pocket TTS model; French, German, Spanish, Italian, Portuguese, and Dutch are removed.
- [x] Catalog: `phonon-31m-en` restored byte for byte from the catalog embedded in `Sovirae_0.1.1_x64-setup.exe` (same revisions, sizes, SHA-256, 37 voices).
- [x] Voices from a second repository (`voicesRepo`, `voicesRevision`), downloaded and verified like every other file.
- [x] `sovirae-phonon-worker`: Gradium's `ptts` 0.6.0 on `xn` 0.2.13 (the versions in the Windows build), q8 GGUF on the CPU, English text normalization, same frame protocol as the Pocket TTS worker.
- [x] `Family::Phonon` wired into the app (`engine_for`, `worker_for`) and bundled on macOS, Windows, and Linux.
- [x] Real install and synthesis on Linux (see Progress).
- [ ] Listened to by the user; voice quality accepted.
- [ ] Phonon built and checked on macOS and Windows.

## Progress

- 2026-12-17 — Recovered the Windows build's model list from the installer: Kokoro 82M, Pocket TTS English, and Phonon English (`gradium/phonon-31m-en` at 92741c5b, voices from `gradium/phonon-voices` at 0ee17205). The installer's Phonon worker was built from `workers/speakit-phonon-worker` with `ptts` 0.6.0 and took `--model <gguf> --config <config.json> --tokenizer <tokenizer.json>`; the new worker keeps that command line.
  - `crates/speakit-models`: `Family::Phonon`; `ModelSpec::voices_repo`/`voices_revision` and `voice_url`; the store downloads voices from there. Catalog test now requires exactly one Pocket model and English for every voice outside Kokoro.
  - `crates/speakit-tts/src/pocket.rs`: `PocketEngine::phonon` drives the Phonon worker through the same protocol; `PocketConfig::config_file` passes `--config`.
  - Example `phonon_bench` installs through the verified downloader and writes WAVs.
  - Measured on Linux (x86-64, 4 threads): install of all files from both repositories verified; cold first sentence about 1.1 s including worker start; warm RTF 0.115–0.127 (about 8× real time). Ignored test `end_to_end_phonon` plays through the session controller: first audio 1.3 s after a cold start, no errors. Phonon downloads and lists in the app's Voices screen.
  - Existing installs of the removed Pocket TTS languages are not deleted automatically; their folders stay under `<app data>/models/pocket-tts-<lang>/` until removed by hand.
