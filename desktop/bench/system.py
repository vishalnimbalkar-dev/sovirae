"""System integration on a private GNOME desktop (spec step 17, phase 7).

    python3 desktop/bench/system.py [part ...]     all parts without arguments

Parts: shortcuts, refusal, own, tray, instance, files, bridge. Nothing here
reaches the desktop in use; see bench.py. Each part takes under a minute.
"""
import json, os, struct, subprocess, sys, time
from bench import Bench, GLib, HERE

PROJECT = os.path.dirname(HERE)
APP = os.environ.get("APP", os.path.join(PROJECT, "target/debug/sovirae-next"))
ID = "com.sovirae.next"
ASK = "Add Keyboard Shortcuts"
SPEECH = "One two three four five six seven eight nine ten. " * 40


class Run:
    def __init__(self, bench, **settings):
        self.b, self.results = bench, []
        self.config = f"{bench.home}/.config/{ID}"
        self.data = f"{bench.home}/.local/share/{ID}"
        os.makedirs(self.config)
        json.dump(settings, open(self.config + "/settings.json", "w"))
        bench.install_entries(APP)

    def check(self, name, ok, detail=""):
        self.results.append(bool(ok))
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + ("" if ok else f"  [{detail}]"), flush=True)

    def until(self, f, secs=6):
        end = time.time() + secs
        while time.time() < end:
            try:
                if value := f():
                    return value
            except Exception:
                pass
            time.sleep(0.05)
        return None

    def start(self, *args, name="app", window=True, app=APP, env=None):
        self.name = name
        self.app = self.b.spawn([app, *args], x11=True, name=name, env=env)
        if window:
            self.until(self.main, 15)
            self.b.settle()
        return self.app

    def out(self):
        return open(f"{self.b.log}/{self.name}.log").read()

    def windows(self):
        return [w for w in self.b.windows() if w["pid"] == self.app.pid]

    def main(self):
        return next((w for w in self.windows() if w["title"] == "Sovirae"), None)

    def settings(self):
        return json.load(open(self.config + "/settings.json"))

    def grants(self):
        return json.load(open(self.config + "/granted-shortcuts.json"))

    def answer(self, button, secs=8):
        """Clicks Add or Cancel in the desktop's own dialog."""
        if not self.until(lambda: self.b.focus() == ASK, secs):
            return False
        time.sleep(0.7)
        w = next(w for w in self.b.windows() if w["title"] == ASK)
        self.b.click(w["x"] + (w["w"] - 37 if button == "Add" else 46), w["y"] + 23)
        time.sleep(0.4)
        return True

    # ---- tray ----
    def tray(self):
        watcher = "org.kde.StatusNotifierWatcher"
        items = self.b.prop(watcher, "/StatusNotifierWatcher", watcher, "RegisteredStatusNotifierItems")
        return [i.split("/")[0] for i in items if self.b.owned(i.split("/")[0])][-1]

    def menu(self):
        item = self.tray()
        path = self.b.prop(item, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "Menu")
        menu = self.b.call(item, path, "com.canonical.dbusmenu", "GetLayout", GLib.Variant("(iias)", (0, -1, [])))
        return item, path, {c[1].get("label"): (c[0], c[1]) for c in menu[1][2] if c[1].get("label")}

    def choose(self, label):
        item, path, entries = self.menu()
        self.b.call(item, path, "com.canonical.dbusmenu", "Event",
                    GLib.Variant("(isvu)", (entries[label][0], "clicked", GLib.Variant("s", ""), 0)))
        time.sleep(0.3)

    # ---- Chrome's side of the bridge, through the real helper ----
    def chrome(self, origin="chrome-extension://jhbbmlhbjhjdepmaebpniefhaoljfgoe/"):
        return Port(self, origin)


class Port:
    def __init__(self, r, origin):
        host = os.path.join(PROJECT, "../target/release/sovirae-native-host")
        env = dict(r.b.env, SOVIRAE_BRIDGE_SOCKET=r.data + "/bridge.sock")
        self.p = subprocess.Popen([host, origin], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, env=env)
        os.set_blocking(self.p.stdout.fileno(), False)
        self.buffer = b""

    def send(self, **m):
        body = json.dumps({"v": 1, **m}).encode()
        self.p.stdin.write(struct.pack("=I", len(body)) + body)
        self.p.stdin.flush()

    def recv(self, *want, secs=8):
        end = time.time() + secs
        while time.time() < end:
            self.buffer += self.p.stdout.read() or b""
            while len(self.buffer) >= 4:
                n = struct.unpack("=I", self.buffer[:4])[0]
                if len(self.buffer) < 4 + n:
                    break
                m = json.loads(self.buffer[4:4 + n])
                self.buffer = self.buffer[4 + n:]
                if m.get("t") in want:
                    return m
            time.sleep(0.02)
        return None

    def close(self):
        self.p.kill()


def read_aloud(r):
    """Starts a reading through the bridge; the extension is already allowed."""
    c = r.chrome()
    c.send(t="hello", ext="test")
    c.recv("hello.ack")
    c.send(t="speak", id="r1", text=SPEECH)
    ok = c.recv("speak.accepted")
    return c, ok


PAIRED = {"pairedExtensions": ["jhbbmlhbjhjdepmaebpniefhaoljfgoe"], "voice": None}


def shortcuts_page(r):
    w = r.main()
    r.b.click(w["x"] + 400, w["y"] + 20)
    r.b.chord("ctrl", "comma")
    time.sleep(0.6)
    r.b.click(w["x"] + 300, w["y"] + 211)
    time.sleep(0.9)
    return w


def shortcuts(r):
    b = r.b
    r.start()
    r.check("asks for the clipboard shortcut", r.answer("Add"))
    r.check("then for the playback ones", r.answer("Add"))
    g = r.until(lambda: "reading" in r.grants() and r.grants())
    r.check("all seven keys granted and remembered", g and len(g["always"]["keys"]) == 1 and len(g["reading"]["keys"]) == 6, g)
    if g:
        print("      granted:", {**g["always"]["keys"], **g["reading"]["keys"]})

    out = b.root + "/out.txt"
    b.text_window(out)
    editor, text = b.focus(), lambda: open(out).read()
    b.type("alpha beta gamma")
    b.chord("ctrl", "shift", "left")
    b.type("x")
    r.check("idle: Ctrl+Shift+Left still selects a word in the editor", r.until(lambda: text() == "alpha beta x"), repr(text()))

    c, ok = read_aloud(r)
    r.check("a reading starts", ok)
    state = lambda: c.recv("state", secs=4)
    r.check("it plays", r.until(lambda: state()["status"] == "playing", 12))
    time.sleep(1.2)  # the playback keys are bound now
    c.buffer = b""
    b.chord("ctrl", "shift", "space")
    r.check("reading: Ctrl+Shift+Space pauses from the editor", r.until(lambda: state()["status"] == "paused"))
    time.sleep(0.5)  # a second press within 0.4 s counts as key repeat
    b.chord("ctrl", "shift", "space")
    r.check("and plays again", r.until(lambda: state()["status"] == "playing"))
    before = text()
    b.chord("ctrl", "shift", "up")
    r.check("Ctrl+Shift+Up speeds up", r.until(lambda: r.settings()["rate"] > 1.05), r.settings()["rate"])
    s = state()
    b.chord("ctrl", "shift", "right")
    after = r.until(lambda: (n := state()) and n["positionMs"] > s["positionMs"] + 6000 and n)
    r.check("Ctrl+Shift+Right skips forward", after, s)
    r.check("the editor got none of these keys", b.focus() == editor and text() == before, repr(text()))
    b.chord("ctrl", "shift", "x")
    r.check("Ctrl+Shift+X stops", r.until(lambda: state()["status"] in ("idle", "completed")))
    time.sleep(1)
    b.chord("ctrl", "shift", "left")
    b.type("y")
    r.check("idle again: the keys are the editor's", r.until(lambda: text() == "alpha beta y"), repr(text()))

    r.choose("Pause shortcuts")
    r.check("pausing is saved", r.until(lambda: r.settings()["hotkeysPaused"]))
    time.sleep(0.6)
    r.choose("Pause shortcuts")
    r.until(lambda: not r.settings()["hotkeysPaused"])
    time.sleep(1)
    r.check("resuming asks nothing", b.focus() != ASK, b.focus())
    c.close()
    for i in range(3):
        r.app.terminate()
        r.app.wait(5)
        r.start(name=f"again{i}")
        r.until(lambda: "shortcuts (always): [" in r.out())
        c, ok = read_aloud(r)
        bound = r.until(lambda: "shortcuts (reading): [" in r.out(), 8)
        r.check(f"restart {i + 1}: both sets come back without a question", bound and b.focus() != ASK, b.focus())
        c.close()


def refusal(r):
    b = r.b
    r.start()
    r.check("asked once", r.answer("Cancel"))
    r.check("no second question", not r.until(lambda: b.focus() == ASK, 2))
    r.check("the refusal is remembered", r.until(lambda: r.grants()["always"]["answer"] == "refused"))
    r.app.terminate()
    r.app.wait(5)
    r.start(name="again")
    r.check("a restart does not ask again", not r.until(lambda: b.focus() == ASK, 3) and r.app.poll() is None)
    w = shortcuts_page(r)
    b.screenshot(os.environ.get("SHOTS", b.root) + "/refused.png")
    b.click(w["x"] + 1002, w["y"] + 225)  # Ask again
    r.check("“Ask again” asks", r.answer("Add") and r.answer("Add"))
    r.check("and then it is allowed", r.until(lambda: r.grants()["always"]["answer"] == "granted"))
    time.sleep(0.8)
    b.click(w["x"] + 1002, w["y"] + 341)  # Change keys… for the playback set
    r.check("“Change keys…” shows the desktop's question again", r.until(lambda: b.focus() == ASK))
    b.screenshot(os.environ.get("SHOTS", b.root) + "/change.png")
    r.answer("Add")
    r.check("the keys are kept", r.until(lambda: len(r.grants()["reading"]["keys"]) == 6))
    time.sleep(0.5)
    b.screenshot(os.environ.get("SHOTS", b.root) + "/allowed.png")


def own(r):
    """Where Sovirae registers the keys itself: X11 here, macOS, Windows."""
    b = r.b
    r.start(env={"XDG_SESSION_TYPE": "x11"})
    r.check("the desktop is not asked", not r.until(lambda: b.focus() == ASK, 2))
    w = shortcuts_page(r)
    b.screenshot(os.environ.get("SHOTS", b.root) + "/own.png")
    change = (w["x"] + 1004, w["y"] + 269)  # the clipboard shortcut
    b.click(*change)
    b.screenshot(os.environ.get("SHOTS", b.root) + "/recording.png")
    b.chord("ctrl", "alt", "k")
    saved = lambda: r.settings()["shortcuts"]["speakClipboard"]
    r.check("new keys are recorded and saved", r.until(lambda: saved() == "Control+Alt+K"), saved())
    time.sleep(0.4)
    b.click(change[0] - 34, change[1])
    b.key("esc", True); b.key("esc", False)
    time.sleep(0.3)
    r.check("Esc leaves them as they are", saved() == "Control+Alt+K", saved())
    b.click(change[0] - 34, change[1])
    b.chord("ctrl", "shift", "space")
    time.sleep(0.4)
    r.check("keys of another action are refused", saved() == "Control+Alt+K", saved())
    b.screenshot(os.environ.get("SHOTS", b.root) + "/duplicate.png")
    b.click(w["x"] + 1030, change[1])
    r.check("reset brings the usual keys back", r.until(lambda: saved() == "Control+Shift+R"), saved())


def tray(r):
    b = r.b
    r.start()
    r.answer("Cancel")
    labels = ["Open Sovirae", "Speak clipboard", "Play/Pause", "Stop", "Pause shortcuts", "Settings", "Quit Sovirae"]
    entries = r.until(lambda: r.menu()[2])
    r.check("every item is there", entries and list(entries) == labels, entries and list(entries))
    tip = lambda: b.prop(r.tray(), "/StatusNotifierItem", "org.kde.StatusNotifierItem", "ToolTip")[2]
    mark = lambda: r.menu()[2]["Pause shortcuts"][1].get("toggle-state")
    r.check("tooltip", tip() == "Sovirae", tip())
    r.choose("Pause shortcuts")
    r.check("the check mark follows the setting", r.until(lambda: mark() == 1 and r.settings()["hotkeysPaused"]))
    r.check("the tooltip says so", tip() == "Sovirae: shortcuts paused", tip())
    r.choose("Pause shortcuts")
    r.check("and back", r.until(lambda: mark() == 0 and not r.settings()["hotkeysPaused"]))
    b.js('global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_title()=="Sovirae").delete(global.get_current_time())')
    r.check("the window closes, the app stays", r.until(lambda: not r.main()) and r.app.poll() is None)
    r.choose("Settings")
    r.check("Settings opens the window", r.until(r.main))
    time.sleep(0.8)
    b.screenshot(os.environ.get("SHOTS", b.root) + "/tray-settings.png")

    # The desktop's tray goes away and comes back.
    ext = "ubuntu-appindicators@ubuntu.com"
    b.js(f'Main.extensionManager.disableExtension("{ext}"),1')
    r.until(lambda: not b.owned("org.kde.StatusNotifierWatcher"))
    time.sleep(0.5)
    b.js(f'Main.extensionManager.enableExtension("{ext}"),1')
    r.check("the icon returns after the tray restarts", r.until(lambda: r.tray(), 8))
    r.choose("Quit Sovirae")
    r.check("Quit ends the app", r.until(lambda: r.app.poll() == 0), r.app.poll())


def instance(r):
    b = r.b
    first = r.start()
    r.answer("Cancel")
    b.js('global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_title()=="Sovirae").delete(global.get_current_time())')
    r.until(lambda: not r.main())

    def second(*args):
        p = b.spawn([APP, *args], x11=True, name="second" + "".join(args))
        ended = r.until(lambda: p.poll() is not None, 5)
        return ended and p.returncode == 0

    r.check("a start by Chrome's helper ends quietly", second("--background") and not r.until(r.main, 1.5))
    r.check("a start by the login item ends quietly", second("--minimized") and not r.until(r.main, 1.5))
    r.check("a normal start ends and shows the first one's window", second() and r.until(r.main))
    first.kill()
    first.wait(5)
    r.start(name="after-crash")
    r.check("a start after a crash works", r.main() and r.app.poll() is None)
    r.app.terminate()
    r.app.wait(5)
    r.start("--background", name="hidden", window=False)
    r.check("a background start shows no window", not r.until(r.main, 2.5) and r.app.poll() is None)


def files(r):
    r.start()
    r.answer("Cancel")
    c = r.chrome()
    c.send(t="hello", ext="test")
    c.recv("hello.ack")
    c.send(t="speak", id="r1", text="Zanzibar is a secret word. " + SPEECH)
    c.recv("speak.accepted")
    time.sleep(2)
    path = r.data + "/logs/sovirae.log"
    log = r.until(lambda: open(path).read()) or ""
    r.check("the log has the start-up line", "started" in log, log[-300:])
    r.check("and never the text", "Zanzibar" not in log and "Zanzibar" not in r.out())
    r.app.terminate()
    r.app.wait(5)
    with open(path, "a") as f:
        f.write("x" * ((2 << 20) - os.path.getsize(path) - 10) + "\n")
    r.start(name="again")
    r.until(lambda: os.path.exists(r.data + "/logs/sovirae.old.log"))
    sizes = {f: os.path.getsize(r.data + "/logs/" + f) for f in sorted(os.listdir(r.data + "/logs"))}
    r.check("it starts over at 2 MB and keeps one old file",
            set(sizes) == {"sovirae.log", "sovirae.old.log"} and sizes["sovirae.log"] < 10000, sizes)
    autostart = r.b.home + "/.config/autostart"
    r.check("a development build adds no login item, though it is on", not os.path.exists(autostart) or not os.listdir(autostart))
    c.close()


def login(r):
    """Needs a build with --features installed: APP=<path> system.py login"""
    entry = r.b.home + "/.config/autostart/Sovirae.desktop"
    os.makedirs(os.path.dirname(entry))
    old = "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Sovirae\nExec=/usr/bin/old-sovirae --minimized\n"
    open(entry, "w").write(old)
    config = r.b.home + "/.config/com.sovirae.desktop"
    os.makedirs(config)
    json.dump({"startAtLogin": True, "startMinimized": True}, open(config + "/settings.json", "w"))
    r.start("--minimized", window=False)
    new = r.until(lambda: (t := open(entry).read()) != old and t)
    r.check("the earlier version's entry now starts this copy", new and f'Exec="{APP}" --minimized' in new, new)
    r.check("there is only one entry", os.listdir(os.path.dirname(entry)) == ["Sovirae.desktop"])
    r.check("started by it, there is no window", not r.until(r.main, 2) and r.app.poll() is None)
    r.check("the entry is valid", subprocess.run(["desktop-file-validate", entry]).returncode == 0)


def bridge(r):
    b = r.b
    r.start()
    r.answer("Cancel")
    bad = r.chrome("chrome-extension://not-a-real-id/")
    bad.send(t="hello")
    r.check("an unknown origin is declined", (bad.recv("hello.ack") or {}).get("pairing") == "declined")
    bad.close()
    c = r.chrome()
    c.send(t="hello", ext="test")
    ack = c.recv("hello.ack")
    r.check("the first connection has to be allowed", ack and ack["pairing"] != "paired", ack)
    time.sleep(1)
    b.screenshot(os.environ.get("SHOTS", b.root) + "/pairing.png")
    b.key("enter", True); b.key("enter", False)
    r.check("allowing it is saved", r.until(lambda: r.settings()["pairedExtensions"]), r.settings()["pairedExtensions"])
    c.close()
    c, ok = read_aloud(r)
    r.check("then it can read aloud", ok, ok)
    c.send(t="ping")
    r.check("ping", c.recv("pong"))
    c.close()


def windows(r):
    """However it is asked for, there is one main window."""
    b = r.b
    r.start()
    r.answer("Cancel")
    first = r.app
    mains = lambda: [w for w in b.windows() if w["title"] == "Sovirae"]
    close = 'global.get_window_actors().map(a=>a.meta_window).filter(w=>w.get_title()=="Sovirae").forEach(w=>w.delete(global.get_current_time()))'
    b.js(close)
    r.check("the window closes", r.until(lambda: not mains()) and first.poll() is None)
    again = [b.spawn([APP], x11=True, name=f"twice{i}") for i in range(3)]
    r.check("three quick starts open one window", r.until(mains) and not time.sleep(2) and len(mains()) == 1, mains())
    for p in again:
        p.wait(8)
    b.js(close)
    r.until(lambda: not mains())
    c = r.chrome()
    c.send(t="hello", ext="test")
    r.check("Chrome's question opens one window", r.until(mains) and not time.sleep(2) and len(mains()) == 1, mains())
    b.key("enter", True); b.key("enter", False)
    r.check("and can be answered there", r.until(lambda: r.settings()["pairedExtensions"]))
    c.close()


PARTS = {
    "windows": (windows, {}),
    "shortcuts": (shortcuts, PAIRED),
    "refusal": (refusal, {}),
    "own": (own, {}),
    "tray": (tray, {}),
    "instance": (instance, {}),
    "files": (files, {**PAIRED, "startAtLogin": True}),
    "bridge": (bridge, {}),
}


def main():
    if len(sys.argv) == 2:
        part, settings = (login, {}) if sys.argv[1] == "login" else PARTS[sys.argv[1]]
        with Bench("1280x900") as b:
            r = Run(b, **settings)
            try:
                part(r)
            except Exception as e:
                r.check(f"{sys.argv[1]} ran to its end", False, repr(e))
            if not all(r.results):
                print(r.out()[-2500:])
        sys.exit(0 if all(r.results) else 1)
    names, failed = sys.argv[1:] or list(PARTS), []
    for i in range(0, len(names), 2):  # two desktops at a time
        runs = [(n, subprocess.Popen([sys.executable, __file__, n], stdout=subprocess.PIPE, text=True)) for n in names[i:i + 2]]
        for name, p in runs:
            print(f"== {name}\n{p.communicate(timeout=150)[0].rstrip()}", flush=True)
            if p.returncode:
                failed.append(name)
    print(f"Failed: {', '.join(failed)}" if failed else "All parts passed.")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
