"""Native Wayland text window. usage: textwin.py OUT_FILE [TITLE]; writes its text to OUT_FILE on change."""
import sys, gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk
out = sys.argv[1]; title = sys.argv[2] if len(sys.argv) > 2 else "Bench text"
def up(app):
    w = Gtk.ApplicationWindow(application=app, title=title, default_width=500, default_height=320)
    v = Gtk.TextView(); b = v.get_buffer()
    b.connect("changed", lambda b: open(out, "w").write(b.get_text(b.get_start_iter(), b.get_end_iter(), False)))
    w.set_child(v); w.present(); v.grab_focus(); open(out, "w").write("")
a = Gtk.Application(application_id="bench.text.w%d" % (abs(hash(out)) % 10**6)); a.connect("activate", up); a.run([])
