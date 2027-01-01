"""Private headless GNOME session for tests. Everything runs on its own buses, HOME and runtime dir.

    from bench import Bench
    with Bench() as b:
        p = b.spawn(["app"], x11=True)      # x11=True removes WAYLAND_DISPLAY
        b.text_window("/path/out.txt")      # native Wayland editor
        b.move(x,y); b.click(x,y); b.drag(x1,y1,x2,y2); b.type("hello"); b.chord("ctrl","shift","space")
        b.screenshot("/path/a.png"); b.focus(); b.windows(); b.js("1+1")
"""
import os, re, shutil, signal, subprocess, sys, time, json, tempfile
import gi
from gi.repository import Gio, GLib
HERE = os.path.dirname(os.path.abspath(__file__))
K = dict(esc=1, minus=12, equal=13, backspace=14, tab=15, enter=28, ctrl=29, shift=42, alt=56, space=57, super=125,
         up=103, left=105, right=106, down=108, comma=51, dot=52, slash=53, semicolon=39, apostrophe=40)
for row, start in (("1234567890", 2), ("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)):
    for i, c in enumerate(row): K[c] = start + i
CH = {" ": "space", "\n": "enter", ".": "dot", ",": "comma", "-": "minus", "/": "slash", ";": "semicolon", "'": "apostrophe"}

class Bench:
    def __init__(self, size="1280x800", keep=False):
        self.size, self.keep, self.procs = size, keep, []
        self.root = tempfile.mkdtemp(prefix="sovirae-bench-")
        j = lambda *a: os.path.join(self.root, *a)
        self.home, self.run, self.log = j("home"), j("run"), j("logs")
        for d in (self.home, self.run, self.log, j("home/.config"), j("home/.local/share/applications"), j("home/.cache"), j("home/.local/state")): os.makedirs(d)
        os.chmod(self.run, 0o700)
        keep_vars = ("PATH", "LANG", "USER", "LOGNAME", "SHELL", "XDG_DATA_DIRS", "XDG_CONFIG_DIRS")
        self.env = {k: os.environ[k] for k in keep_vars if k in os.environ}
        self.env.update(HOME=self.home, XDG_CONFIG_HOME=j("home/.config"), XDG_DATA_HOME=j("home/.local/share"),
            XDG_CACHE_HOME=j("home/.cache"), XDG_STATE_HOME=j("home/.local/state"), XDG_RUNTIME_DIR=self.run,
            XDG_CURRENT_DESKTOP="ubuntu:GNOME", XDG_SESSION_TYPE="wayland", XDG_SESSION_DESKTOP="ubuntu",
            DESKTOP_SESSION="ubuntu", GNOME_SHELL_SESSION_MODE="ubuntu", WAYLAND_DISPLAY="bench-0", NO_AT_BRIDGE="1",
            GSETTINGS_BACKEND="dconf")
    def __enter__(self):
        try: self._start(); return self
        except BaseException: self.stop(); raise
    def __exit__(self, *a): self.stop()
    def _popen(self, cmd, name, env=None, **kw):
        f = open(os.path.join(self.log, name + ".log"), "wb")
        p = subprocess.Popen(cmd, env=env or self.env, stdout=kw.pop("stdout", f), stderr=f, stdin=subprocess.DEVNULL, start_new_session=True, cwd=self.home, **kw)
        self.procs.append(p); return p
    def _sound(self):
        """A sound card that plays to nowhere in real time. The session manager may not look for real devices."""
        config = self.home + "/.config/"
        for d in ("wireplumber/wireplumber.conf.d", "pipewire/pipewire.conf.d"): os.makedirs(config + d)
        off = " ".join(m + " = disabled" for m in ("monitor.alsa", "monitor.alsa-midi", "monitor.bluez", "monitor.bluez-midi", "monitor.v4l2", "monitor.libcamera"))
        open(config + "wireplumber/wireplumber.conf.d/bench.conf", "w").write("wireplumber.profiles = { main = { " + off + " } }\n")
        open(config + "pipewire/pipewire.conf.d/bench.conf", "w").write("context.objects = [ { factory = adapter args = { factory.name = support.null-audio-sink node.name = quiet media.class = Audio/Sink audio.position = [ FL FR ] } } ]\n")
        open(self.home + "/.asoundrc", "w").write("pcm.!default { type pipewire }\nctl.!default { type pipewire }\n")
    def _bus(self, kind):
        # "system" is a private stand-in, so the shell never talks to the real logind, network or power services.
        cfg = "--session" if kind == "session" else "--config-file=" + os.path.join(self.root, "system.conf")
        if kind == "system":
            open(os.path.join(self.root, "system.conf"), "w").write('<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd"><busconfig><type>custom</type><listen>unix:path=%s/system_bus</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>' % self.run)
        args = ["dbus-daemon", cfg, "--nofork", "--nopidfile", "--print-address=1"]
        if kind == "session": args.append("--address=unix:path=%s/bus" % self.run)
        p = self._popen(args, "dbus-" + kind, stdout=subprocess.PIPE)
        return p.stdout.readline().decode().strip()
    def _start(self):
        self.env["DBUS_SYSTEM_BUS_ADDRESS"] = self._bus("system")
        self.env["DBUS_SESSION_BUS_ADDRESS"] = self.addr = self._bus("session")
        assert self.run in self.addr and self.addr != os.environ.get("DBUS_SESSION_BUS_ADDRESS")
        for s, k, v in (("org.gnome.shell", "welcome-dialog-last-shown-version", "'999'"), ("org.gnome.shell", "disable-user-extensions", "false"),
            ("org.gnome.shell", "enabled-extensions", "['ubuntu-appindicators@ubuntu.com']"),
            ("org.gnome.desktop.screensaver", "lock-enabled", "false"),
            ("org.gnome.system.wsdd", "display-mode", "'disabled'"),   # its helper would outlive the session
            ("org.gnome.mutter", "auto-maximize", "false"),   # clicks need a predictable window size
            ("org.gnome.desktop.session", "idle-delay", "0")):
            subprocess.run(["gsettings", "set", s, k, v], env=self.env, check=True, stderr=subprocess.DEVNULL, timeout=15)
        assert os.path.exists(os.path.join(self.home, ".config/dconf/user")), "settings did not go to the private dconf"
        self._sound()
        self._popen(["pipewire"], "pipewire")
        self._wait(lambda: os.path.exists(self.run + "/pipewire-0"), 5, "pipewire")
        self._popen(["wireplumber"], "wireplumber")
        self.shell = self._popen(["gnome-shell", "--headless", "--virtual-monitor", self.size, "--wayland-display", "bench-0", "--unsafe-mode"], "shell")
        self.con = Gio.DBusConnection.new_for_address_sync(self.addr, Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None)
        self._wait(lambda: self.shell.poll() is None and self.owned("org.gnome.Mutter.RemoteDesktop") and self.owned("org.gnome.Shell"), 25, "gnome-shell")
        self._wait(lambda: self.js("Main.layoutManager._startingUp") is False, 15, "shell startup")
        self.js("Main.overview.hide()")
        m = None
        def disp():
            nonlocal m
            m = re.search(r"public X11 display (:\d+)", open(self.log + "/shell.log", errors="replace").read()); return m
        self._wait(disp, 10, "X display")
        self.env["DISPLAY"] = self.display = m.group(1)
        assert self.display != os.environ.get("DISPLAY"), "would reach the real X display"
        auth = [f for f in os.listdir(self.run) if f.startswith(".mutter-Xwaylandauth")]
        if auth: self.env["XAUTHORITY"] = os.path.join(self.run, auth[0])
        subprocess.run(["dbus-update-activation-environment", "DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP"], env=self.env, check=False, stderr=subprocess.DEVNULL, timeout=10)
        self._input()
    def _input(self):
        RD, SC = "org.gnome.Mutter.RemoteDesktop", "org.gnome.Mutter.ScreenCast"
        self.rd = self.call(RD, "/org/gnome/Mutter/RemoteDesktop", RD, "CreateSession")[0]
        sid = self.call(RD, self.rd, "org.freedesktop.DBus.Properties", "Get", GLib.Variant("(ss)", (RD + ".Session", "SessionId")))[0]
        sc = self.call(SC, "/org/gnome/Mutter/ScreenCast", SC, "CreateSession", GLib.Variant("(a{sv})", ({"remote-desktop-session-id": GLib.Variant("s", sid)},)))[0]
        self.stream = self.call(SC, sc, SC + ".Session", "RecordMonitor", GLib.Variant("(sa{sv})", ("", {})))[0]
        self.call(RD, self.rd, RD + ".Session", "Start")
        self.move(5, 400); self.chord('shift'); time.sleep(0.2)   # first key only creates the virtual keyboard
    def _rd(self, m, sig, *a): self.call("org.gnome.Mutter.RemoteDesktop", self.rd, "org.gnome.Mutter.RemoteDesktop.Session", m, GLib.Variant(sig, a))
    def call(self, dest, path, iface, method, args=None, timeout=15000):
        return self.con.call_sync(dest, path, iface, method, args, None, Gio.DBusCallFlags.NONE, timeout, None).unpack()
    def owned(self, name):
        return self.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", GLib.Variant("(s)", (name,)))[0]
    def prop(self, dest, path, iface, name): return self.call(dest, path, "org.freedesktop.DBus.Properties", "Get", GLib.Variant("(ss)", (iface, name)))[0]
    def _wait(self, f, t, what):
        end = time.time() + t
        while time.time() < end:
            try:
                r = f()
                if r: return r
            except GLib.Error: pass
            time.sleep(0.1)
        raise TimeoutError("timed out: %s (logs in %s)" % (what, self.log))
    wait = _wait
    # --- inspect (shell runs in unsafe mode, private instance only)
    def js(self, code):
        ok, r = self.call("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "Eval", GLib.Variant("(s)", (code,)))
        if not ok: raise RuntimeError("js: " + r)
        return json.loads(r) if r else None
    def focus(self): return self.js("global.display.focus_window ? global.display.focus_window.get_title() || global.display.focus_window.get_wm_class() || '?' : null")
    def windows(self):
        """Bottom-to-top list of every window actor, override-redirect ones included."""
        return self.js("global.get_window_actors().map(a=>{const w=a.meta_window,r=w.get_frame_rect();return {title:w.get_title(),cls:w.get_wm_class(),pid:w.get_pid(),x:r.x,y:r.y,w:r.width,h:r.height,above:w.is_above(),layer:w.get_layer(),override:w.is_override_redirect(),x11:w.get_client_type()===1,skip_taskbar:w.is_skip_taskbar(),visible:a.visible}})")
    def screenshot(self, path):
        ok, used = self.call("org.gnome.Shell.Screenshot", "/org/gnome/Shell/Screenshot", "org.gnome.Shell.Screenshot", "Screenshot", GLib.Variant("(bbs)", (True, False, os.path.abspath(path))))
        assert ok; return used
    # --- input
    def move(self, x, y): self._rd("NotifyPointerMotionAbsolute", "(sdd)", self.stream, float(x), float(y)); time.sleep(0.03)
    def button(self, down, code=272): self._rd("NotifyPointerButton", "(ib)", code, down); time.sleep(0.04)
    def click(self, x, y, code=272): self.move(x, y); self.button(True, code); self.button(False, code); time.sleep(0.15)
    def drag(self, x1, y1, x2, y2, steps=20):
        self.move(x1, y1); self.button(True)
        for i in range(1, steps + 1): self.move(x1 + (x2 - x1) * i / steps, y1 + (y2 - y1) * i / steps)
        self.button(False); time.sleep(0.15)
    def key(self, code, down): self._rd("NotifyKeyboardKeycode", "(ub)", K.get(code, code), down); time.sleep(0.015)
    def chord(self, *keys):
        for k in keys: self.key(k, True)
        for k in reversed(keys): self.key(k, False)
        time.sleep(0.1)
    def type(self, text):
        for c in text: self.chord(*(["shift"] if c.isupper() else []), CH.get(c, c.lower()))
    # --- apps
    def spawn(self, cmd, x11=False, name=None, env=None):
        e = dict(self.env, **(env or {}))
        if x11: e.pop("WAYLAND_DISPLAY", None)
        return self._popen(cmd, name or "app%d" % len(self.procs), env=e)
    def install_entries(self, app):
        """The app's desktop entries; the portal grants shortcuts by them."""
        for name in ("com.sovirae.next", "com.sovirae.next.playback"):
            entry = open(os.path.join(HERE, "../assets", name + ".desktop")).read().replace("@EXEC@", app)
            open(os.path.join(self.home, ".local/share/applications", name + ".desktop"), "w").write(entry)
        # The portal watches for new entries, but with several desktops at once
        # the system can run out of watches. A fresh one reads them.
        time.sleep(1); portal, dbus = "org.freedesktop.portal.Desktop", "org.freedesktop.DBus"
        if self.owned(portal):
            pid = self.call(dbus, "/org/freedesktop/DBus", dbus, "GetConnectionUnixProcessID", GLib.Variant("(s)", (portal,)))[0]
            assert ("XDG_RUNTIME_DIR=" + self.run).encode() in open("/proc/%d/environ" % pid, "rb").read().split(b"\0")
            os.kill(pid, signal.SIGTERM); self._wait(lambda: not self.owned(portal), 5, "portal to stop")
    def settle(self, title="Sovirae", width=1080, height=720):
        """Gives the main window its usual size. GNOME now and then misses the
        width of its shadow and opens it 40 px larger, which moves every control."""
        w = 'global.get_window_actors().map(a=>a.meta_window).find(w=>w.get_title()=="%s")' % title
        size = lambda: self.js("(r=>[r.width,r.height])(%s.get_frame_rect())" % w)
        time.sleep(0.3)
        if size() != [width, height]:
            self.js("(w=>{if(w.is_maximized())w.unmaximize();const r=w.get_frame_rect();w.move_resize_frame(false,r.x,r.y,%d,%d);return 1})(%s)" % (width, height, w))
            try: self._wait(lambda: size() == [width, height], 3, "window size")
            except TimeoutError: pass   # a scaled screen may be too small for it
            time.sleep(0.2)
    def text_window(self, out, title="Bench text"):
        p = self.spawn([sys.executable, os.path.join(HERE, "textwin.py"), out, title], env={"GDK_BACKEND": "wayland"}, name="text-" + re.sub(r"\W", "", title))
        self.wait(lambda: any(w["title"] == title for w in self.windows()), 15, title); self.wait(lambda: self.focus() == title, 5, title + " focus"); time.sleep(0.3); return p
    def stop(self):
        # Descendants of our own bus daemons (activated services) carry our runtime dir in their environment.
        mine = ("XDG_RUNTIME_DIR=" + self.run).encode(); pids = []
        for d in os.listdir("/proc"):
            if d.isdigit() and int(d) != os.getpid():
                try:
                    if mine in open("/proc/%s/environ" % d, "rb").read().split(b"\0"): pids.append(int(d))
                except OSError: pass
        for sig in (signal.SIGTERM, signal.SIGKILL):
            for p in pids:
                try: os.kill(p, sig)
                except OSError: pass
            end = time.time() + 3
            while time.time() < end and any(p.poll() is None for p in self.procs): time.sleep(0.05)
        self.left = [p for p in pids if os.path.exists("/proc/%d" % p) and open("/proc/%d/stat" % p).read().split(")")[1].split()[0] != "Z"]
        if not self.keep: shutil.rmtree(self.root, ignore_errors=True)
if __name__ == "__main__":
    with Bench(keep=True) as b:
        print("DISPLAY", b.display, "root", b.root); sys.exit(b.spawn(sys.argv[1:], name="cmd").wait())
