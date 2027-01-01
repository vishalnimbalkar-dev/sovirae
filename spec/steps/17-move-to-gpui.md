# Step 17 — Move the app from Tauri to GPUI

[Spec index](../README.md) · [All steps](README.md)

**Decided by the owner on 2026-12-31:** GPUI replaces Tauri and React. Targets: macOS, Windows, and Ubuntu. On 2027-01-01 the owner asked for all phases to be carried out in one go.

**State on 2027-01-01:** Phases 1 to 7 are built and checked on Ubuntu, and installers for Ubuntu and Fedora are made. The code type-checks for macOS and Windows but has never run there. **The Tauri app was removed the same day at the owner's request**, after they installed the new one.

**Rule while it lasted:** the Tauri app kept building and working until Phase 8. The new app grows beside it, and nothing is removed until the new one does everything the old one does.

## What stays and what changes

| Part | Size today | Plan |
|---|---|---|
| Voice engines, audio, text, model downloads, bridge protocol, workers (`crates/`, `workers/`) | 7,586 lines | Stay as they are; none of them use Tauri |
| Chrome extension (`ext/`) | — | Stays as it is |
| App logic in `src-tauri/src`: controller, settings, Studio, models, bridge, actions | 5,774 lines in all | Moves to a shared crate with the Tauri calls taken out |
| Tray, shortcuts, windows, login item, single instance, logging | part of the above | Rewritten |
| React screens, player, and styles (`src/`) | about 5,300 lines | Rewritten in Rust |

The playback controller already talks to the interface only through a small `Host` trait (7 methods), so playback itself does not need to change.

## Pinned setup

| Need | Choice | Notes |
|---|---|---|
| Rust | stable, 1.100 or newer | GPUI follows the latest stable release |
| Interface | `gpui` and `gpui_platform` `=0.3.0` | Pre-1.0: pin exactly and upgrade both together, on purpose |
| Ready-made controls | `gpui-kit` 1.2.0 (Apache-2.0) | Pins the same GPUI. Has a sidebar, title bar, settings pages, sliders, switches, and a shortcut recorder |
| Tray on Ubuntu | `ksni` 0.4 with `blocking` | No GTK needed |
| Tray on macOS and Windows | `tray-icon` 0.29 | |
| Shortcuts on macOS, Windows, and X11 | `global-hotkey` 0.11 | |
| Shortcuts on Ubuntu with Wayland | `ashpd` 0.13, default features off, `async-io` and `global_shortcuts` on | Must be 0.13 like GPUI's own copy: 0.14 with default features fails to build beside it |
| Start at login | `auto-launch` 0.6 | |
| File dialogs | GPUI's own | No extra library |

System packages on Ubuntu: `build-essential pkg-config libfontconfig-dev libwayland-dev libxkbcommon-dev libxcb1-dev libxkbcommon-x11-dev libvulkan1 libasound2-dev`. macOS needs full Xcode (Metal shader tools). Windows needs the Visual Studio C++ tools and the Windows SDK.

## Where the code will live

```text
crates/speakit-app/     Controller, settings, Studio, models, bridge. No interface toolkit. Both apps use it.
desktop/                New. The GPUI app: windows, screens, theme, tray, shortcuts.
                        Its own Cargo workspace and lock file until Phase 8.
src-tauri/, src/        The current app. Uses speakit-app from Phase 2. Removed in Phase 8.
```

The app identifier `com.sovirae.desktop` stays, so settings, downloaded models, Studio projects, and the Chrome connection carry over. Until Phase 8 the new app uses its own settings file and socket and only reads the shared models folder, so both apps can be installed at once.

## Phases

### Phase 1 — Setup and proof

The riskiest parts first, before any screen is built.

- [x] Add `desktop/` with the pinned versions, and `npm run next:dev` to run it.
- [x] A main window and a floating player that stays on top, can be dragged, and does not take typing focus when shown or clicked (Ubuntu).
- [x] Tray icon with Open, Play/Pause, and Quit (Ubuntu).
- [x] A global shortcut that fires while a native Wayland app has focus on Ubuntu GNOME, through the system's shortcut permission.
- [x] The moving voice shape on the real graphics card, with frame time, idle CPU, and memory recorded next to the same figures for the Tauri app.
- [ ] The same build started on macOS and Windows. (Code type-checks for both; never run.)
- [x] Installed by the owner on the real desktop (0.2.0 over 0.1.1, 2027-01-01).

**Gate:** the player, tray, and shortcuts work together on Ubuntu, or each limit is written down with an accepted fallback. If the player and shortcuts cannot both work there, stop and decide before going on.

**Result:** the Ubuntu part passes on a private GNOME 50 desktop (`npm run next:gate`, 30 of 30).

### Phase 2 — Free the app logic from Tauri

- [x] Move `settings`, `controller`, `models`, `studio`, `bridge`, and `actions` to `crates/speakit-app`, one file at a time.
- [x] Replace `AppHandle` with a small interface for events, folders, and questions to the user.
- [x] The Tauri app uses the new crate, with no change in behaviour.

**Gate:** all existing tests pass, and the Tauri app still reads, downloads, exports, and pairs with Chrome.

### Phase 3 — Window, sidebar, and Settings

- [x] Theme: colours, type, spacing, light and dark, following the system.
- [x] Sidebar with Read, Voices, the Studio projects, and **Settings always at the bottom**.
- [ ] Window buttons, menus, and background per system (table below). Ubuntu is checked. Windows and macOS windows are solid for now, without Mica or blur, and their menus have not been seen.
- [x] Settings page with search: Appearance, Playback, Performance, Pronunciation, Shortcuts, Chrome, Startup, Privacy.

**Gate:** every option in today's app can be reached from the window by mouse and by keyboard on all three systems.

### Phase 4 — Read and the in-window player

- [x] Text editor that handles 200,000 characters.
- [x] Listening panel: voice, text size and font, Eco / Balanced / Performance, and whether the voice runs on the CPU or GPU.
- [x] Player with play, skip, position, speed, and volume, and the states Loading voice, Preparing, Buffering, and Recovering.
- [x] Listening view with the current sentence highlighted.

### Phase 5 — Floating player

- [x] The five player lines, expanded text, remembered position, and corner snapping.
- [x] Stays above other windows only when that setting is on.

### Phase 6 — Voices and Studio

- [x] Voices: filters, preview, downloads with progress, versions, licences, delete, and missing-component help.
- [x] Studio: projects, iterations, paragraphs with their recordings, markers, prompt, recording, and export.

### Phase 7 — System integration

- [x] Seven shortcuts, with changing, conflicts, and pausing. "Read selected text" is left out until [Step 8](08-add-best-effort-desktop-capture.md).
- [x] Full tray menu, start at login, start hidden, keep running, single instance, and a capped log file (Ubuntu).
- [x] Chrome pairing prompt and connection test.
- [ ] Screen readers: VoiceOver, Narrator, and Orca on every screen. Labels and roles are in place; no screen reader has been run. The system's reduced-motion setting is followed through gpui-kit; not tried.

### Phase 8 — Packaging and switch-over

- [ ] Replace Tauri's bundler for `.dmg`, the Windows installer, `.deb`, and `.rpm`: `npm run package`. The `.deb` and `.rpm` are made and the `.deb` is checked; the macOS and Windows parts are written but have never run.
- [x] An update over an installed 0.1.1 keeps settings, models, the login item, and the Chrome connection (Ubuntu, on copies: `desktop/bench/upgrade.py`). Studio projects use the same code and folder; no 0.1.1 project was at hand to try.
- [x] The owner asked to keep only the GPUI app (2027-01-01).
- [x] `src-tauri/`, `src/`, and the web build are removed, and the [architecture](../chunks/05-architecture.md), README, and commands updated.

## How it differs per system

| | macOS | Windows | Ubuntu |
|---|---|---|---|
| Window buttons | Left | Right | Follow the desktop's setting, normally right |
| Menus | Menu bar | In the window | Main menu button in the window |
| Background | Blurred | Mica on Windows 11, otherwise solid | Solid |
| Default shortcuts | Command+Option | Ctrl+Shift | Ctrl+Shift, granted by the system |
| GPU voices | Apple Silicon | NVIDIA, with extra libraries | Not available: the option says so |

## Design limits set by GPUI 0.3

- Gradients are linear with two colours. There is no blur behind an element inside the window, and ordinary elements cannot be scaled or rotated. Spring animation, opacity, shadows, and drawn shapes are available.
- The listening view's soft moving background therefore becomes a still or pre-drawn image with moving shapes on top.
- The voice shapes work as designed (see Progress).

## Risks

| Risk | Answer |
|---|---|
| **Ubuntu: player and shortcuts pull in opposite directions** (solved in Phase 1). Wayland has no always-on-top for this kind of window on GNOME, and under X11 emulation ordinary shortcuts are not delivered while a Wayland app has focus. | Run the windows through X11 emulation and take shortcuts from the system's shortcut service. Both work together. |
| X11 emulation can look soft on screens with fractional scaling. | Sharp and correctly sized at 125% and 150% on GNOME 50 with `xwayland-native-scaling` on, as on the owner's computer. Not checked with it off. |
| GPUI is young and changes between versions. | Exact pins, upgrades as their own change, and own components kept thin. |
| Two apps to maintain during the move. | New features wait until Phase 8. Fixes go into the shared crate. |
| Editing long text and input methods for other languages. | Test early in Phase 4 before building around the editor. |

## Not part of this step

- "Read selected text" is still only a message in today's app. It belongs to [Step 8](08-add-best-effort-desktop-capture.md); until then the new app does not offer it as if it worked.
- GPU voices on Linux.

## Progress

- 2027-01-01 — Tauri and React removed. The commands lost their `next:` prefix: `npm run dev`, `npm test`, `npm run gate`, `npm run package`. Packages go to `build/<system>/`. The main lock file went from 666 to 341 libraries with no version moved. Dropped with it: cross-building the Windows installer from a Mac, which was tied to Tauri's bundler. The entries below use the older command names. The last state with the Tauri app is the commit "Version 0.1".

- 2027-01-01 — Phases 2 to 8, on Ubuntu 26.04:
  - **Settings, performance, and volume are in the window**, as the owner asked: Settings is always at the bottom of the sidebar and searchable, and the Read screen has a panel with voice, speed, volume, Eco / Balanced / Performance, where the voice runs, and text size.
  - **App logic** moved to `crates/speakit-app` without changing the Tauri app's behaviour; the rebuilt Tauri app and the installed 0.1.1 gave the same results side by side. Two small changes since: its pairing question says "this computer" instead of "this Mac", and a project left recording by a crash opens again.
  - **Studio** saves by itself 0.5 s after typing. Only "New iteration" or "Paste as new iteration" makes a new iteration. Undo covers splitting, joining, and pasting paragraphs. After a change, only the changed paragraphs are recorded again.
  - **Shortcuts on Wayland:** GNOME keeps one list per app ID and releases keys only when a session closes, so Sovirae uses two IDs: one always on, one only while reading, so Ctrl+Shift+arrows still select text when nothing is read. The user is asked twice at first start, once per group, and never again. The second, hidden desktop entry must be in the package.
  - **Player on X11:** GPUI ignores `show: false` there, so a window appeared before its hints and now and then took the keyboard. The player now starts as a pop-up and is handed to the window manager with its hints set: 90 times shown, never focused. For the same reason the main window sometimes opens 40 px larger; that is left as it is.
  - **Font:** Ubuntu's own font is one variable file, which GPUI draws in one weight, so Inter (OFL) ships with the Linux app.
  - **Review:** an independent read of the code found 15 defects, among them a second main window and a project that stayed locked after a crash. All are fixed; those that show on Ubuntu are tested.
  - Checks: `npm run next:test`, `npm run next:gate` (player and focus), `python3 desktop/bench/system.py` (shortcuts, tray, windows, login, log, Chrome), `python3 desktop/bench/upgrade.py <deb>`. All pass.
  - Idle memory with the owner's settings and voices, release builds, all processes: 78 MB in 1 process, against 228 MB in 4 for 0.1.1. Idle CPU 0.9% of one core with the text field focused (0.0% for 0.1.1). One run each, on a busy computer, so speed was not compared.
  - Not checked: macOS and Windows at all; KDE; several monitors; sleep and wake; 15 minutes idle; a real model download; screen readers; Studio and a reading pausing each other.

- 2026-12-31 — Phase 1 on Ubuntu 26.04 (GNOME 50.1, Wayland, Intel Iris Xe):
  - `desktop/` holds the app: main window, floating player, tray, and one shortcut. Playback is simulated; no voice engine is connected yet.
  - Commands: `npm run next:dev` (run), `npm run next:test` (unit tests), `npm run next:gate` (30 checks on a private GNOME desktop, about 40 s). They are separate from `npm test`, so building the current app does not need GPUI's tools.
  - `desktop/` has its own lock file. As a member of the main workspace it moved the versions of libraries the current app uses.
  - **Player:** an ordinary X11 window marked as above others and never focused. GPUI's pop-up kind was not used, because the window manager cannot drag it, lower it, or give it the keyboard later. GNOME drops "above" unless it is asked for after the window appears.
  - **Shortcut:** GNOME asks once, with Ctrl+Shift+Space suggested and changeable, and remembers the answer. It needs an installed desktop entry with the app's name (`next:dev` adds `com.sovirae.next.desktop`; `npm run next:dev -- --remove` deletes it) and its own D-Bus connection: on the connection GPUI also uses, the app sometimes lost its identity and GNOME asked again.
  - Checked: typing in a native Wayland editor is never interrupted by the shortcut, by showing, clicking, or dragging the player; the player stays above a full-screen app; refusing the shortcut; closing and reopening; three restarts; 100%, 125%, and 150% scale.
  - Release builds of both apps on the same private 1920 × 1080 desktop. The new app has no engine, models, or real screens yet, so its memory will grow:

    | | New (GPUI) | Sovirae 0.1.1 (Tauri) |
    |---|---|---|
    | Window shown after | 0.58 s | 0.89 s |
    | Idle memory, all processes | 55 MB in 1 | 223 MB in 4 |
    | Idle CPU, of one core | 0.3% | 0.2% |
    | Animating, window and player | 8.5% CPU, 61 MB | not measured |
    | Frames while animating | 60.0 per second, slowest 17.0 ms | not measured |

    One run each. Start time and memory were taken once.
  - macOS (Apple Silicon) and Windows (x64): the code type-checks from Linux, with stand-ins for Apple's shader file and the Windows resource compiler. Nothing was linked or run. On Windows the player also overrides GPUI's answer to mouse clicks, which would otherwise take focus; that is untested.
  - Not checked: a screen without XWayland, other desktops such as KDE, sleep and wake, 15 minutes idle, and several monitors.
- 2026-12-31 — Setup checked on Ubuntu 26.04 (GNOME 50, Wayland), outside the repository:
  - Every system package is already installed. A first debug build of GPUI 0.3.0 took 73 s on 16 threads.
  - A trial app opened a 900 × 600 window and a 520 × 112 floating player with no title bar at the requested position, both drawing the moving voice shape. It ran on a virtual X11 display without a graphics card (48 ms per frame in software), so real speed is **not** measured, and neither are focus, staying on top, dragging, or transparency on a real desktop.
  - The library versions above build together on Linux. For macOS and Windows only the dependency lists were resolved; nothing was compiled there.
  - The desktop offers the shortcut service (`GlobalShortcuts` version 1) and a tray host. Neither was used yet.
  - On macOS, GPUI's pop-up window is a non-activating panel, the behaviour [Step 3](03-create-desktop-shell.md) could not get under Tauri. Not run on a Mac.
  - The current app is unchanged: 79 Rust tests and 11 extension tests pass, 12 are ignored, and the type-check is clean.

## Relevant requirements

- [3. UI design direction and skill usage](../chunks/03-ui-design.md)
- [4. Screen-by-screen behavior](../chunks/04-screens-and-settings.md)
- [5. Architecture and platform boundaries](../chunks/05-architecture.md)
- [8. Resource controls and measurable performance](../chunks/08-resource-budgets.md)
- [10. Floating player](../chunks/10-floating-player.md)
- [11. Global shortcuts and background behavior](../chunks/11-shortcuts-and-background.md)
- [17. Packaging and installation](../chunks/17-packaging.md)
