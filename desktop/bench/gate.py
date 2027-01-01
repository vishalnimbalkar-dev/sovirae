"""The player, tray, and shortcut checked on a private GNOME desktop (spec step 17):
npm run next:gate

Starts its own GNOME with separate settings, folders, buses, and displays, so
nothing here reaches the desktop in use. Needs GNOME, PipeWire, and PyGObject.
"""
import subprocess, sys, tempfile, time, os
from bench import Bench, GLib, HERE

PROJECT = os.path.dirname(HERE)
APP = os.path.join(PROJECT, "target/debug/sovirae-next")
ASK = "Add Keyboard Shortcuts"
SHOTS = os.path.join(tempfile.gettempdir(), "sovirae-gate")


TEXT = " ".join(f"This is sentence number {i} of a longer text." for i in range(60))
# The floating player, closed and with its text open.
WIDTH, HEIGHT, OPEN = 456, 112, 440


class Run:
    def __init__(self, bench):
        self.b, self.results = bench, []
        bench.install_entries(APP)

    def check(self, name, ok, detail=""):
        self.results.append(bool(ok))
        print(f"{'PASS' if ok else 'FAIL'}  {name}" + ("" if ok else f"  [{detail}]"), flush=True)

    def until(self, f, secs=5):
        end = time.time() + secs
        while time.time() < end:
            try:
                if value := f():
                    return value
            except Exception:
                pass
            time.sleep(0.05)
        return None

    def start(self, name="app", **env):
        self.name = name
        env = {"SOVIRAE_LOG": "debug", **env}
        self.app = self.b.spawn([APP], x11=True, name=name, env=env)
        self.until(self.windows, 15)
        self.b.settle()

    def log(self):
        return open(f"{self.b.log}/{self.name}.log").read()

    def windows(self):
        return [w for w in self.b.windows() if w["cls"] == "com.sovirae.next" or w["pid"] == self.app.pid]

    def player(self):
        return next((w for w in self.windows() if w["title"] != "Sovirae"), None)

    def said(self, status):
        """How often playback reached a status, such as Playing."""
        return self.log().count(f"playback: {status}")

    def press(self, control, player=None):
        """Clicks a control of the floating player."""
        p = player or self.player()
        right = {"stop": 28, "text": 58, "mute": 88, "speed": 126, "forward": 172, "toggle": 209, "back": 246}[control]
        if p["h"] > HEIGHT and control in ("forward", "toggle", "back"):
            right -= 80  # speed and mute have a row of their own
        self.b.click(p["x"] + p["w"] - right, p["y"] + 33)

    def answer(self, button):
        """Clicks Add or Cancel in the desktop's own dialog."""
        if not self.until(lambda: self.b.focus() == ASK, 12):
            return False
        time.sleep(0.6)
        w = next(w for w in self.b.windows() if w["title"] == ASK)
        self.b.click(w["x"] + (w["w"] - 37 if button == "Add" else 46), w["y"] + 23)
        time.sleep(0.4)
        return True

    def tray(self, label):
        watcher = "org.kde.StatusNotifierWatcher"
        items = self.b.prop(watcher, "/StatusNotifierWatcher", watcher, "RegisteredStatusNotifierItems")
        item = [i.split("/")[0] for i in items if self.b.owned(i.split("/")[0])][-1]
        path = self.b.prop(item, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "Menu")
        menu = self.b.call(item, path, "com.canonical.dbusmenu", "GetLayout", GLib.Variant("(iias)", (0, -1, [])))
        ids = {c[1].get("label"): c[0] for c in menu[1][2]}
        self.b.call(item, path, "com.canonical.dbusmenu", "Event",
                    GLib.Variant("(isvu)", (ids[label], "clicked", GLib.Variant("s", ""), 0)))

    def shot(self, name):
        os.makedirs(SHOTS, exist_ok=True)
        self.b.screenshot(os.path.join(SHOTS, name + ".png"))


def everyday(r):
    b = r.b
    r.start(SOVIRAE_SAY=TEXT)
    r.check("main window opens", r.windows())
    # One question for the clipboard shortcut, one for those used while reading.
    r.check("the desktop asks about both sets of shortcuts", r.answer("Add") and r.answer("Add"))
    r.check("shortcut granted, with readable keys", r.until(lambda: "Ctrl+Shift+Space" in r.log()), r.log()[-300:])
    r.check("reading starts", r.until(lambda: r.said("Playing"), 10), r.log()[-300:])
    r.check("no floating player while the main window is in front", r.until(lambda: not r.player()))

    out = b.root + "/out.txt"
    b.text_window(out)
    editor, text = b.focus(), lambda: open(out).read()
    r.until(lambda: r.player() and r.player()["above"])
    time.sleep(0.8)
    p = r.player()
    r.check("player appears when another app is in front", p and (p["w"], p["h"]) == (WIDTH, HEIGHT), p)
    r.check("player is above others and off the taskbar", p and p["above"] and p["skip_taskbar"], p)
    r.check("showing the player keeps focus in the editor", b.focus() == editor, b.focus())
    b.type("one ")
    r.check("typing goes on", r.until(lambda: text() == "one "), repr(text()))
    b.chord("ctrl", "shift", "space")
    r.check("shortcut works while a Wayland app has focus", r.until(lambda: r.said("Paused") == 1), r.log()[-300:])
    b.type("two ")
    r.check("no stray characters from the shortcut", r.until(lambda: text() == "one two "), repr(text()))
    r.shot("player")
    w = next(w for w in b.windows() if w["title"] == editor)
    b.click(w["x"] + w["w"] // 2, w["y"] + w["h"] // 2)
    time.sleep(0.4)
    r.check("player stays on top when another window is clicked", b.windows()[-1]["w"] == p["w"])

    played = r.said("Playing")
    r.press("toggle")
    r.check("player's Play button works", r.until(lambda: r.said("Playing") > played), r.log()[-300:])
    r.press("toggle")
    r.check("player's Pause button works", r.until(lambda: r.said("Paused") == 2), r.log()[-300:])
    r.check("clicking the player keeps focus in the editor", b.focus() == editor, b.focus())
    b.type("three")
    r.check("typing goes on after the click", r.until(lambda: text() == "one two three"), repr(text()))
    b.drag(p["x"] + 110, p["y"] + 10, p["x"] - 90, p["y"] - 140)
    time.sleep(0.6)
    q = r.player()
    r.check("player can be dragged", (q["x"] - p["x"], q["y"] - p["y"]) == (-200, -150), q)
    r.check("dragging keeps focus in the editor", b.focus() == editor, b.focus())
    right, bottom = 1280 - WIDTH, 800 - HEIGHT
    b.drag(q["x"] + 110, q["y"] + 10, right - 30 + 110, bottom - 30 + 10)
    corner = lambda: (r.player()["x"], r.player()["y"]) == (right - 16, bottom - 16)
    r.check("let go near a corner, it moves there", r.until(corner, 3), r.player())
    find = f'global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_title()=="{editor}")'
    b.js(find + ".make_fullscreen()")
    time.sleep(0.8)
    r.check("player stays above a full-screen app", b.windows()[-1]["w"] == p["w"])
    b.js(find + ".unmake_fullscreen()")

    r.press("text")
    r.check("the text opens, upwards", r.until(lambda: r.player()["h"] == OPEN and r.player()["y"] == 800 - OPEN - 16, 3), r.player())
    r.check("the open player may take the keyboard", r.until(lambda: b.focus() != editor))
    r.shot("player-open")
    r.press("text")
    r.check("closing the text gives the keyboard back", r.until(lambda: b.focus() == editor, 3), b.focus())
    r.check("and keeps the player on top", r.until(lambda: corner() and r.player()["above"], 3), r.player())

    played = r.said("Playing")
    r.tray("Play/Pause")
    r.check("tray: Play/Pause", r.until(lambda: r.said("Playing") > played))
    r.tray("Open Sovirae")
    r.check("tray: Open brings the window forward", r.until(lambda: b.focus() == "Sovirae"), b.focus())
    r.check("the floating player leaves then", r.until(lambda: not r.player()))
    r.tray("Quit Sovirae")
    r.check("tray: Quit", r.until(lambda: r.app.poll() == 0), r.app.poll())
    for i in range(3):
        r.start(f"restart{i}")
        r.check(f"restart {i + 1}: shortcut remembered, no question", r.until(lambda: "shortcuts (always): [" in r.log()) and b.focus() != ASK, b.focus())
        r.app.terminate()
        r.app.wait(5)


def refusal(r):
    b = r.b
    r.start(SOVIRAE_SAY=TEXT)
    r.answer("Cancel")
    r.check("refusing the shortcut leaves the app running",
            r.until(lambda: "shortcuts (always): not allowed" in r.log()) and r.app.poll() is None)
    time.sleep(0.5)
    r.shot("refused")
    b.js('global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_title()=="Sovirae").delete(global.get_current_time())')
    r.check("closing the window keeps the tray", r.until(lambda: not any(w["title"] == "Sovirae" for w in r.windows())) and r.app.poll() is None)
    r.check("and the player appears instead", r.until(lambda: r.player() and r.player()["above"]))
    r.tray("Open Sovirae")
    r.check("tray: Open makes a new window", r.until(lambda: b.focus() == "Sovirae"))
    b.text_window(b.root + "/out.txt")
    r.check("player comes back beside another app", r.until(lambda: r.player() and r.player()["above"]))
    time.sleep(0.6)
    r.press("stop")
    r.check("Close stops the reading and hides the player", r.until(lambda: not r.player() and r.said("Idle")), r.log()[-300:])


def scaled(r, wanted):
    b = r.b
    name = "org.gnome.Mutter.DisplayConfig"
    path = "/org/gnome/Mutter/DisplayConfig"
    serial, monitors, _, _ = b.call(name, path, name, "GetCurrentState")
    monitor = monitors[0]
    mode = next(m for m in monitor[1] if m[6].get("is-current"))
    scale = min(mode[5], key=lambda s: abs(s - wanted))
    b.call(name, path, name, "ApplyMonitorsConfig", GLib.Variant(
        "(uua(iiduba(ssa{sv}))a{sv})", (serial, 1, [(0, 0, scale, 0, True, [(monitor[0][0], mode[0], {})])], {})))
    # A new monitor layout ends the bench's pointer, so use one of the shell's.
    b.js("globalThis.vp=global.stage.get_context().get_backend().get_default_seat().create_virtual_device(0),1")
    now = "global.get_current_time()*1000"
    b.move = lambda x, y: (b.js(f"vp.notify_absolute_motion({now},{x},{y}),1"), time.sleep(0.03))
    b.button = lambda down, code=272: (b.js(f"vp.notify_button({now},1,{int(down)}),1"), time.sleep(0.05))
    # Tells X11 apps the scale, as in a normal session.
    b.spawn(["/usr/libexec/gsd-xsettings"], name="xsettings", env={"GNOME_SETUP_DISPLAY": b.display})
    time.sleep(2.5)
    r.start(SOVIRAE_SAY=TEXT)
    r.answer("Add")
    b.text_window(b.root + "/out.txt")
    r.until(lambda: r.player() and r.player()["above"])
    time.sleep(0.8)
    p = r.player()
    label = f"at {scale:.0%}"
    r.check(f"{label}: player has the right size", p and (p["w"], p["h"]) == (WIDTH, HEIGHT), p)
    b.drag(p["x"] + 110, p["y"] + 10, p["x"] - 40, p["y"] - 90)
    time.sleep(0.5)
    q = r.player()
    r.check(f"{label}: player can be dragged", (q["x"] - p["x"], q["y"] - p["y"]) == (-150, -100), q)
    r.shot(f"scale-{wanted}")


PARTS = {
    "everyday": ("1280x800", everyday),
    "refusal": ("1280x800", refusal),
    "scale-100": ("1920x1080", lambda r: scaled(r, 1.0)),
    "scale-125": ("1920x1080", lambda r: scaled(r, 1.25)),
    "scale-150": ("1920x1080", lambda r: scaled(r, 1.5)),
}


def main():
    if len(sys.argv) > 1:
        size, part = PARTS[sys.argv[1]]
        with Bench(size) as b:
            r = Run(b)
            part(r)
            if not all(r.results):
                print(r.log()[-1500:])
        sys.exit(0 if all(r.results) else 1)
    failed = []
    names = list(PARTS)
    for i in range(0, len(names), 2):  # two desktops at a time
        runs = [(n, subprocess.Popen([sys.executable, __file__, n], stdout=subprocess.PIPE, text=True)) for n in names[i:i + 2]]
        for name, p in runs:
            print(f"== {name}\n{p.communicate(timeout=120)[0].rstrip()}", flush=True)
            if p.returncode:
                failed.append(name)
    print(f"Failed: {', '.join(failed)}" if failed else f"All parts passed. Screenshots: {SHOTS}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
