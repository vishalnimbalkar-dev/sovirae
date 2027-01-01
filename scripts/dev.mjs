// Runs the app during development.
//
//   npm run dev              build and run it
//   npm run dev -- --remove  remove the desktop entries this script added
//
// On Linux the desktop grants a global shortcut only to an app with an
// installed desktop entry, so they are added for the development build.
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const desktop = join(root, "desktop");
const data = process.env.XDG_DATA_HOME || join(homedir(), ".local", "share");
// The second one holds the playback shortcuts; it is hidden from the app list.
const entries = ["com.sovirae.next.desktop", "com.sovirae.next.playback.desktop"];
const installed = (name) => join(data, "applications", name);

if (process.argv.includes("--remove")) {
  for (const name of entries) {
    rmSync(installed(name), { force: true });
    console.log(`Removed ${installed(name)}`);
  }
  process.exit(0);
}

// The voice helpers are separate programs; unoptimized they are too slow.
const helpers = ["sovirae-kokoro-worker", "sovirae-pocket-worker", "sovirae-phonon-worker", "sovirae-native-host"];
for (const [args, cwd] of [[["build", "--release", ...helpers.flatMap((h) => ["-p", h])], root], [["build"], desktop]]) {
  const build = spawnSync("cargo", args, { cwd, stdio: "inherit" });
  if (build.status !== 0) process.exit(build.status ?? 1);
}

if (process.platform === "linux") {
  const exe = join(desktop, "target", "debug", "sovirae-next");
  let added = false;
  for (const name of entries) {
    const entry = installed(name);
    const wanted = readFileSync(join(desktop, "assets", name), "utf8").replace("@EXEC@", `"${exe}"`);
    if (existsSync(entry) && readFileSync(entry, "utf8") === wanted) continue;
    mkdirSync(dirname(entry), { recursive: true });
    writeFileSync(entry, wanted);
    console.log(`Added ${entry}`);
    added = true;
  }
  // The desktop notices new entries with a short delay.
  if (added) await new Promise((done) => setTimeout(done, 1500));
}
process.exit(spawnSync("cargo", ["run"], { cwd: desktop, stdio: "inherit" }).status ?? 1);
