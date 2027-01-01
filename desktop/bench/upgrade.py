"""An update from Sovirae 0.1.1 to the packaged app, on a private desktop:

    python3 desktop/bench/upgrade.py Sovirae_0.1.1_amd64.deb build/linux/sovirae_<version>_amd64.deb

Unpacks both packages (nothing is installed), runs 0.1.1 once on copies of this
computer's settings and voices, then the new app on the same copies. Needs the
0.1.1 package and its libraries, and at least one downloaded voice.
"""
import json, os, shutil, struct, subprocess, sys, tempfile, time
from bench import Bench, GLib, HERE
from system import ASK, Port, Run

ID = "com.sovirae.desktop"
REAL = {"config": os.path.expanduser(f"~/.config/{ID}/settings.json"), "models": os.path.expanduser(f"~/.local/share/{ID}/models")}
SHOTS = os.path.join(tempfile.gettempdir(), "sovirae-gate")


class Host(Port):
    """Chrome's helper from the package, on the usual socket."""
    def __init__(self, b, root):
        self.p = subprocess.Popen([root + "/usr/bin/sovirae-native-host", "chrome-extension://jhbbmlhbjhjdepmaebpniefhaoljfgoe/"],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=b.env)
        os.set_blocking(self.p.stdout.fileno(), False)
        self.buffer = b""


class Upgrade(Run):
    def __init__(self, b):
        self.b, self.results = b, []

    def main(self):
        return next((w for w in self.b.windows() if w["title"] == "Sovirae"), None)


def main():
    before_root, root = (tempfile.mkdtemp(prefix="sovirae-package-") for _ in range(2))
    for package, folder in zip(sys.argv[1:3], (before_root, root)):
        subprocess.run(["dpkg-deb", "-x", package, folder], check=True)
    with Bench("1440x900") as b:
        r = Upgrade(b)
        config, data = f"{b.home}/.config/{ID}", f"{b.home}/.local/share/{ID}"
        os.makedirs(config)
        os.makedirs(b.home + "/.config/google-chrome")
        shutil.copy(REAL["config"], config)
        shutil.copytree(REAL["models"], data + "/models")
        read = lambda: json.load(open(config + "/settings.json"))

        old = b.spawn([before_root + "/usr/bin/sovirae"], name="old", env={"GDK_BACKEND": "x11"})
        r.check("0.1.1 opens", r.until(r.main, 15))
        time.sleep(2)
        before = read()
        manifest = b.home + "/.config/google-chrome/NativeMessagingHosts/com.sovirae.bridge.json"
        r.check("0.1.1 registered itself with Chrome", r.until(lambda: os.path.exists(manifest)))
        old.terminate()
        old.wait(8)
        r.until(lambda: not r.main())

        b.env["XDG_DATA_DIRS"] = f"{root}/usr/share:" + b.env.get("XDG_DATA_DIRS", "/usr/share")
        portal, dbus = "org.freedesktop.portal.Desktop", "org.freedesktop.DBus"
        # The portal reads its data folders when it starts.
        for name in ("com.sovirae.desktop", "com.sovirae.desktop.playback"):
            shutil.copy(f"{root}/usr/share/applications/{name}.desktop", b.home + "/.local/share/applications/")
        if b.owned(portal):
            os.kill(b.call(dbus, "/org/freedesktop/DBus", dbus, "GetConnectionUnixProcessID", GLib.Variant("(s)", (portal,)))[0], 15)
        r.name = "new"
        r.app = b.spawn([root + "/usr/bin/sovirae"], x11=True, name="new")
        r.check("the new app opens", r.until(r.main, 15))
        r.check("shortcuts are asked for and granted", r.answer("Add", 15) and r.answer("Add", 15))
        after = read()
        r.check("every setting is kept", all(after.get(k) == v for k, v in before.items()), {k: (v, after.get(k)) for k, v in before.items() if after.get(k) != v})
        r.check("the helpers are found next to the app", r.until(lambda: root in open(manifest).read()), open(manifest).read())
        host = Host(b, root)
        host.send(t="hello", ext="test")
        ack = host.recv("hello.ack")
        r.check("the Chrome extension is still allowed", ack and ack["pairing"] == "paired", ack)
        host.send(t="speak", id="r1", text="The new Sovirae reads this with the voice you chose before. " * 4)
        r.check("a page is accepted", host.recv("speak.accepted"))
        states, end = [], time.time() + 25
        while time.time() < end and "playing" not in str(states[-1:]).lower():
            if m := host.recv("state", secs=1):
                states.append(m)
        r.check("it is read with the downloaded voice", "playing" in str(states[-1:]).lower(), states[-3:])
        time.sleep(2)
        os.makedirs(SHOTS, exist_ok=True)
        b.screenshot(SHOTS + "/upgrade.png")
        host.close()
        if not all(r.results):
            print(open(f"{b.log}/new.log").read()[-1500:])
    shutil.rmtree(before_root)
    shutil.rmtree(root)
    print(f"{sum(r.results)} of {len(r.results)} pass")
    sys.exit(0 if all(r.results) else 1)


if __name__ == "__main__":
    main()
