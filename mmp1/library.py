"""Mediathek: Ordner durchsuchen, Tags lesen, in SQLite zwischenspeichern, Alben/Künstler bilden.

Tags werden mit mutagen gelesen (schnell, alle gängigen Formate). Für Dateien,
die mutagen nicht kennt, springt der GStreamer-Discoverer ein – damit landet
alles in der Mediathek, was MMP-1 auch abspielen kann.
"""
import hashlib
import os
import sqlite3
import threading
import time

from .util import (COVER_NAMES, IMAGE_EXT, find_folder_cover, is_audio, natkey,  # noqa: F401
                   path_to_uri, sortkey)

try:
    import mutagen
    from mutagen.id3 import ID3NoHeaderError  # noqa: F401
except ImportError:  # pragma: no cover
    mutagen = None

SCHEMA = """
CREATE TABLE IF NOT EXISTS tracks (
    path TEXT PRIMARY KEY,
    mtime REAL, size INTEGER,
    title TEXT, artist TEXT, albumartist TEXT, album TEXT,
    track INTEGER, disc INTEGER, year TEXT, genre TEXT, composer TEXT,
    duration REAL, codec TEXT, bitrate INTEGER, samplerate INTEGER, bits INTEGER,
    cover TEXT, added REAL, plays INTEGER DEFAULT 0, lastplayed REAL DEFAULT 0,
    loved INTEGER DEFAULT 0
);
CREATE INDEX IF NOT EXISTS i_album ON tracks(albumartist, album);
"""

FIELDS = ("path", "mtime", "size", "title", "artist", "albumartist", "album", "track", "disc",
          "year", "genre", "composer", "duration", "codec", "bitrate", "samplerate", "bits",
          "cover", "added", "plays", "lastplayed", "loved")


# ======================================================================= Tags
def _first(v):
    if v is None:
        return ""
    if isinstance(v, (list, tuple)):
        v = v[0] if v else ""
    if hasattr(v, "text"):
        v = v.text[0] if v.text else ""
    return str(v).strip()


def _num(v):
    s = _first(v)
    if isinstance(v, (list, tuple)) and v and isinstance(v[0], tuple):   # MP4 trkn: [(1, 12)]
        try:
            return int(v[0][0])
        except (TypeError, ValueError, IndexError):
            return 0
    s = s.split("/")[0].strip()
    try:
        return int(s)
    except ValueError:
        return 0


_EASY_KEYS = {
    "title": ("title",), "artist": ("artist",), "albumartist": ("albumartist", "album artist"),
    "album": ("album",), "genre": ("genre",), "date": ("date", "originaldate", "year"),
    "track": ("tracknumber",), "disc": ("discnumber",), "composer": ("composer",),
}


def _cover_from_mutagen(f):
    """Eingebettetes Cover (Bytes) aus einer mutagen-Datei."""
    try:
        tags = f.tags
        if tags is None:
            pics = getattr(f, "pictures", None)
            return pics[0].data if pics else None
        # FLAC
        pics = getattr(f, "pictures", None)
        if pics:
            front = [p for p in pics if getattr(p, "type", 0) == 3]
            return (front or pics)[0].data
        # ID3 (MP3, AIFF, WAV, DSF)
        if hasattr(tags, "getall"):
            apics = tags.getall("APIC")
            if apics:
                front = [p for p in apics if getattr(p, "type", 0) == 3]
                return (front or apics)[0].data
        # MP4
        if "covr" in tags:
            c = tags["covr"]
            return bytes(c[0]) if c else None
        # Ogg Vorbis/Opus: METADATA_BLOCK_PICTURE
        for key in ("metadata_block_picture", "METADATA_BLOCK_PICTURE"):
            if key in tags:
                import base64
                from mutagen.flac import Picture
                try:
                    return Picture(base64.b64decode(tags[key][0])).data
                except (ValueError, TypeError):
                    pass
        # APEv2 (APE, WavPack, Musepack)
        for key in ("Cover Art (Front)", "Cover Art (front)"):
            if key in tags:
                val = tags[key].value
                i = val.find(b"\x00")
                return val[i + 1:] if i >= 0 else val
        # ASF/WMA
        if "WM/Picture" in tags:
            raw = tags["WM/Picture"][0].value
            # Typ(1) Größe(4) MIME(UTF-16, \0\0) Beschreibung(UTF-16, \0\0) Daten
            i, n = 5, 0
            while n < 2 and i < len(raw) - 1:
                if raw[i:i + 2] == b"\x00\x00":
                    n += 1
                i += 2
            return raw[i:]
    except Exception:  # noqa: BLE001 – kaputte Tags dürfen den Scan nie stoppen
        return None
    return None


def read_tags_mutagen(path):
    if mutagen is None:
        return None
    try:
        f = mutagen.File(path)
    except Exception:  # noqa: BLE001
        return None
    if f is None:
        return None
    info = {}
    try:
        easy = mutagen.File(path, easy=True)
    except Exception:  # noqa: BLE001
        easy = None
    src = easy.tags if easy is not None and easy.tags is not None else None
    if src is None and f.tags is not None and hasattr(f.tags, "keys"):
        src = f.tags
    if src is not None:
        lower = {}
        try:
            for k in src.keys():
                lower[str(k).lower()] = src[k]
        except Exception:  # noqa: BLE001
            lower = {}
        # MP4-Atome und ASF-Namen zusätzlich abbilden
        alias = {"\xa9nam": "title", "\xa9art": "artist", "aart": "albumartist", "\xa9alb": "album",
                 "\xa9gen": "genre", "\xa9day": "date", "trkn": "tracknumber", "disk": "discnumber",
                 "\xa9wrt": "composer", "wm/albumtitle": "album", "wm/albumartist": "albumartist",
                 "author": "artist", "wm/genre": "genre", "wm/year": "date",
                 "wm/tracknumber": "tracknumber", "wm/partofset": "discnumber",
                 "wm/composer": "composer", "tit2": "title", "tpe1": "artist", "tpe2": "albumartist",
                 "talb": "album", "tcon": "genre", "tdrc": "date", "trck": "tracknumber",
                 "tpos": "discnumber", "tcom": "composer", "year": "date", "track": "tracknumber",
                 "disc": "discnumber", "album artist": "albumartist"}
        for k, v in list(lower.items()):
            if k in alias and alias[k] not in lower:
                lower[alias[k]] = v
        for key, names in _EASY_KEYS.items():
            for n in names:
                if n in lower:
                    if key in ("track", "disc"):
                        info[key] = _num(lower[n])
                    else:
                        info[key] = _first(lower[n])
                    break
    i = getattr(f, "info", None)
    info["duration"] = float(getattr(i, "length", 0) or 0)
    info["bitrate"] = int(getattr(i, "bitrate", 0) or 0)
    info["samplerate"] = int(getattr(i, "sample_rate", 0) or 0)
    info["bits"] = int(getattr(i, "bits_per_sample", 0) or 0)
    info["codec"] = (getattr(i, "codec", "") or type(f).__name__).upper()
    info["_cover"] = _cover_from_mutagen(f)
    return info


def read_tags_discoverer(path):
    """Ersatzweg über GStreamer – kennt jedes Format, für das ein Plugin installiert ist."""
    try:
        import gi
        gi.require_version("Gst", "1.0")
        gi.require_version("GstPbutils", "1.0")
        from gi.repository import Gst, GstPbutils
    except (ImportError, ValueError):
        return None
    Gst.init(None)
    try:
        disc = GstPbutils.Discoverer.new(5 * Gst.SECOND)
        di = disc.discover_uri(path_to_uri(path))
    except Exception:  # noqa: BLE001 – GLib.Error: Datei nicht abspielbar
        return None
    if not di.get_audio_streams():
        return None
    info = {"duration": di.get_duration() / 1e9}
    a = di.get_audio_streams()[0]
    info["samplerate"] = a.get_sample_rate()
    info["bits"] = a.get_depth()
    info["bitrate"] = a.get_bitrate()
    tl = di.get_tags()
    if tl is not None:
        for key, tag in (("title", Gst.TAG_TITLE), ("artist", Gst.TAG_ARTIST),
                         ("albumartist", Gst.TAG_ALBUM_ARTIST), ("album", Gst.TAG_ALBUM),
                         ("genre", Gst.TAG_GENRE), ("composer", Gst.TAG_COMPOSER),
                         ("codec", Gst.TAG_AUDIO_CODEC)):
            ok, v = tl.get_string(tag)
            if ok and v:
                info[key] = v
        for key, tag in (("track", Gst.TAG_TRACK_NUMBER), ("disc", Gst.TAG_ALBUM_VOLUME_NUMBER)):
            ok, v = tl.get_uint(tag)
            if ok:
                info[key] = v
        ok, dt = tl.get_date_time(Gst.TAG_DATE_TIME)
        if ok and dt and dt.has_year():
            info["date"] = str(dt.get_year())
        else:
            ok, d = tl.get_date(Gst.TAG_DATE)
            if ok and d:
                info["date"] = str(d.get_year())
        for tag in (Gst.TAG_IMAGE, Gst.TAG_PREVIEW_IMAGE):
            ok, sample = tl.get_sample(tag)
            if ok and sample is not None:
                buf = sample.get_buffer()
                ok, mi = buf.map(Gst.MapFlags.READ)
                if ok:
                    info["_cover"] = bytes(mi.data)
                    buf.unmap(mi)
                    break
    return info


def read_tags(path):
    info = read_tags_mutagen(path)
    # z. B. WAV mit RIFF-INFO-Tags: mutagen liest nur ID3 → GStreamer fragen
    if info is None or not info.get("title") or not info.get("album") or not info.get("duration"):
        alt = read_tags_discoverer(path)
        if alt is not None:
            for k, v in (info or {}).items():
                if v and not alt.get(k):
                    alt[k] = v
            info = alt
    return info


# ======================================================================= Mediathek
class Library:
    """Thread-sicherer Zugriff auf die Titel-Datenbank."""

    def __init__(self, db_path, cover_dir):
        self.db_path = db_path
        self.cover_dir = cover_dir
        os.makedirs(cover_dir, exist_ok=True)
        os.makedirs(os.path.dirname(db_path), exist_ok=True)
        self._lock = threading.RLock()
        self.db = sqlite3.connect(db_path, check_same_thread=False)
        self.db.row_factory = sqlite3.Row
        self.db.executescript(SCHEMA)
        self.db.commit()
        self.tracks = {}            # path -> dict
        self.reload()
        self._scan_thread = None
        self.cancel = False

    def close(self):
        with self._lock:
            self.db.close()

    # ---------------------------------------------------------------- Lesen
    def reload(self):
        with self._lock:
            rows = self.db.execute("SELECT * FROM tracks").fetchall()
        self.tracks = {r["path"]: self._finish(dict(r)) for r in rows}

    @staticmethod
    def _finish(t):
        name = os.path.splitext(os.path.basename(t["path"]))[0]
        t["title"] = t.get("title") or name
        t["artist"] = t.get("artist") or t.get("albumartist") or "Unbekannter Interpret"
        t["album"] = t.get("album") or "Unbekanntes Album"
        t["albumartist"] = t.get("albumartist") or t["artist"]
        t["genre"] = t.get("genre") or ""
        t["year"] = (t.get("year") or "")[:4]
        t["uri"] = path_to_uri(t["path"])
        t["ext"] = os.path.splitext(t["path"])[1][1:].upper()
        return t

    def all_tracks(self):
        return list(self.tracks.values())      # Schnappschuss: der Scan-Thread fügt parallel ein

    def albums(self):
        """Alben mit Titeln, sortiert nach Interpret und Name."""
        groups = {}
        for t in list(self.tracks.values()):
            key = (t["albumartist"].casefold(), t["album"].casefold())
            g = groups.get(key)
            if g is None:
                g = groups[key] = {"key": "%s\x1f%s" % key, "album": t["album"],
                                   "artist": t["albumartist"], "tracks": [], "year": "",
                                   "genre": "", "cover": None, "added": 0}
            g["tracks"].append(t)
            g["year"] = g["year"] or t["year"]
            g["genre"] = g["genre"] or t["genre"]
            g["cover"] = g["cover"] or t.get("cover")
            g["added"] = max(g["added"], t.get("added") or 0)
        for g in groups.values():
            g["tracks"].sort(key=lambda t: (t.get("disc") or 1, t.get("track") or 0, natkey(t["path"])))
            g["duration"] = sum(t.get("duration") or 0 for t in g["tracks"])
        return sorted(groups.values(), key=lambda g: (sortkey(g["artist"]), sortkey(g["album"])))

    def artists(self):
        names = {}
        for t in list(self.tracks.values()):
            names.setdefault(t["albumartist"].casefold(), t["albumartist"])
        return sorted(names.values(), key=sortkey)

    def genres(self):
        names = {}
        for t in list(self.tracks.values()):
            if t["genre"]:
                names.setdefault(t["genre"].casefold(), t["genre"])
        return sorted(names.values(), key=sortkey)

    def get(self, path):
        return self.tracks.get(path)

    def cover_path(self, key):
        if not key:
            return None
        p = os.path.join(self.cover_dir, key)
        return p if os.path.exists(p) else None

    # ---------------------------------------------------------------- Schreiben
    def _store_cover(self, data, folder):
        """Cover als Datei im Cache ablegen; Name = Hash → gleiche Cover nur einmal."""
        if data:
            h = hashlib.sha1(data).hexdigest()[:20]
            ext = ".png" if data[:8] == b"\x89PNG\r\n\x1a\n" else ".jpg"
            name = h + ext
            p = os.path.join(self.cover_dir, name)
            if not os.path.exists(p):
                try:
                    with open(p + ".tmp", "wb") as f:
                        f.write(data)
                    os.replace(p + ".tmp", p)
                except OSError:
                    return None
            return name
        if not folder:
            return None
        fc = find_folder_cover(folder)
        if fc:
            try:
                st = os.stat(fc)
            except OSError:
                return None
            h = hashlib.sha1(("%s|%d|%d" % (fc, st.st_size, int(st.st_mtime))).encode()).hexdigest()[:20]
            name = h + os.path.splitext(fc)[1].lower()
            p = os.path.join(self.cover_dir, name)
            if not os.path.exists(p):
                try:
                    with open(fc, "rb") as src, open(p + ".tmp", "wb") as dst:
                        dst.write(src.read())
                    os.replace(p + ".tmp", p)
                except OSError:
                    return None
            return name
        return None

    def add_file(self, path, st=None, commit=True):
        try:
            st = st or os.stat(path)
        except OSError:
            return None
        info = read_tags(path)
        if info is None:
            return None
        row = {
            "path": path, "mtime": st.st_mtime, "size": st.st_size,
            "title": info.get("title", ""), "artist": info.get("artist", ""),
            "albumartist": info.get("albumartist", ""), "album": info.get("album", ""),
            "track": info.get("track") or 0, "disc": info.get("disc") or 0,
            "year": (info.get("date") or "")[:4], "genre": info.get("genre", ""),
            "composer": info.get("composer", ""), "duration": info.get("duration") or 0,
            "codec": info.get("codec", ""), "bitrate": info.get("bitrate") or 0,
            "samplerate": info.get("samplerate") or 0, "bits": info.get("bits") or 0,
            "cover": self._store_cover(info.get("_cover"), os.path.dirname(path)),
        }
        with self._lock:
            old = self.db.execute("SELECT added, plays, lastplayed, loved FROM tracks WHERE path=?",
                                  (path,)).fetchone()
            row["added"] = old["added"] if old else time.time()
            row["plays"] = old["plays"] if old else 0
            row["lastplayed"] = old["lastplayed"] if old else 0
            row["loved"] = old["loved"] if old else 0
            self.db.execute("INSERT OR REPLACE INTO tracks (%s) VALUES (%s)"
                            % (",".join(FIELDS), ",".join("?" * len(FIELDS))),
                            [row[k] for k in FIELDS])
            if commit:
                self.db.commit()
        self.tracks[path] = self._finish(dict(row))
        return self.tracks[path]

    def remove(self, paths):
        with self._lock:
            self.db.executemany("DELETE FROM tracks WHERE path=?", [(p,) for p in paths])
            self.db.commit()
        for p in paths:
            self.tracks.pop(p, None)

    def mark_played(self, path):
        t = self.tracks.get(path)
        if not t:
            return
        t["plays"] = (t.get("plays") or 0) + 1
        t["lastplayed"] = time.time()
        with self._lock:
            self.db.execute("UPDATE tracks SET plays=?, lastplayed=? WHERE path=?",
                            (t["plays"], t["lastplayed"], path))
            self.db.commit()

    def set_loved(self, path, loved):
        t = self.tracks.get(path)
        if t:
            t["loved"] = 1 if loved else 0
            with self._lock:
                self.db.execute("UPDATE tracks SET loved=? WHERE path=?", (t["loved"], path))
                self.db.commit()

    def set_album_cover(self, tracks, data, write_folder=True):
        """Cover für ein Album setzen: in den Original-Ordner (cover.jpg, falls dort keins
        liegt und der Ordner beschreibbar ist) und in den Cache. Liefert den Cache-Namen."""
        if not data or not tracks:
            return None, []
        written = []
        if write_folder:
            for folder in sorted({os.path.dirname(t["path"]) for t in tracks}):
                if find_folder_cover(folder) is not None:
                    continue                    # Original nie überschreiben
                ext = ".png" if data[:8] == b"\x89PNG\r\n\x1a\n" else ".jpg"
                p = os.path.join(folder, "cover" + ext)
                try:
                    with open(p + ".part", "wb") as f:
                        f.write(data)
                    os.replace(p + ".part", p)
                    written.append(p)
                except OSError:
                    pass                        # schreibgeschützt (NAS, CD …) → nur Cache
        name = self._store_cover(data, None)
        with self._lock:
            for t in tracks:
                t["cover"] = name
                self.db.execute("UPDATE tracks SET cover=? WHERE path=?", (name, t["path"]))
            self.db.commit()
        return name, written

    def tracks_in(self, folder):
        root = os.path.join(os.path.abspath(folder), "")
        return [t for t in list(self.tracks.values()) if t["path"].startswith(root)]

    # ---------------------------------------------------------------- Scannen
    def scan(self, folders, progress=None, done=None, prune=True):
        """Durchsucht Ordner im Hintergrund. progress(n_neu, n_gesehen, pfad), done(neu, entfernt).

        Die Rückrufe kommen aus dem Arbeits-Thread; der Aufrufer reicht sie per GLib.idle_add weiter.
        """
        if self._scan_thread and self._scan_thread.is_alive():
            return False
        self.cancel = False

        def work():
            seen = set()
            new = 0
            count = 0
            last = 0.0
            visited = set()
            folder_cover = {}
            for folder in folders:
                if not folder or not os.path.isdir(folder):
                    continue
                for root, dirs, files in os.walk(folder, followlinks=True):
                    if self.cancel:
                        break
                    try:
                        st_dir = os.stat(root)
                        ident = (st_dir.st_dev, st_dir.st_ino)
                    except OSError:
                        dirs[:] = []
                        continue
                    if ident in visited:          # Symlink-Schleife oder doppelt eingetragener Ort
                        dirs[:] = []
                        continue
                    visited.add(ident)
                    dirs[:] = sorted(d for d in dirs if not d.startswith("."))
                    for name in sorted(files):
                        if self.cancel:
                            break
                        if name.startswith(".") or not is_audio(name):
                            continue
                        p = os.path.join(root, name)
                        seen.add(p)
                        count += 1
                        try:
                            st = os.stat(p)
                        except OSError:
                            continue
                        old = self.tracks.get(p)
                        if old and abs((old.get("mtime") or 0) - st.st_mtime) < 1 and old.get("size") == st.st_size:
                            if not old.get("cover"):     # später abgelegtes cover.jpg übernehmen
                                if root not in folder_cover:
                                    folder_cover[root] = self._store_cover(None, root)
                                name = folder_cover[root]
                                if name:
                                    old["cover"] = name
                                    with self._lock:
                                        self.db.execute("UPDATE tracks SET cover=? WHERE path=?", (name, p))
                            continue
                        if self.add_file(p, st, commit=False):
                            new += 1
                        now = time.monotonic()
                        if progress and now - last > 0.3:
                            last = now
                            with self._lock:
                                self.db.commit()
                            progress(new, count, p)
            with self._lock:
                self.db.commit()
            removed = []
            if prune and not self.cancel:
                roots = [os.path.join(os.path.abspath(f), "") for f in folders if f and os.path.isdir(f)]
                # Nur innerhalb der gerade gelesenen Orte aufräumen – Titel auf nicht
                # eingehängten Laufwerken (NAS, USB) behalten Zähler und Lieblings-Status.
                for p in list(self.tracks):
                    if any(p.startswith(r) for r in roots) and p not in seen:
                        removed.append(p)
                if removed:
                    self.remove(removed)
            if done:
                done(new, len(removed))

        self._scan_thread = threading.Thread(target=work, daemon=True)
        self._scan_thread.start()
        return True

    def scanning(self):
        return bool(self._scan_thread and self._scan_thread.is_alive())
