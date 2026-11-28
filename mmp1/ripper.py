"""Audio-CD lesen und importieren (rippen) mit GStreamer.

* read_disc():  Laufwerk prüfen, Titelanzahl, Längen und MusicBrainz-Disc-ID ermitteln
* Ripper:       Titel nacheinander fehlerkorrigiert (cdparanoia) auslesen, kodieren,
                mit Tags und Cover versehen und in die Mediathek schreiben
"""
import glob
import os
import threading

import gi

gi.require_version("Gst", "1.0")
from gi.repository import GLib, GObject, Gst  # noqa: E402

try:
    gi.require_version("GstTag", "1.0")
    from gi.repository import GstTag  # noqa: E402
except (ValueError, ImportError):
    GstTag = None

from .tagwrite import write_tags  # noqa: E402
from .util import parse_discid_full, rip_target  # noqa: E402

Gst.init(None)

# Ziel-Formate: id -> (Name, Endung, Encoder-Kette, benötigte Elemente)
FORMATS = {
    "flac": ("FLAC (verlustfrei)", "flac",
             "flacenc name=tagger quality=8", ("flacenc",)),
    "alac": ("Apple Lossless (ALAC, .m4a)", "m4a",
             "avenc_alac ! mp4mux name=tagger faststart=true", ("avenc_alac", "mp4mux")),
    "mp3": ("MP3 320 kbit/s", "mp3",
            "lamemp3enc target=bitrate bitrate=320 cbr=true encoding-engine-quality=high ! xingmux ! id3v2mux name=tagger",
            ("lamemp3enc", "xingmux", "id3v2mux")),
    "mp3v0": ("MP3 VBR (V0)", "mp3",
              "lamemp3enc target=quality quality=0 encoding-engine-quality=high ! xingmux ! id3v2mux name=tagger",
              ("lamemp3enc", "xingmux", "id3v2mux")),
    "aac": ("AAC 256 kbit/s (.m4a)", "m4a",
            "fdkaacenc bitrate=256000 ! mp4mux name=tagger faststart=true", ("fdkaacenc", "mp4mux")),
    # Opus kennt nur 48 kHz – hier (und nur hier) wird zwangsläufig umgerechnet.
    "opus": ("Opus 192 kbit/s (48 kHz)", "opus",
             "audioresample quality=10 ! opusenc name=tagger bitrate=192000 ! oggmux",
             ("audioresample", "opusenc", "oggmux")),
    "ogg": ("Ogg Vorbis (Qualität 7)", "ogg",
            "vorbisenc name=tagger quality=0.7 ! oggmux", ("vorbisenc", "oggmux")),
    "wavpack": ("WavPack (verlustfrei)", "wv", "wavpackenc", ("wavpackenc",)),
    "wav": ("WAV (unkomprimiert)", "wav", "wavenc name=tagger", ("wavenc",)),
    "aiff": ("AIFF (unkomprimiert)", "aiff", "aiffmux name=tagger", ("aiffmux",)),
}
DEFAULT_FORMAT = "flac"


def has(name):
    return Gst.ElementFactory.find(name) is not None


def available_formats():
    out = []
    for fid, f in FORMATS.items():
        if not all(has(e) for e in f[3]):
            continue
        if fid == "wavpack" and Gst.version()[:2] < (1, 26):
            continue          # wavpackenc in GStreamer 1.24 erzeugt nicht abspielbare Dateien
        out.append((fid, f[0]))
    return out


def cd_source_name():
    for n in ("cdparanoiasrc", "cdiocddasrc"):
        if has(n):
            return n
    return None


def list_drives():
    """Optische Laufwerke (z. B. /dev/sr0). Leer, wenn keines angeschlossen ist."""
    devs = sorted(glob.glob("/dev/sr[0-9]*"))
    if not devs and os.path.exists("/dev/cdrom"):
        devs = ["/dev/cdrom"]
    return devs


# ======================================================================= CD lesen
def read_disc(device, callback, source=None):
    """Liest die CD im Hintergrund. callback(info|None, fehler|None) im Hauptthread.

    info = {"device", "tracks": [{"number", "length_s"}], "discid", "toc", "cdtext": {...}}
    source: anderes Quell-Element (nur für den Selbsttest ohne CD-Laufwerk).
    """

    def work():
        src_name = source or cd_source_name()
        if not src_name:
            GLib.idle_add(callback, None, "Kein CD-Plugin installiert (gstreamer1.0-plugins-base: cdparanoia)")
            return
        try:
            pipe = Gst.parse_launch("%s name=src ! fakesink sync=false" % src_name)
        except GLib.Error as ex:
            GLib.idle_add(callback, None, str(ex))
            return
        src = pipe.get_by_name("src")
        if device and src.find_property("device") is not None:
            src.set_property("device", device)
        info = {"device": device, "tracks": [], "discid": None, "toc": None, "cdtext": {}}
        bus = pipe.get_bus()
        pipe.set_state(Gst.State.PAUSED)
        err = None
        deadline = GLib.get_monotonic_time() + 40 * 1000000     # langsame Laufwerke brauchen Zeit
        prerolled = False
        while GLib.get_monotonic_time() < deadline:
            msg = bus.timed_pop(200 * Gst.MSECOND)
            if msg is None:
                if prerolled:
                    break
                continue
            t = msg.type
            if t == Gst.MessageType.ERROR:
                e, _d = msg.parse_error()
                err = e.message if e else "Lesefehler"
                break
            if t == Gst.MessageType.TAG:
                tl = msg.parse_tag()
                for key, name in (("discid", "musicbrainz-discid"), ("full", "musicbrainz-discid-full")):
                    ok, v = tl.get_string(name)
                    if ok and v:
                        info[key] = v
                for key, tag in (("album", Gst.TAG_ALBUM), ("artist", Gst.TAG_ALBUM_ARTIST)):
                    ok, v = tl.get_string(tag)
                    if ok and v:
                        info["cdtext"][key] = v
            elif t == Gst.MessageType.TOC:
                toc, _upd = msg.parse_toc()
                tracks = []
                for i, entry in enumerate(toc.get_entries()):
                    ok, start, stop = entry.get_start_stop_times()
                    length = (stop - start) / 1e9 if ok and stop > start else 0
                    title = ""
                    tl = entry.get_tags()
                    if tl is not None:
                        okt, title = tl.get_string(Gst.TAG_TITLE)
                        title = title if okt else ""
                    tracks.append({"number": i + 1, "length_s": length, "title": title})
                if tracks:
                    info["tracks"] = tracks
            elif t == Gst.MessageType.ASYNC_DONE:
                prerolled = True
        if not info["tracks"] and err is None:
            fmt = Gst.Format.get_by_nick("track")
            ok, cnt = pipe.query_duration(fmt) if fmt else (False, 0)
            if ok and cnt > 0:
                info["tracks"] = [{"number": i + 1, "length_s": 0, "title": ""} for i in range(int(cnt))]
        pipe.set_state(Gst.State.NULL)
        info["toc"] = parse_discid_full(info.pop("full", None))
        if err is None and not info["tracks"]:
            err = "Keine Audio-CD im Laufwerk"
        GLib.idle_add(callback, info if not err else None, err)

    threading.Thread(target=work, daemon=True).start()


# ======================================================================= Rippen
def _taglist(meta, t, cover):
    tl = Gst.TagList.new_empty()

    def put(tag, val, mode=Gst.TagMergeMode.REPLACE):
        if val in (None, "", 0):
            return
        gv = GObject.Value()
        gv.init(Gst.tag_get_type(tag))      # z. B. guint für Titelnummer, GstDateTime für Jahr
        gv.set_value(val)
        tl.add_value(mode, tag, gv)

    put(Gst.TAG_TITLE, t.get("title"))
    put(Gst.TAG_ARTIST, t.get("artist") or meta.get("artist"))
    put(Gst.TAG_ALBUM, meta.get("album"))
    put(Gst.TAG_ALBUM_ARTIST, meta.get("artist"))
    put(Gst.TAG_GENRE, meta.get("genre"))
    put(Gst.TAG_TRACK_NUMBER, int(t["number"]))
    put(Gst.TAG_TRACK_COUNT, int(meta.get("track_count") or 0))
    put(Gst.TAG_ALBUM_VOLUME_NUMBER, int(meta.get("disc") or 0) if (meta.get("discs") or 1) > 1 else 0)
    put(Gst.TAG_ALBUM_VOLUME_COUNT, int(meta.get("discs") or 0) if (meta.get("discs") or 1) > 1 else 0)
    year = str(meta.get("year") or "")
    if year.isdigit():
        put(Gst.TAG_DATE_TIME, Gst.DateTime.new_y(int(year)))
    put(Gst.TAG_ENCODER, "thisismade MMP-1")
    if GstTag is not None:
        put(GstTag.TAG_MUSICBRAINZ_ALBUMID, meta.get("mb_release"))
        put(GstTag.TAG_MUSICBRAINZ_TRACKID, t.get("mb_recording"))
        if cover:
            try:
                sample = GstTag.tag_image_data_to_image_sample(cover, GstTag.TagImageType.FRONT_COVER)
                if sample is not None:
                    put(Gst.TAG_IMAGE, sample, Gst.TagMergeMode.APPEND)
            except (TypeError, GLib.Error):
                pass
    return tl


class Ripper(GObject.Object):
    """Importiert ausgewählte Titel einer CD nacheinander.

    Signale:
      progress(titel_index, anteil_titel 0–1, anteil_gesamt 0–1)
      track-done(nummer, pfad)
      finished(anzahl_ok, fehlermeldung_oder_leer)
    """
    __gsignals__ = {
        "progress": (GObject.SignalFlags.RUN_FIRST, None, (int, float, float)),
        "track-done": (GObject.SignalFlags.RUN_FIRST, None, (int, str)),
        "finished": (GObject.SignalFlags.RUN_FIRST, None, (int, str)),
    }

    def __init__(self, device, meta, tracks, fmt, base_dir, cover=None, paranoia=True,
                 source=None):
        super().__init__()
        self.device = device
        self.meta = dict(meta)
        self.meta.setdefault("track_count", len(tracks))
        self.tracks = list(tracks)          # [{"number", "title", "artist", "length_s", ...}]
        self.fmt = fmt if fmt in FORMATS else DEFAULT_FORMAT
        self.base_dir = base_dir
        self.cover = cover
        self.paranoia = paranoia
        self.source = source or cd_source_name()
        self.pipe = None
        self.i = -1
        self.ok = 0
        self.cancelled = False
        self.running = False
        self._timer = 0
        self._tmp = None
        self._dest = None
        self.files = []
        self.tag_errors = []

    def start(self):
        if not self.source:
            self.emit("finished", 0, "Kein CD-Plugin installiert")
            return
        self.running = True
        self._save_cover()
        self._next()

    def cancel(self):
        self.cancelled = True
        self._cleanup(remove_tmp=True)
        self.running = False
        self.emit("finished", self.ok, "Abgebrochen")

    def _save_cover(self):
        if not self.cover or not self.tracks:
            return
        t = self.tracks[0]
        dest = rip_target(self.base_dir, self.meta.get("artist"), self.meta.get("album"),
                          self.meta.get("disc") or 1, self.meta.get("discs") or 1,
                          t["number"], t.get("title"), "x")
        folder = os.path.dirname(dest)
        try:
            os.makedirs(folder, exist_ok=True)
            p = os.path.join(folder, "cover.png" if self.cover[:4] == b"\x89PNG" else "cover.jpg")
            if not os.path.exists(p):
                with open(p, "wb") as f:
                    f.write(self.cover)
        except OSError:
            pass

    def _next(self):
        self._cleanup()
        if self.cancelled:
            return
        self.i += 1
        if self.i >= len(self.tracks):
            self.running = False
            self.emit("progress", len(self.tracks) - 1, 1.0, 1.0)
            self.emit("finished", self.ok, "")
            return
        t = self.tracks[self.i]
        name, ext, chain, _need = FORMATS[self.fmt]
        self._dest = rip_target(self.base_dir, self.meta.get("artist"), self.meta.get("album"),
                                self.meta.get("disc") or 1, self.meta.get("discs") or 1,
                                t["number"], t.get("title"), ext)
        os.makedirs(os.path.dirname(self._dest), exist_ok=True)
        self._tmp = self._dest + ".part"
        if self.source in ("cdparanoiasrc", "cdiocddasrc"):
            src = "%s name=src track=%d" % (self.source, t["number"])
        else:
            src = self.source            # Selbsttest: z. B. "audiotestsrc num-buffers=200"
        desc = "%s ! audioconvert ! %s ! filesink name=sink" % (src, chain)
        try:
            self.pipe = Gst.parse_launch(desc)
        except GLib.Error as ex:
            self.running = False
            self.emit("finished", self.ok, "Pipeline: %s" % ex)
            return
        self.pipe.get_by_name("sink").set_property("location", self._tmp)
        s = self.pipe.get_by_name("src")
        if s is not None:
            if self.device and s.find_property("device") is not None:
                s.set_property("device", self.device)
            if s.find_property("paranoia-mode") is not None:
                try:
                    Gst.util_set_object_arg(s, "paranoia-mode", "fragment+overlap+scratch+repair"
                                            if self.paranoia else "disable")
                except (TypeError, ValueError):
                    pass
            if s.find_property("read-speed") is not None and self.paranoia:
                try:
                    s.set_property("read-speed", 8)        # leiser, weniger Lesefehler
                except TypeError:
                    pass
        tagger = self.pipe.get_by_name("tagger")
        if tagger is not None and isinstance(tagger, Gst.TagSetter):
            # Standard-Merge (KEEP): unsere Tags haben Vorrang, CD-eigene (z. B. Disc-ID) kommen dazu.
            # KEEP_ALL/REPLACE_ALL wirken bei Encodern und Muxern in entgegengesetzter Richtung.
            tagger.merge_tags(_taglist(self.meta, t, self.cover), Gst.TagMergeMode.REPLACE)
        bus = self.pipe.get_bus()
        bus.add_signal_watch()
        bus.connect("message", self._on_msg)
        self.pipe.set_state(Gst.State.PLAYING)
        self._timer = GLib.timeout_add(250, self._poll)

    def _poll(self):
        if self.pipe is None:
            self._timer = 0
            return False
        ok_p, pos = self.pipe.query_position(Gst.Format.TIME)
        ok_d, dur = self.pipe.query_duration(Gst.Format.TIME)
        frac = (pos / dur) if ok_p and ok_d and dur > 0 else 0.0
        frac = max(0.0, min(1.0, frac))
        total = (self.i + frac) / max(1, len(self.tracks))
        self.emit("progress", self.i, frac, total)
        return True

    def _on_msg(self, _bus, msg):
        if msg.type == Gst.MessageType.EOS:
            self.pipe.set_state(Gst.State.NULL)
            t = self.tracks[self.i]
            err = write_tags(self._tmp, self.meta, t, self.cover, ext=FORMATS[self.fmt][1])
            if err:
                self.tag_errors.append(err)
                print("MMP-1:", err)
            try:
                os.replace(self._tmp, self._dest)
                self.ok += 1
                self.files.append(self._dest)
                self.emit("track-done", self.tracks[self.i]["number"], self._dest)
            except OSError as ex:
                self.emit("finished", self.ok, str(ex))
                self.running = False
                return
            self._tmp = None
            GLib.idle_add(lambda: (self._next(), False)[1])
        elif msg.type == Gst.MessageType.ERROR:
            e, _d = msg.parse_error()
            self._cleanup(remove_tmp=True)
            self.running = False
            self.emit("finished", self.ok, "Titel %d: %s" % (self.tracks[self.i]["number"],
                                                              e.message if e else "Fehler"))

    def _cleanup(self, remove_tmp=False):
        if self._timer:
            GLib.source_remove(self._timer)
            self._timer = 0
        if self.pipe is not None:
            bus = self.pipe.get_bus()
            bus.remove_signal_watch()
            self.pipe.set_state(Gst.State.NULL)
            self.pipe = None
        if remove_tmp and self._tmp and os.path.exists(self._tmp):
            try:
                os.remove(self._tmp)
            except OSError:
                pass
            self._tmp = None


def eject(device):
    """CD auswerfen (über GIO, sonst mit dem Programm eject)."""
    try:
        from gi.repository import Gio
        mon = Gio.VolumeMonitor.get()
        for drive in mon.get_connected_drives():
            if drive.get_identifier("unix-device") == device and drive.can_eject():
                drive.eject_with_operation(Gio.MountUnmountFlags.NONE, None, None, None, None)
                return True
    except Exception:  # noqa: BLE001
        pass
    try:
        from gi.repository import Gio
        Gio.Subprocess.new(["eject", device], Gio.SubprocessFlags.NONE)
        return True
    except GLib.Error:
        return False
