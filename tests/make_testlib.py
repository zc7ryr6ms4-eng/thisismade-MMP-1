"""Erzeugt eine Test-Mediathek in vielen Formaten mit GStreamer (für den Selbsttest in CI).

    python3 tests/make_testlib.py <zielordner>   → gibt die Anzahl erzeugter Audiodateien aus
"""
import os
import sys

import gi

gi.require_version("Gst", "1.0")
from gi.repository import Gst  # noqa: E402

Gst.init(None)
OUT = sys.argv[1]
A = os.path.join(OUT, "Artist A", "Album A")
B = os.path.join(OUT, "Artist B", "Album B (Hi-Res)")
os.makedirs(A, exist_ok=True)
os.makedirs(B, exist_ok=True)

FILES = [
    (B, "01 Hi-Res.flac", "Hi-Res", "Artist B", "Album B (Hi-Res)", 1,
     "rate=96000", "audio/x-raw,format=S24_32LE ! flacenc"),
    (A, "01 Eins.mp3", "Eins", "Artist A", "Album A", 1, "rate=44100", "lamemp3enc ! id3v2mux"),
    (A, "02 Zwei.ogg", "Zwei", "Artist A", "Album A", 2, "rate=44100", "vorbisenc ! oggmux"),
    (A, "03 Drei.opus", "Drei", "Artist A", "Album A", 3, "rate=48000", "opusenc ! oggmux"),
    (A, "04 Vier.m4a", "Vier", "Artist A", "Album A", 4, "rate=44100", "avenc_aac ! mp4mux"),
    (A, "05 Fuenf.wav", "Fuenf", "Artist A", "Album A", 5, "rate=44100,format=S16LE", "wavenc"),
    (A, "06 Sechs.wv", "Sechs", "Artist A", "Album A", 6, "rate=44100", "wavpackenc"),
    (A, "07 Sieben.aiff", "Sieben", "Artist A", "Album A", 7, "rate=44100,format=S16BE", "aiffmux"),
    (A, "08 Acht.flac", "Acht", "Artist A", "Album A", 8, "rate=44100,format=S16LE", "flacenc"),
    (A, "09 Neun.m4a", "Neun", "Artist A", "Album A", 9, "rate=44100", "avenc_alac ! mp4mux"),
    (A, "10 Zehn.wma", "Zehn", "Artist A", "Album A", 10, "rate=44100", "avenc_wmav2 ! asfmux"),
    (A, "11 Elf.mka", "Elf", "Artist A", "Album A", 11, "rate=44100,format=S16LE", "flacenc ! matroskamux"),
]


def run(desc, setup=None):
    try:
        p = Gst.parse_launch(desc)
    except Exception as ex:  # noqa: BLE001
        return str(ex)
    if setup:
        setup(p)
    p.set_state(Gst.State.PLAYING)
    msg = p.get_bus().timed_pop_filtered(30 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
    err = None
    if msg is None:
        err = "Zeitüberschreitung"
    elif msg.type == Gst.MessageType.ERROR:
        err = msg.parse_error()[0].message
    p.set_state(Gst.State.NULL)
    return err


n = 0
for folder, name, title, artist, album, nr, caps, enc in FILES:
    path = os.path.join(folder, name)
    rate = int(caps.split("rate=")[1].split(",")[0])
    desc = ("audiotestsrc num-buffers=50 samplesperbuffer=%d freq=%d ! audio/x-raw,channels=2,%s ! "
            "audioconvert ! taginject name=tags ! %s ! filesink name=out"
            % (rate // 10, 300 + nr * 40, caps, enc))

    def setup(p, path=path, title=title, artist=artist, album=album, nr=nr):
        p.get_by_name("out").set_property("location", path)
        p.get_by_name("tags").set_property(
            "tags", 'title="%s",artist="%s",album="%s",track-number=(uint)%d' % (title, artist, album, nr))

    err = run(desc, setup)
    if err is None:
        # nur Dateien behalten, die GStreamer selbst wieder lesen kann (wavpackenc 1.24 z. B. nicht)
        err = run("filesrc name=out ! decodebin ! audioconvert ! fakesink",
                  lambda p, path=path: p.get_by_name("out").set_property("location", path))
    if err is None and os.path.getsize(path) > 0:
        n += 1
        print("ok  ", path, file=sys.stderr)
    else:
        print("FEHLT", path, err, file=sys.stderr)
        if os.path.exists(path):
            os.remove(path)

cover = os.path.join(A, "cover.jpg")
err = run("videotestsrc num-buffers=1 ! video/x-raw,width=400,height=400 ! jpegenc ! filesink name=out",
          lambda p: p.get_by_name("out").set_property("location", cover))
if err is None:
    with open(cover, "rb") as f, open(os.path.join(OUT, "cover-test.jpg"), "wb") as g:
        g.write(f.read())
else:
    print("Cover FEHLT", err, file=sys.stderr)
print(n)
