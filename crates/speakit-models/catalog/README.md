# Model catalog

`models.json` lists every downloadable voice model. The app shows each entry
on the Voices screen with Download, Use it, and Delete.

## Adding a Hugging Face model

1. Pin a full 40-character commit (`revision`); never use `main`.
2. For every file, record its exact `bytes` and `sha256`. Hugging Face's API
   returns both as LFS metadata:
   `https://huggingface.co/api/models/<repo>/tree/<revision>/<folder>`
3. Pick a unique `voicePrefix`. Voice IDs become `<voicePrefix>:<voice id>`.
4. List each voice with `language` (BCP-47, e.g. `en-US` or `fr`) and
   `gender` (`female`, `male`, or omit when the provider does not say). When
   a voice was made from a recording under another license than the model,
   record it in the voice's `license` (SPDX ID, or `unverified`).
5. Set `family` to an engine the app already has (`kokoro`, `pocket`,
   `phonon`). A new
   family also needs an adapter in `crates/speakit-tts`, a worker, and match
   arms in `crates/speakit-app/src/models.rs` (`engine_for` and `worker_for`).
   Files every artifact needs (a tokenizer) go in the model's `files`;
   engine settings go in `options`, which the worker receives as JSON.
6. Run `cargo test -p speakit-models`; it rejects duplicate IDs or prefixes,
   unpinned revisions, and malformed hashes.

7. If the model understands script markers of its own (for example
   `[laugh]` in models trained with non-verbal tags), list them in
   `features` (`id`, `label`, `description`, `example`). The Studio shows
   them and passes them to the worker unchanged; every other bracketed
   marker is removed before synthesis.

Record the model's license and link it in `licenseUrl`. Do not add a model
before its engine license and voice licenses are reviewed (spec §7.1).

## Pocket TTS

`pocket-tts-en` is Kyutai's English 6-layer model (`languages/english`, the
same weights as `english_2026-09`) from
`kyutai/pocket-tts-without-voice-cloning` (ungated, CC-BY-4.0), with its
tokenizer and all 27 predefined voices. It is the only Pocket TTS entry:
the French, German, Spanish, Italian, Portuguese, and Dutch models (added
2026-10-04) were removed on 2026-12-17 at the user's request (English only).
The worker still applies per-language text rules (`removeSemicolons`,
`replaceCharacters`, from `pocket_tts/config/<language>.yaml`) when a
model's `options` carry them. The 24-layer variants are not listed.

Voice genders are set only for the VCTK speakers, whose dataset documents
them. Voice licenses come from the kyutai/tts-voices card and the
reference's `_ORIGINS_OF_PREDEFINED_VOICES`: `cosette` (Expresso) and `jean`
(EARS) are CC-BY-NC-4.0, and the sources of `juergen` and `rafael` are not
documented. Resolve both before public distribution.

## Phonon

`phonon-31m-en` is Gradium's Phonon 31M English model (Apache-2.0), built on
Pocket TTS, from `gradium/phonon-31m-en` at revision 92741c5b. It ships the
`q8` GGUF weights (`model.q8.gguf`, about 65 MB) with the checkpoint's
`config.json` and `tokenizer.json` in `files`. Its 37 voices (12 American,
13 British, 12 character voices) are precomputed embeddings from a separate
repository, `gradium/phonon-voices` at revision 0ee17205, named by
`voicesRepo` and `voicesRevision`; the downloader fetches voice files from
there and everything else from `repo`. The worker
(`sovirae-phonon-worker`) runs Gradium's `ptts` 0.6 runtime with English
text normalization, so numbers, amounts, and units are read as spoken. The
Phonon 40M models are CC-BY-NC-4.0 and gated, and are not listed.
