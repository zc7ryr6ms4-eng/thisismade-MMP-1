"""Diagnose: spielt jede Datei eines Ordners einzeln mit nacktem playbin (ohne MMP-1) an.
Jede Datei in eigenem Prozess, damit ein Absturz nur diese Datei betrifft."""
import os
import subprocess
import sys

CHILD = r'''
import sys, gi
gi.require_version("Gst", "1.0")
from gi.repository import Gst
Gst.init(None)
pb = Gst.ElementFactory.make(sys.argv[2], None)
pb.set_property("uri", Gst.filename_to_uri(sys.argv[1]))
pb.set_property("audio-sink", Gst.ElementFactory.make("fakesink", None))
pb.set_state(Gst.State.PLAYING)
msg = pb.get_bus().timed_pop_filtered(10 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
print("EOS" if msg and msg.type == Gst.MessageType.EOS else ("ERROR " + msg.parse_error()[0].message if msg else "TIMEOUT"))
pb.set_state(Gst.State.NULL)
'''
root = sys.argv[1]
for dp, _d, files in sorted(os.walk(root)):
    for f in sorted(files):
        if f.endswith((".jpg", ".png")):
            continue
        p = os.path.join(dp, f)
        for pbname in ("playbin", "playbin3"):
            r = subprocess.run([sys.executable, "-c", CHILD, p, pbname], capture_output=True, text=True, timeout=60)
            out = (r.stdout.strip() or "") + (" rc=%d" % r.returncode if r.returncode else "")
            err = r.stderr.strip().splitlines()[-1:] if r.returncode else []
            print("%-9s %-45s %s %s" % (pbname, f, out, " ".join(err)))
