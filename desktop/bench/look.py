"""Drives the app on a private desktop and takes pictures. For development.

    python3 desktop/bench/look.py OUT.png [step ...]

Steps, in order: key:ctrl+comma  click:x,y  type:words  wait:1.5  shot:NAME
Coordinates are relative to the main window. Set SIZE=1280x800, DARK=1,
VOICE=<id>, or SETTINGS='{"rate":1.5}'. MODELS=1 copies in the installed models.
"""
import json, os, shutil, sys, time
from bench import Bench, HERE

APP = os.path.join(os.path.dirname(HERE), "target/debug/sovirae-next")
MODELS = os.path.expanduser("~/.local/share/com.sovirae.desktop/models")


def start(b, **settings):
    b.install_entries(APP)
    if os.environ.get("MODELS"):  # a copy: nothing done here can touch the real ones
        shutil.copytree(MODELS, b.home + "/.local/share/com.sovirae.desktop/models")
    config = b.home + "/.config/com.sovirae.next"
    os.makedirs(config, exist_ok=True)
    json.dump(settings, open(config + "/settings.json", "w"))
    p = b.spawn([APP], x11=True, name="app")
    try:
        b.wait(lambda: main(b), 12, "main window")
    except TimeoutError:
        print(b.windows())
        sys.exit(open(b.log + "/app.log").read()[-4000:])
    # Answer the desktop's one question about shortcuts.
    for _ in range(40):
        if b.focus() == "Add Keyboard Shortcuts":
            time.sleep(0.5)
            b.key("esc", True); b.key("esc", False)
            break
        time.sleep(0.05)
    time.sleep(0.8)
    return p


def main(b):
    return next((w for w in b.windows() if w["title"] == "Sovirae" and w["x11"]), None)


if __name__ == "__main__":
    settings = json.loads(os.environ.get("SETTINGS", "{}"))
    if os.environ.get("DARK"):
        settings["theme"] = "dark"
    if os.environ.get("VOICE"):
        settings["voice"] = os.environ["VOICE"]
    with Bench(os.environ.get("SIZE", "1440x900")) as b:
        start(b, **settings)
        for step in sys.argv[2:]:
            kind, _, value = step.partition(":")
            w = main(b)
            if kind == "key":
                b.chord(*value.split("+"))
            elif kind == "click":
                x, y = value.split(",")
                b.click(w["x"] + float(x), w["y"] + float(y))
            elif kind == "type":
                b.type(value)
            elif kind == "wait":
                time.sleep(float(value))
            elif kind == "shot":
                b.screenshot(value)
            time.sleep(0.25)
        b.screenshot(sys.argv[1])
        print("window", main(b))
        print(open(b.log + "/app.log").read()[-2500:])
