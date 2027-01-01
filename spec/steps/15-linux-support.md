# Step 15 — Linux support

[Spec index](../README.md) · [All steps](README.md)

**Requested on 2026-12-17.** Linux x64, built and run on Ubuntu 26.04 (GNOME). Packages: `.deb` and `.rpm`. macOS and Windows behavior must not change.

**Dependency:** none beyond the macOS app.

## Checklist

- [x] Workspace compiles and `npm test` passes on Linux (`x86_64-unknown-linux-gnu`).
- [x] System voices: eSpeak NG (`espeak-ng` command), one voice per language plus a female variant (`<lang>+f3`); plain-text input only, `[[ … ]]` phoneme input neutralized, cancellable, resampled to the output rate. Without espeak-ng the System voices card says how to install it.
- [x] Chrome bridge: peer user checked with `SO_PEERCRED` (Linux has no `getpeereid`); host manifests in `~/.config/<browser>/NativeMessagingHosts/` for Chrome, Chromium, Edge, Brave, and Vivaldi; socket in `$XDG_DATA_HOME/com.sovirae.desktop/`.
- [x] Floating player shown without taking focus (GTK `accept-focus` off until expanded).
- [x] Under Wayland the app runs through XWayland (`GDK_BACKEND=x11`, unless the user set `GDK_BACKEND`), since Wayland offers no global shortcuts, always-on-top, or window positioning.
- [x] `.deb` and `.rpm` with the workers and native host in `/usr/bin`, depending on `espeak-ng`; `npm run build:all` builds them on Linux into `build/linux/`.
- [ ] Kokoro and Pocket TTS read end to end on Linux with a downloaded model (CPU only; no GPU path on Linux yet).
- [ ] Global shortcuts, tray menu, start at login, and keep-running checked by hand on GNOME (X11 and Wayland) and KDE.
- [ ] Extension pairing and reading end to end in Chrome on Linux.
- [ ] Packages install, launch, and uninstall cleanly on Ubuntu and Fedora.

## Progress

- 2026-12-17 — Linux port:
  - `crates/speakit-tts/src/espeak_system.rs`: the Linux system engine (was "no voices"). espeak-ng is found the same way as for Kokoro (`SOVIRAE_ESPEAK`, next to the app, `/usr/bin`, `PATH`).
  - `src-tauri/src/bridge.rs`: `same_user` via `SO_PEERCRED` on Linux; the only compile error on Linux.
  - `src-tauri/src/platform.rs`, `src-tauri/src/main.rs`: passive player show; XWayland preference.
  - `src-tauri/tauri.linux.conf.json`: deb and rpm targets, workers and host bundled in `/usr/bin` (found next to `sovirae` by `worker_bin` and `host_bin`), extension in `/usr/lib/Sovirae/ext`.
  - `scripts/build.mjs`: Linux host support, a prerequisite check for the GTK/WebKit/ALSA development packages, and `build/linux/`.
  - UI: Linux wording for espeak-ng installation and the processor hint.
  - Tray icon (2026-12-17): the macOS template glyph is black, which GNOME's dark top bar showed as invisible; Linux now uses a white copy (`src-tauri/icons/tray-light@2x.png`). macOS and Windows keep the black template icon.
  - Not done: AppImage. Its files live in a temporary mount, so the paths the bridge and the login item record would break after the app exits.

## Relevant requirements

- [5. Architecture](../chunks/05-architecture.md)
- [10. Floating player](../chunks/10-floating-player.md)
- [13. Native bridge](../chunks/13-native-bridge.md)
- [17. Packaging and installation](../chunks/17-packaging.md)
