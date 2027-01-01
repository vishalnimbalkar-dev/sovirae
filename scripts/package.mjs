#!/usr/bin/env node
// Packages the GPUI app (spec step 17) for the computer it runs on.
//
//   npm run next:package             build, then package
//   npm run next:package -- --no-build   package the last build
//
// Linux:   build/next/linux/   sovirae_<version>_amd64.deb and an .rpm when
//                              cargo-generate-rpm is installed
// macOS:   build/next/macos/   Sovirae.app and a .dmg
// Windows: build/next/windows/ the installer, made with cargo-packager
//
// Packages install over Sovirae 0.1.1 and keep its settings, voices, projects,
// and Chrome connection. Nothing is signed or notarized, as before.
import { spawnSync } from "node:child_process";
import {
  chmodSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync,
} from "node:fs";
import { createHash } from "node:crypto";
import { basename, dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
process.chdir(root);
const args = new Set(process.argv.slice(2));
const VERSION = readFileSync("desktop/Cargo.toml", "utf8").match(/^version = "(.+)"$/m)[1];
const HELPERS = ["sovirae-kokoro-worker", "sovirae-pocket-worker", "sovirae-phonon-worker", "sovirae-native-host"];
const APP = "desktop/target/release/sovirae-next";
const NAME = "Sovirae";
const ID = "com.sovirae.desktop";
const ABOUT = "Local text-to-speech";

const step = (s) => console.log(`\n==> ${s}`);
function fail(message) {
  console.error(`error: ${message}`);
  process.exit(1);
}
function run(cmd, list, options = {}) {
  const r = spawnSync(cmd, list, { stdio: "inherit", shell: process.platform === "win32", encoding: "utf8", ...options });
  if (r.status !== 0) fail(`${cmd} ${list.join(" ")} failed.`);
  return (r.stdout ?? "").trim();
}
// Packaging tools may be kept in the build folder instead of being installed.
process.env.PATH = `${join(root, "target/tools/bin")}${process.platform === "win32" ? ";" : ":"}${process.env.PATH}`;
const has = (cmd, list = ["--version"]) =>
  spawnSync(cmd, list, { stdio: "ignore", shell: process.platform === "win32" }).status === 0;

function build() {
  step("Building the app");
  run("cargo", ["build", "--release", "--features", "installed"], { cwd: "desktop" });
  step("Building the voice helpers");
  run("cargo", ["build", "--release", ...HELPERS.flatMap((h) => ["-p", h])]);
}

/** The extension without its tests. */
function extension(to) {
  const skip = new Set(["tests", "package.json", "node_modules", ".DS_Store"]);
  cpSync("ext", to, { recursive: true, filter: (src) => !skip.has(basename(src)) });
}

/** Licences of the font and libraries that ship inside the app. */
function notices(to) {
  mkdirSync(to, { recursive: true });
  cpSync("desktop/assets/fonts/Inter-LICENSE.txt", join(to, "Inter-LICENSE.txt"));
}

function copy(from, to, mode) {
  if (!existsSync(from)) fail(`${from} is missing. Build it first.`);
  mkdirSync(dirname(to), { recursive: true });
  cpSync(from, to);
  if (mode) chmodSync(to, mode);
}

function* walk(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, e.name);
    if (e.isDirectory()) yield* walk(p);
    else yield p;
  }
}

// ---- Linux -------------------------------------------------------------------

/** Fills `dir` with the files as they are installed. */
function linuxTree(dir) {
  rmSync(dir, { recursive: true, force: true });
  copy(APP, join(dir, "usr/bin/sovirae"), 0o755);
  for (const h of HELPERS) copy(`target/release/${h}`, join(dir, "usr/bin", h), 0o755);
  // The name must be the app's ID: the desktop grants shortcuts by it.
  copy(`desktop/assets/${ID}.desktop`, join(dir, `usr/share/applications/${ID}.desktop`), 0o644);
  // Holds the playback shortcuts, which are released when nothing is read.
  copy(`desktop/assets/${ID}.playback.desktop`, join(dir, `usr/share/applications/${ID}.playback.desktop`), 0o644);
  for (const [icon, size] of [["32x32.png", "32x32"], ["128x128.png", "128x128"], ["128x128@2x.png", "256x256"]]) {
    copy(`src-tauri/icons/${icon}`, join(dir, `usr/share/icons/hicolor/${size}/apps/sovirae.png`), 0o644);
  }
  extension(join(dir, "usr/lib/Sovirae/ext"));
  notices(join(dir, "usr/share/doc/sovirae"));
}

/** Libraries the binaries are linked to, as Debian packages. */
function debianDepends(dir) {
  const work = "target/package/shlibdeps";
  rmSync(work, { recursive: true, force: true });
  mkdirSync(join(work, "debian"), { recursive: true });
  writeFileSync(join(work, "debian/control"), "Source: sovirae\n\nPackage: sovirae\nArchitecture: any\n");
  const bins = readdirSync(join(dir, "usr/bin")).map((b) => resolve(dir, "usr/bin", b));
  const found = has("dpkg-shlibdeps")
    ? run("dpkg-shlibdeps", ["-O", ...bins], { cwd: work, stdio: ["ignore", "pipe", "ignore"] })
    : fail("dpkg-shlibdeps is missing: sudo apt install dpkg-dev");
  const linked = found.replace(/^shlibs:Depends=/, "").split(", ").filter(Boolean);
  // Opened while running, so the linker does not know them.
  return [...new Set([...linked, "espeak-ng", "libvulkan1", "libxkbcommon-x11-0", "xwayland"])].join(", ");
}

function linux() {
  const out = "build/next/linux";
  const dir = "target/package/deb";
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  linuxTree(dir);

  step("Making the .deb");
  mkdirSync(join(dir, "DEBIAN"));
  const files = [...walk(join(dir, "usr"))];
  const kilobytes = Math.ceil(files.reduce((n, f) => n + statSync(f).size, 0) / 1024);
  writeFileSync(join(dir, "DEBIAN/control"), [
    "Package: sovirae", `Version: ${VERSION}`, "Architecture: amd64", "Maintainer: sovirae", "Section: sound",
    "Priority: optional", `Installed-Size: ${kilobytes}`, `Depends: ${debianDepends(dir)}`,
    "Recommends: mesa-vulkan-drivers", `Description: ${ABOUT}`,
    " Reads any text aloud with voices that run on this computer.", "",
  ].join("\n"));
  writeFileSync(join(dir, "DEBIAN/md5sums"), files.map((f) =>
    `${createHash("md5").update(readFileSync(f)).digest("hex")}  ${relative(dir, f)}\n`).join(""));
  run("dpkg-deb", ["--root-owner-group", "--build", dir, join(out, `sovirae_${VERSION}_amd64.deb`)]);

  if (!has("cargo-generate-rpm")) {
    console.warn("warning: no .rpm was made. For one, run: cargo install cargo-generate-rpm --root target/tools");
    return;
  }
  step("Making the .rpm");
  run("cargo", ["generate-rpm", "-p", "desktop", "--target-dir", "target/package/rpm-target", "-o", resolve(out, `sovirae-${VERSION}-1.x86_64.rpm`)]);
}

// ---- macOS -------------------------------------------------------------------

function mac() {
  const out = "build/next/macos";
  const app = `${out}/${NAME}.app`;
  const contents = `${app}/Contents`;
  rmSync(out, { recursive: true, force: true });
  step("Making the app bundle");
  copy(APP, `${contents}/MacOS/sovirae`, 0o755);
  for (const h of HELPERS) copy(`target/release/${h}`, `${contents}/MacOS/${h}`, 0o755);
  // The Kokoro helper needs it for GPU voices and cannot start without it.
  copy("target/release/libwebgpu_dawn.dylib", `${contents}/Frameworks/libwebgpu_dawn.dylib`, 0o755);
  copy("src-tauri/icons/icon.icns", `${contents}/Resources/icon.icns`);
  extension(`${contents}/Resources/ext`);
  notices(`${contents}/Resources/licenses`);
  const entries = {
    CFBundleName: NAME, CFBundleDisplayName: NAME, CFBundleIdentifier: ID, CFBundleExecutable: "sovirae",
    CFBundleIconFile: "icon.icns", CFBundlePackageType: "APPL", CFBundleShortVersionString: VERSION,
    CFBundleVersion: VERSION, CFBundleInfoDictionaryVersion: "6.0", LSMinimumSystemVersion: "13.0",
    LSApplicationCategoryType: "public.app-category.productivity",
  };
  writeFileSync(`${contents}/Info.plist`, `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
${Object.entries(entries).map(([k, v]) => `  <key>${k}</key><string>${v}</string>`).join("\n")}
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
`);
  // Apple Silicon refuses unsigned code; an ad hoc signature is enough locally.
  for (const f of [`${contents}/Frameworks/libwebgpu_dawn.dylib`, ...HELPERS.map((h) => `${contents}/MacOS/${h}`), app]) {
    run("codesign", ["--force", "--sign", "-", f]);
  }
  run("codesign", ["--verify", "--deep", "--strict", app]);
  step("Making the .dmg");
  const stage = "target/package/dmg";
  rmSync(stage, { recursive: true, force: true });
  mkdirSync(stage, { recursive: true });
  run("ditto", [app, `${stage}/${NAME}.app`]);
  run("ln", ["-s", "/Applications", `${stage}/Applications`]);
  run("hdiutil", ["create", "-volname", NAME, "-srcfolder", stage, "-ov", "-format", "UDZO", `${out}/${NAME}_${VERSION}.dmg`]);
}

// ---- Windows -----------------------------------------------------------------

function windows() {
  if (!has("cargo-packager")) fail("cargo-packager is missing. Install it with: cargo install cargo-packager --locked --root target/tools");
  const out = "build/next/windows";
  const dir = "target/package/windows";
  step("Collecting the files");
  // Downloads eSpeak NG once and stages it with the helpers, as before.
  run("node", ["scripts/prepare-windows.mjs"]);
  rmSync(out, { recursive: true, force: true });
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  copy(`${APP}.exe`, `${dir}/Sovirae.exe`);
  cpSync("target/windows-bundle", dir, { recursive: true });
  extension(`${dir}/ext`);
  notices(`${dir}/licenses`);
  const resources = readdirSync(dir).filter((f) => f !== "Sovirae.exe").map((f) => ({ src: resolve(dir, f), target: f }));
  const config = "target/package/packager.json";
  writeFileSync(config, JSON.stringify({
    productName: NAME, version: VERSION, identifier: ID, description: ABOUT,
    binariesDir: resolve(dir), binaries: [{ path: "Sovirae", main: true }], outDir: resolve(out),
    icons: [resolve("src-tauri/icons/icon.ico")], resources,
    nsis: { installMode: "currentUser", displayLanguageSelector: false, installerIcon: resolve("src-tauri/icons/icon.ico") },
  }, null, 2));
  step("Making the installer");
  run("cargo", ["packager", "--config", config, "--formats", "nsis"]);
}

// ---- Main --------------------------------------------------------------------

if (!args.has("--no-build")) build();
({ linux, darwin: mac, win32: windows }[process.platform] ?? (() => fail(`Packaging on ${process.platform} is not supported.`)))();
step("Done");
for (const f of walk("build/next")) {
  if (/\.(deb|rpm|dmg|exe)$/.test(f)) console.log(`${f}  ${(statSync(f).size / 1048576).toFixed(1)} MB`);
}
