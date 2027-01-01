# Sovirae

Read-aloud for your computer: Markdown files, docs, blog posts, emails, or any
text you copy or select, spoken by an AI voice that runs entirely on your own
machine. Nothing leaves your device.

For Ubuntu and other Linux desktops. The same code is meant for macOS and
Windows, but has not been run there yet; see [where it stands](#where-it-stands).
There are no downloads yet: [build it](#build-it) on your own computer.

## Why I built it

I built Sovirae because of how I work. While coding and researching, AI tools
hand me long answers as Markdown files, and on top of that there are blogs,
docs, and emails I want to get through. Reading all of it properly takes deep
focus, and often I need to do something else at the same time. So I made an
app that reads it to me: paste a Markdown file, select a paragraph in the
browser, or copy an email, and a local AI voice reads it while I keep
working. Markdown syntax is stripped, so headings, links, and code marks are
not read out as symbols.

## Screenshots

**Read.** Paste or type text and listen. The sentence being read is marked,
and voice, speed, volume, performance, and text size sit beside the text.

![Read screen](docs/screenshots/read.png)

**Floating player.** Stays above other windows while you work, without taking
the keyboard: pause, skip ten seconds, change speed without changing pitch.

![Floating player](docs/screenshots/player.png)

**Listening view.** The text large and in the voice's own colours.

![Listening view](docs/screenshots/listening.png)

**Voices.** System voices out of the box; download Kokoro, Pocket TTS, or
Phonon once and use them offline. Every voice has its own shape and colours,
which the whole app takes on.

![Voices screen](docs/screenshots/voices.png)

**Studio.** Turn a script into a recording, paragraph by paragraph, and
export it as WAV.

![Studio screen](docs/screenshots/studio.png)

**Settings.** Always at the bottom of the sidebar, with a search.

![Settings screen](docs/screenshots/settings.png)

## What it does

- **Reads anything you give it.** Paste text, press a global shortcut to read
  the clipboard, or use the Chrome extension to read a selection or a block
  you pick on any page. Markdown is cleaned up before it is spoken.
- **Runs locally.** macOS and Windows system voices work immediately; on
  Linux the system voices come from eSpeak NG. Kokoro-82M
  (55 voices, 8 languages), Kyutai Pocket TTS English (27 voices), and
  Gradium Phonon English (37 voices, reads numbers and amounts naturally)
  download once from inside the app and then run on your CPU, or Kokoro on
  the GPU on Apple Silicon and NVIDIA.
- **Stays out of your way.** A floating player with global shortcuts, a menu
  bar icon, and resource profiles that keep the rest of the machine
  responsive: capped inference threads, below-normal worker priority, and the
  voice model unloaded after a few idle minutes.
- **Reads the way you want.** Speed from 0.5× to 3× with natural pitch,
  sentence snapping, a voice per language for web pages, and pronunciation
  rules for names and acronyms.
- **Studio.** Script projects with iterations, their own voice, pauses and
  approximate expressions, a prompt you can give ChatGPT or Claude to improve
  the script, and WAV export of the first part or the whole recording.

## Where it stands

| System | State |
|---|---|
| Ubuntu 26.04 (GNOME) | Works; checked with `npm run gate` and the other checks in `desktop/bench/` |
| Fedora | The `.rpm` is made, not tried |
| macOS, Windows | The code type-checks; never run |

What is checked and what is not is listed in
[the step file](spec/steps/17-move-to-gpui.md).

## How it works

One Rust program: the interface is drawn with
[GPUI](https://github.com/zed-industries/gpui), the toolkit of the Zed editor,
without a web view. Each neural model runs in its own worker process (ONNX Runtime for Kokoro, a Rust port of Kyutai's model on
Candle for Pocket TTS, Gradium's `ptts` runtime for Phonon), so a crash or a hang never takes the app down and
cancelling a reading is immediate. A session controller owns the sentence
index and the audio schedule: the first sentence is synthesized first, the
rest a bounded distance ahead of playback. The product spec lives in
[`spec/`](spec/README.md); progress is tracked in the step files there.

## Build it

```bash
npm run package
```

builds the app and its voice helpers and puts what this computer can make into
`build/`:

```
build/linux/sovirae_<version>_amd64.deb      on Linux, with an .rpm when cargo-generate-rpm is there
build/macos/Sovirae.app, .dmg, .zip          on a Mac
build/windows/  installer and portable zip   on Windows, with cargo-packager
build/ext/                                   the Chrome extension, for Load unpacked
build/Sovirae_<version>_chrome-extension.zip the same, zipped for the Chrome Web Store
```

On Ubuntu, install it with `sudo apt install ./build/linux/sovirae_<version>_amd64.deb`.
It replaces Sovirae 0.1.1 and keeps its settings, voices, and Chrome connection.
At the first start the desktop asks twice whether Sovirae may have global
shortcuts: once for those that always work, once for those used while reading.

Nothing is signed with a developer certificate, so macOS and Windows warn at
the first start.

### What you need

| System | Install |
|---|---|
| All | Rust (stable, 1.100 or newer, from rustup.rs) and Node.js 22+ |
| Ubuntu, Debian | `sudo apt install build-essential pkg-config dpkg-dev zip libfontconfig-dev libwayland-dev libxkbcommon-dev libxcb1-dev libxkbcommon-x11-dev libvulkan1 libasound2-dev espeak-ng` |
| macOS 13+ | Xcode (the full one, for its Metal tools) and `brew install espeak-ng` |
| Windows 10 1803+ | Visual Studio Build Tools with "Desktop development with C++", and `cargo install cargo-packager --locked` |

On Wayland, Sovirae's windows run through XWayland, because GNOME lets no
Wayland window stay above others. Its shortcuts come from the desktop's own
shortcut service.

On Windows, Kokoro can use an NVIDIA GPU once `npm run fetch:cuda` has
downloaded NVIDIA's libraries (~950 MB; about 1.3 GB more in the installer).
`npm run package -- --no-gpu` leaves them out.

Neural voices are not part of the packages; download them in the app under
Voices.

## Studio

The Studio screen turns a script into a downloadable recording. Create a
project, paste a script, choose a model and voice for it, and generate the
first part. Listen, accept, and the remaining paragraphs are generated.
Scripts can use `[pause]`, `[pause 2s]`, and expressions such as `[laugh]`
or `[clear throat]`, which every voice approximates with a spoken sound; a
model that understands its own tags (listed under `features` in the catalog)
shows them next to the editor instead. "Copy prompt" produces a prompt for
ChatGPT or Claude that only uses those markers. Projects and their WAV files
live in the app data folder under `studio/`.

## Logs

Warnings and errors (voice engine failures, GPU fallback reasons, download
and bridge problems) are written to `sovirae.log` in the app's log folder:
`~/Library/Logs/com.sovirae.desktop/` on macOS,
`%LOCALAPPDATA%\com.sovirae.desktop\logs\` on Windows, and
`~/.local/share/com.sovirae.desktop/logs/` on Linux. The file is capped
at 2 MB and one previous copy is kept.

## Everyday commands

| Task | Command |
|---|---|
| Run in development, beside the installed app and with settings of its own | `npm run dev` |
| Run all tests (app, logic, workers, extension) | `npm test` |
| Check the player, focus, and shortcuts on a private GNOME desktop | `npm run gate` |
| Check shortcuts, tray, windows, login, log, and Chrome the same way | `python3 desktop/bench/system.py` |
| Make the packages | `npm run package` |
| Download the NVIDIA GPU libraries for Windows builds | `npm run fetch:cuda` |

Longer checks that play audio or need a downloaded model are opt-in:

```bash
cargo test -p speakit-app -- --ignored      # real playback, including Kokoro, Pocket TTS, and Phonon
python3 scripts/check-bridge.py             # Chrome bridge, 22 checks (extension must be allowed)
cargo run --release -p speakit-tts --example kokoro_bench -- \
  "$HOME/Library/Application Support/com.sovirae.desktop/models" fp32 /tmp/kokoro-wav
cargo run --release -p speakit-tts --example pocket_bench -- \
  "$HOME/Library/Application Support/com.sovirae.desktop/models" /tmp/pocket-wav
cargo run --release -p speakit-tts --example phonon_bench -- \
  "$HOME/Library/Application Support/com.sovirae.desktop/models" /tmp/phonon-wav
```

## Chrome extension

1. Start Sovirae once so it registers its connection with Chrome, Edge, Brave,
   Chromium, Vivaldi, and Arc.
2. Open `chrome://extensions`, turn on **Developer mode**, choose **Load
   unpacked**, and select `build/ext` (or Sovirae › Settings › Chrome › Show folder).
   In development you can load [`ext/`](ext/) directly.
3. Select text and press **⌥⇧S**, right-click › **Read with Sovirae**, or hold
   **Option** to pick part of a page. Allow Chrome the first time Sovirae asks.

The extension ID is fixed at `jhbbmlhbjhjdepmaebpniefhaoljfgoe` by the `key` in
`ext/manifest.json`. The matching private key (only needed to pack a `.crx`) is
kept outside the repository in
`~/Library/Application Support/com.sovirae.desktop/keys/`.

## Layout

| Path | What |
|---|---|
| `desktop/` | The app: windows, screens, player, tray, shortcuts (GPUI) |
| `desktop/bench/` | Checks that drive the app on a private desktop |
| `crates/speakit-app` | App logic: session, settings, models, Studio, Chrome bridge |
| `crates/speakit-core` | Text validation, normalization, sentence index |
| `crates/speakit-audio` | Audio output and pitch-preserving speed |
| `crates/speakit-tts` | System voices, Kokoro, Pocket TTS, and Phonon engines, phonemizer, engine registry |
| `crates/speakit-models` | Model catalog (`catalog/models.json`) and verified downloads |
| `crates/speakit-protocol` | Chrome bridge message format |
| `workers/speakit-kokoro-worker` (`sovirae-kokoro-worker`) | Isolated ONNX inference process |
| `workers/speakit-pocket-worker` (`sovirae-pocket-worker`) | Isolated Pocket TTS inference process (Rust port of Kyutai's model) |
| `workers/speakit-phonon-worker` (`sovirae-phonon-worker`) | Isolated Phonon inference process (Gradium's `ptts` 0.6) |
| `workers/speakit-native-host` (`sovirae-native-host`) | Chrome native messaging relay |
| `ext/` | Chrome MV3 extension |
| `docs/screenshots/` | The images in this README, taken on a private test desktop |
