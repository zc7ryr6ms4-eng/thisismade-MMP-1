"""MMP-1 – Anwendung: Wiedergabe-Warteschlange, Einstellungen, Orte, Cover-Automatik, Selbsttest."""
import json
import os
import random
import sys
import threading
import time

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gio, GLib, Gtk  # noqa: E402

from . import coverart  # noqa: E402
from .engine import Engine, install_missing  # noqa: E402
from .library import Library  # noqa: E402
from .mpris import Mpris  # noqa: E402
from .util import APP_ID, APP_NAME, APP_SLUG, VERSION, fmt_time, parse_m3u, is_audio  # noqa: E402

MAX_LOCATIONS = 40
SELFTEST = os.environ.get("MMP1_SELFTEST")


def config_dir():
    d = os.path.join(GLib.get_user_config_dir(), APP_SLUG)
    os.makedirs(d, exist_ok=True)
    return d


def data_dir():
    d = os.path.join(GLib.get_user_data_dir(), APP_SLUG)
    os.makedirs(d, exist_ok=True)
    return d


def cache_dir():
    d = os.path.join(GLib.get_user_cache_dir(), APP_SLUG)
    os.makedirs(d, exist_ok=True)
    return d


def music_dir():
    d = GLib.get_user_special_dir(GLib.UserDirectory.DIRECTORY_MUSIC)
    if d and os.path.isdir(d):
        return d
    for n in ("Musik", "Music"):
        p = os.path.expanduser("~/" + n)
        if os.path.isdir(p):
            return p
    return os.path.expanduser("~")


DEFAULTS = {
    "locations": [],
    "volume": 100,                  # 100 % = bit-perfect
    "repeat": 0,
    "shuffle": False,
    "keylock": False,
    "remain": False,
    "import_format": "flac",
    "import_dir": "",
    "import_paranoia": True,
    "import_eject": True,
    "import_cover": True,
    "auto_covers": True,
    "covers_to_folder": True,
    "cover_tried": {},
    "playlists": {},
    "cues": {},
    "last": None,
    "view": "albums",
    "cd_device": "",
}


class MMPApp(Adw.Application):
    VS_MIN, VS_MAX = 50, 150

    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.HANDLES_OPEN)
        GLib.set_application_name(APP_NAME)
        self.win = None
        self.engine = None
        self.mpris = None
        self.library = None
        self.settings = dict(DEFAULTS)
        self.queue = []             # Liste von Track-dicts (Mediathek oder CD)
        self.order = []             # Abspielreihenfolge (Indizes in queue)
        self.opos = -1
        self.index = -1
        self.tempo = 100
        self.vu = [0.0, 0.0]
        self.vu_target = [0.0, 0.0]
        self.peaks = [0.0, 0.0]
        self.peak_t = [0.0, 0.0]
        self.msg = ""
        self.msg_until = 0.0
        self._inhibit = 0
        self._errors = 0
        self._cover_thread = None
        self.cd_info = None         # gelesene CD: {"device","tracks",...,"meta"}
        self.exit_code = 0
        self._played_marked = None

    # ================================================================ Lebenszyklus
    def do_startup(self):
        Adw.Application.do_startup(self)
        try:
            Adw.StyleManager.get_default().set_color_scheme(Adw.ColorScheme.PREFER_LIGHT)
        except AttributeError:
            pass
        self._load_settings()
        self.library = Library(os.path.join(data_dir(), "library.db"), os.path.join(cache_dir(), "covers"))
        self.engine = Engine()
        self.engine.cd_device = self.settings.get("cd_device") or None
        self.engine.set_volume((self.settings["volume"] / 100.0) ** 2)
        self.engine.set_stretch(bool(self.settings["keylock"]))
        self.engine.connect("state-changed", self._on_state)
        self.engine.connect("tags-changed", self._on_tags)
        self.engine.connect("eos", self._on_eos)
        self.engine.connect("gapless-advance", self._on_gapless)
        self.engine.connect("error", self._on_error)
        self.engine.connect("level", self._on_level)
        self.engine.connect("missing-plugin", self._on_missing_plugin)
        self.engine.connect("duration-changed", lambda *_: self._mpris("Metadata"))
        if not SELFTEST:
            self.mpris = Mpris(self, APP_ID)
        self._actions()

    def _actions(self):
        acts = {
            "play-pause": (self.play_pause, ["space"]),       # nur über Fenster-Kürzel ausgelöst
            "next": (self.next_track, ["<Ctrl>Right"]),
            "prev": (lambda: self.prev_track(True), ["<Ctrl>Left"]),
            "stop": (self.stop, ["<Ctrl>period"]),
            "rescan": (self.rescan, ["<Ctrl>r"]),
            "add-location": (lambda: self.win and self.win.add_location_dialog(), ["<Ctrl>o"]),
            "open-files": (lambda: self.win and self.win.open_files_dialog(), ["<Ctrl><Shift>o"]),
            "preferences": (lambda: self.win and self.win.show_preferences(), ["<Ctrl>comma"]),
            "find-covers": (self.find_missing_covers_now, []),
            "about": (lambda: self.win and self.win.show_about(), []),
            "shortcuts": (lambda: self.win and self.win.show_shortcuts(), ["<Ctrl>question", "F1"]),
            "quit": (self.quit, ["<Ctrl>q"]),
            "search": (lambda: self.win and self.win.focus_search(), ["<Ctrl>f"]),
            "cd": (lambda: self.win and self.win.show_view("cd"), ["<Ctrl>d"]),
        }
        for name, (fn, accels) in acts.items():
            a = Gio.SimpleAction.new(name, None)
            a.connect("activate", lambda _a, _p, f=fn: f())
            self.add_action(a)
            if accels and name != "play-pause":
                self.set_accels_for_action("app." + name, accels)

    def do_activate(self):
        if self.win is None:
            from .window import MainWindow
            self.win = MainWindow(self)
            if SELFTEST:
                GLib.idle_add(self._selftest_start)
            else:
                GLib.idle_add(self._first_start)
        self.win.present()

    def _first_start(self):
        if not self.settings["locations"]:
            d = music_dir()
            if d and d != os.path.expanduser("~"):
                self.settings["locations"] = [d]
                self._save_settings()
        self.win.refresh_all()
        self._restore_last()
        self.rescan()
        return False

    def do_open(self, files, _n, _hint):
        self.do_activate()
        uris = [f.get_uri() for f in files]
        if any(u.startswith("cdda://") for u in uris):
            self.win.show_view("cd")
            return
        self.open_paths([f.get_path() for f in files if f.get_path()])

    def do_shutdown(self):
        if not SELFTEST:
            self._remember_last()
            self._save_settings()
        if self.library:
            self.library.cancel = True
        if self.engine:
            self.engine.unload()
        if self.mpris:
            self.mpris.close()
        Adw.Application.do_shutdown(self)

    def on_mpris_ready(self):
        pass

    def mpris_raise(self):
        if self.win:
            self.win.present()

    def quit_app(self):
        self.quit()

    # ================================================================ Einstellungen
    def _settings_path(self):
        return os.path.join(config_dir(), "settings.json")

    def _load_settings(self):
        if SELFTEST:
            return
        try:
            with open(self._settings_path(), encoding="utf-8") as f:
                data = json.load(f)
            for k in DEFAULTS:
                if k in data:
                    self.settings[k] = data[k]
        except (OSError, ValueError):
            pass
        self.settings["locations"] = [p for p in self.settings["locations"] if isinstance(p, str)][:MAX_LOCATIONS]

    def _save_settings(self):
        if SELFTEST:
            return
        p = self._settings_path()
        try:
            with open(p + ".tmp", "w", encoding="utf-8") as f:
                json.dump(self.settings, f, ensure_ascii=False, indent=1)
            os.replace(p + ".tmp", p)
        except OSError as ex:
            print("Einstellungen nicht gespeichert:", ex, file=sys.stderr)

    def setting(self, key, value):
        self.settings[key] = value
        self._save_settings()

    def _remember_last(self):
        t = self.current()
        if t and t.get("path"):
            self.settings["last"] = {"path": t["path"], "pos": self.engine.position(),
                                     "queue": [q["path"] for q in self.queue if q.get("path")][:2000]}

    def _restore_last(self):
        last = self.settings.get("last") or {}
        paths = last.get("queue") or []
        tracks = [self.library.get(p) for p in paths]
        tracks = [t for t in tracks if t]
        if not tracks:
            return
        idx = next((i for i, t in enumerate(tracks) if t["path"] == last.get("path")), 0)
        self.set_queue(tracks, idx, play=False, start_ns=int(last.get("pos") or 0))

    # ================================================================ Orte (max. 40)
    def locations(self):
        return list(self.settings["locations"])

    def add_location(self, path):
        path = os.path.abspath(path)
        locs = self.settings["locations"]
        if path in locs:
            self.flash_toast("Ort ist schon in der Mediathek")
            return False
        if len(locs) >= MAX_LOCATIONS:
            self.flash_toast("Höchstens %d Orte möglich" % MAX_LOCATIONS)
            return False
        locs.append(path)
        self._save_settings()
        self.win.refresh_sidebar()
        self.rescan()
        return True

    def remove_location(self, path):
        locs = self.settings["locations"]
        if path not in locs:
            return
        locs.remove(path)
        self._save_settings()
        # Titel entfernen, die in keinem anderen Ort liegen
        others = [os.path.join(p, "") for p in locs]
        gone = [t["path"] for t in self.library.tracks_in(path)
                if not any(t["path"].startswith(o) for o in others)]
        self.library.remove(gone)
        self.win.refresh_all()

    def rescan(self):
        locs = [p for p in self.settings["locations"] if os.path.isdir(p)]
        if not locs:
            self.win.set_scan_status(None)
            return

        def progress(new, seen, path):
            GLib.idle_add(self.win.set_scan_status, "Mediathek wird gelesen … %d Titel" % seen)

        def done(new, removed):
            GLib.idle_add(self._scan_done, new, removed)

        if self.library.scanning():
            self._rescan_pending = True      # z. B. mehrere Orte auf einmal hinzugefügt
            return
        if self.library.scan(locs, progress, done):
            self.win.set_scan_status("Mediathek wird gelesen …")

    def _scan_done(self, new, removed):
        if getattr(self, "_rescan_pending", False):
            self._rescan_pending = False
            self.win.refresh_all()
            GLib.idle_add(lambda: (self.rescan(), False)[1])
            return False
        self.win.set_scan_status(None)
        self.win.refresh_all()
        if new or removed:
            self.flash_toast("Mediathek aktualisiert: %d neu, %d entfernt" % (new, removed))
        if self.settings["auto_covers"]:
            self.find_missing_covers()
        if getattr(self, "_scan_waiter", None):
            w, self._scan_waiter = self._scan_waiter, None
            w()
        return False

    def open_uris(self, uris):
        from .util import uri_to_path
        if any(u.startswith("cdda://") for u in uris):
            self.win and self.win.show_view("cd")
        self.open_paths([p for p in (uri_to_path(u) for u in uris) if p])

    def open_paths(self, paths):
        """Dateien/Ordner/Playlists direkt abspielen (auch außerhalb der Orte)."""
        files = []
        for p in paths:
            if os.path.isdir(p):
                for root, dirs, names in os.walk(p):
                    dirs.sort()
                    files += [os.path.join(root, n) for n in sorted(names) if is_audio(n)]
            elif os.path.splitext(p)[1].lower() in (".m3u", ".m3u8", ".pls"):
                files += [x for x in parse_m3u(p) if os.path.isfile(x)]
            elif os.path.isfile(p):
                files.append(p)
        tracks = []
        for f in files:
            t = self.library.get(f) or self.library.add_file(f)
            if t:
                tracks.append(t)
        if tracks:
            self.set_queue(tracks, 0, play=True)
            self.win.refresh_all()

    # ================================================================ Cover aus dem Internet
    def find_missing_covers(self, force=False):
        if self._cover_thread and self._cover_thread.is_alive():
            return
        tried = self.settings.setdefault("cover_tried", {})
        now = time.time()
        todo = []
        for a in self.library.albums():
            if a["cover"] or a["album"].startswith("Unbekannt"):
                continue
            if not force and now - tried.get(a["key"], 0) < 14 * 86400:
                continue
            todo.append(a)
        if not todo:
            if force:
                self.flash_toast("Alle Alben haben ein Cover")
            return
        self.win.set_cover_status("Suche Cover … 0/%d" % len(todo))
        to_folder = self.settings["covers_to_folder"]

        def work():
            found = 0
            for i, a in enumerate(todo):
                if self.library.cancel:
                    break
                data = coverart.find_and_fetch(a["artist"], a["album"])
                GLib.idle_add(tried.__setitem__, a["key"], time.time())   # Einstellungen nur im Hauptthread ändern
                if data:
                    self.library.set_album_cover(a["tracks"], data, write_folder=to_folder)
                    found += 1
                    GLib.idle_add(self.win.album_cover_changed)
                GLib.idle_add(self.win.set_cover_status, "Suche Cover … %d/%d" % (i + 1, len(todo)))
            GLib.idle_add(self._covers_done, found, len(todo))

        self._cover_thread = threading.Thread(target=work, daemon=True)
        self._cover_thread.start()

    def find_missing_covers_now(self):
        self.find_missing_covers(force=True)

    def _covers_done(self, found, total):
        self.win.set_cover_status(None)
        self._save_settings()
        if found:
            self.flash_toast("%d von %d fehlenden Covern gefunden und eingesetzt" % (found, total))
        self.win.album_cover_changed()
        return False

    # ================================================================ Warteschlange
    def has_tracks(self):
        return bool(self.queue)

    def current(self):
        if 0 <= self.index < len(self.queue):
            return self.queue[self.index]
        return None

    def current_info(self):
        t = self.current() or {}
        info = dict(t)
        tags = self.engine.tags if self.engine else {}
        for k in ("title", "artist", "album"):
            if tags.get(k) and not t.get("path"):
                info[k] = tags[k]
        if t.get("cover"):
            p = self.library.cover_path(t["cover"])
            if p:
                info["art_url"] = "file://" + p
        return info

    def set_queue(self, tracks, start=0, play=True, start_ns=0):
        self.queue = list(tracks)
        self._make_order(start)
        if self.queue:
            self.play_index(start, play=play, start_ns=start_ns)
        self.win and self.win.queue_changed()

    def _make_order(self, keep):
        self._next_round = None
        self.order = list(range(len(self.queue)))
        if self.settings["shuffle"] and self.queue:
            random.shuffle(self.order)
            if keep in self.order:
                self.order.remove(keep)
                self.order.insert(0, keep)
        self.opos = self.order.index(keep) if keep in self.order else 0

    def play_index(self, i, play=True, start_ns=0):
        if not (0 <= i < len(self.queue)):
            return
        self.index = i
        self._advance_to(i)
        t = self.queue[i]
        self._played_marked = None
        self.engine.load(t["uri"], play=play, start_ns=start_ns)
        self._prepare_next()
        self._after_track_change()

    def _after_track_change(self):
        if self.win:
            self.win.track_changed()
        self._mpris("Metadata", "PlaybackStatus", "CanGoNext", "CanGoPrevious", "CanPlay")

    def _next_in_order(self, wrap):
        """Nächster Index – ohne Seiteneffekt (neu gemischt wird erst beim echten Wechsel)."""
        if not self.order:
            return None
        if self.settings["repeat"] == 2:
            return self.index
        p = self.opos + 1
        if p >= len(self.order):
            if not wrap:
                return None
            if self.settings["shuffle"] and len(self.order) > 1:
                if getattr(self, "_next_round", None) is None:
                    nr = list(self.order)
                    random.shuffle(nr)
                    if nr[0] == self.index:
                        nr.append(nr.pop(0))
                    self._next_round = nr
                return self._next_round[0]
            p = 0
        return self.order[p]

    def _advance_to(self, nxt):
        """Reihenfolge nachziehen, wenn am Ende einer gemischten Runde neu begonnen wird."""
        if getattr(self, "_next_round", None) is not None and nxt == self._next_round[0] \
                and self.opos >= len(self.order) - 1:
            self.order = self._next_round
        self._next_round = None
        if nxt in self.order:
            self.opos = self.order.index(nxt)

    def _prepare_next(self):
        nxt = self._next_in_order(self.settings["repeat"] == 1)
        self._prepared = nxt
        if nxt is not None and not self.queue[nxt]["uri"].startswith("cdda://"):
            self.engine.set_next_uri(self.queue[nxt]["uri"])
        else:
            self.engine.set_next_uri(None)

    def play(self):
        if not self.queue:
            return
        if self.index < 0:
            self.play_index(self.order[0] if self.order else 0)
        else:
            self.engine.play()

    def pause(self):
        self.engine.pause()

    def play_pause(self):
        if self.engine.state == "playing":
            self.pause()
        else:
            self.play()

    def stop(self):
        self.engine.stop()

    def next_track(self):
        nxt = self._next_in_order(True)
        if nxt is not None:
            self.play_index(nxt, play=self.engine.state != "paused")

    def prev_track(self, force=False):
        if not force and self.engine.position() > 3 * 1e9:
            self.seek_to(0)
            return
        if not self.order:
            return
        p = self.opos - 1 if self.opos > 0 else len(self.order) - 1
        self.play_index(self.order[p], play=self.engine.state != "paused")

    def seek_to(self, ns):
        self.engine.seek(int(ns))
        self._mpris_seeked()

    def seek_relative(self, delta_ns):
        self.seek_to(max(0, self.engine.position() + delta_ns))

    def set_repeat(self, r):
        self.settings["repeat"] = r % 3
        self._prepare_next()
        self._mpris("LoopStatus")
        self.win and self.win.modes_changed()

    def cycle_repeat(self):
        self.set_repeat(self.settings["repeat"] + 1)

    def set_shuffle(self, on):
        self.settings["shuffle"] = bool(on)
        self._make_order(self.index if self.index >= 0 else 0)
        self._prepare_next()
        self._mpris("Shuffle")
        self.win and self.win.modes_changed()

    def set_keylock(self, on):
        self.settings["keylock"] = bool(on)
        self.engine.set_stretch(bool(on))
        self.win and self.win.modes_changed()

    def set_varispeed(self, v, immediate=True):
        self.tempo = int(max(self.VS_MIN, min(self.VS_MAX, round(v))))
        self.engine.set_rate(self.tempo / 100.0)
        self._prepare_next()
        self._mpris("Rate")
        self.win and self.win.modes_changed()

    def set_level(self, v):
        v = int(max(0, min(100, v)))
        self.settings["volume"] = v
        self.engine.set_volume((v / 100.0) ** 2)      # gehörrichtige Kurve; 100 % = 1.0 = bit-perfect
        self._mpris("Volume")
        if self.win and abs(self.win.vol.get_value() - v) > 0.5:
            self.win.vol.set_value(v)
        self.win and self.win.modes_changed()

    @property
    def level(self):
        return self.settings["volume"]

    @property
    def varispeed(self):
        return self.tempo

    @property
    def repeat(self):
        return self.settings["repeat"]

    @property
    def shuffle(self):
        return self.settings["shuffle"]

    # Memory-Cues A/B/C wie beim CDP-2 (pro Titel gespeichert)
    def cues(self):
        t = self.current()
        if not t:
            return [None, None, None]
        return list(self.settings["cues"].get(t["uri"]) or [None, None, None])

    def _store_cues(self, c):
        t = self.current()
        if t:
            if any(x is not None for x in c):
                self.settings["cues"][t["uri"]] = c
            else:
                self.settings["cues"].pop(t["uri"], None)

    def cue_press(self, i):
        c = self.cues()
        if not self.current():
            return
        if c[i] is None:
            c[i] = self.engine.position()
            self._store_cues(c)
            self.flash("SEt " + "Abc"[i], 0.8)
        else:
            self.seek_to(c[i])
            if self.engine.state != "playing":
                self.engine.play()
        self.win and self.win.modes_changed()

    def cue_clear(self, i):
        if self.current():
            c = self.cues()
            c[i] = None
            self._store_cues(c)
            self.flash("CLr " + "Abc"[i], 0.8)
            self.win and self.win.modes_changed()

    # ================================================================ Engine-Ereignisse
    def _on_state(self, _e):
        playing = self.engine.state == "playing"
        if playing and not self._inhibit and self.win:
            self._inhibit = self.inhibit(self.win, Gtk.ApplicationInhibitFlags.SUSPEND, "Musik läuft")
        elif not playing and self._inhibit:
            self.uninhibit(self._inhibit)
            self._inhibit = 0
        if playing:
            self._errors = 0
        self._mpris("PlaybackStatus", "Metadata")
        self.win and self.win.state_changed()

    def _on_tags(self, _e):
        self.win and self.win.display_changed()

    def _on_eos(self, _e):
        nxt = self._next_in_order(self.settings["repeat"] == 1)
        if nxt is None:
            self.engine.stop()
            if self.order:
                self.index = self.order[0]
                self.opos = 0
            self._after_track_change()
        else:
            self.play_index(nxt, play=True)

    def _on_gapless(self, _e):
        nxt = getattr(self, "_prepared", None)      # genau der Titel, den die Engine jetzt spielt
        if nxt is not None:
            self.index = nxt
            self._advance_to(nxt)
        self._played_marked = None
        self._prepare_next()
        self._after_track_change()

    def _on_error(self, _e, text):
        self._errors += 1
        self.flash_toast("Kann nicht abspielen: %s" % text)
        self.flash("Err", 1.2)
        if self._errors < min(5, max(1, len(self.queue))) and len(self.queue) > 1:
            GLib.timeout_add(400, lambda: (self.next_track(), False)[1])

    def _on_missing_plugin(self, _e, desc, detail):
        asked = self.__dict__.setdefault("_codec_asked", set())
        if detail in asked:
            return
        asked.add(detail)
        if install_missing([detail], lambda r: GLib.idle_add(self.flash_toast, "Codec-Installation beendet")):
            self.flash_toast("Für dieses Format fehlt ein Codec: %s – GNOME Software bietet ihn an …" % desc)
        else:
            self.flash_toast("Codec fehlt: %s – bitte über „Software“ nachinstallieren" % desc)

    def _on_level(self, _e, l, r):
        self.vu_target = [l, r]

    def animate(self, dt):
        """Pegel-Ballistik wie beim CDP-2; liefert True, solange sich etwas bewegt."""
        now = time.monotonic()
        busy = False
        for i in (0, 1):
            tgt = self.vu_target[i] if self.engine.state == "playing" else 0.0
            v = self.vu[i]
            v = tgt if tgt > v else max(tgt, v - dt * 1.6)
            self.vu[i] = v
            if v >= self.peaks[i]:
                self.peaks[i] = v
                self.peak_t[i] = now
            elif now - self.peak_t[i] > 1.2:
                self.peaks[i] = max(0.0, self.peaks[i] - dt * 0.8)
            busy = busy or v > 0.001 or self.peaks[i] > 0.001
        # Wiedergabezähler nach 30 s bzw. halber Länge
        t = self.current()
        if t and t.get("path") and self._played_marked != t["path"] and self.engine.state == "playing":
            pos = self.engine.position() / 1e9
            if pos > min(30, (t.get("duration") or 60) / 2):
                self._played_marked = t["path"]
                self.library.mark_played(t["path"])
        return busy or self.engine.state == "playing"

    def flash(self, text, secs=1.0):
        self.msg = text
        self.msg_until = time.monotonic() + secs

    def flash_toast(self, text):
        if self.win:
            self.win.toast(text)
        return False

    def display_state(self):
        from types import SimpleNamespace
        t = self.current() or {}
        pos = self.engine.position()
        dur = self.engine.duration() or int((t.get("duration") or 0) * 1e9)
        remain = self.settings["remain"]
        secs = int(((dur - pos) if (remain and dur) else pos) / 1e9)
        m, s = divmod(max(0, secs), 60)
        title = t.get("title") or self.engine.tags.get("title") or ""
        artist = t.get("artist") or self.engine.tags.get("artist") or ""
        line = ("%s – %s" % (artist, title)) if artist and title else (title or artist)
        res = self.engine.resolution() if self.engine.state != "stopped" else ""
        if not res and t:
            res = self._res_from_track(t)
        has = bool(self.queue)
        return SimpleNamespace(
            track="%3d" % (self.index + 1) if has and self.index >= 0 else "  -",
            total="%3d" % len(self.queue) if has else "  0",
            time=("%3d:%02d" % (min(m, 999), s)) if has else "  -:--",
            title=line.upper(), res=res, tempo="%3d" % self.tempo,
            vol="%3d" % self.settings["volume"], vu=list(self.vu), peaks=list(self.peaks),
            repeat=self.settings["repeat"], shuffle=self.settings["shuffle"],
            keylock=self.settings["keylock"], paused=self.engine.state == "paused",
            remain=remain, bitperfect=self.engine.bitperfect() and self.engine.state != "stopped",
            msg=self.msg if time.monotonic() < self.msg_until else "",
        )

    @staticmethod
    def _res_from_track(t):
        parts = []
        if t.get("samplerate"):
            parts.append(("%.1f" % (t["samplerate"] / 1000)).rstrip("0").rstrip(".") + " kHz")
        ext = (t.get("ext") or "").upper()
        lossy = ext in ("MP3", "OGG", "OPUS", "AAC", "WMA", "M4A") and not (t.get("bits") or 0)
        if lossy and t.get("bitrate"):
            parts.append("%d kbps" % round(t["bitrate"] / 1000))
        elif t.get("bits"):
            parts.append("%d bit" % t["bits"])
        if t.get("uri", "").startswith("cdda://"):
            parts.append("CD")
        elif ext:
            parts.append(ext)
        return " · ".join(parts)

    def _mpris(self, *names):
        if self.mpris:
            self.mpris.changed(*names)

    def _mpris_seeked(self):
        if self.mpris:
            self.mpris.seeked(self.engine.position())

    # ================================================================ Audio-CD abspielen
    def play_cd(self, start=0):
        info = self.cd_info
        if not info:
            return
        self.engine.cd_device = info.get("device")
        meta = info.get("meta") or {}
        tracks = []
        for t in info["tracks"]:
            tracks.append({"uri": "cdda://%d" % t["number"], "path": None,
                           "title": t.get("title") or "Titel %d" % t["number"],
                           "artist": t.get("artist") or meta.get("artist") or "Audio-CD",
                           "album": meta.get("album") or "Audio-CD", "duration": t.get("length_s") or 0,
                           "samplerate": 44100, "bits": 16, "ext": "CD", "cover": None,
                           "_cdcover": info.get("cover")})
        self.set_queue(tracks, start, play=True)

    # ================================================================ Selbsttest (CI)
    def _selftest_start(self):
        """MMP1_SELFTEST=<Ordner mit Testdateien>: liest die Mediathek, spielt ohne Soundkarte,
        prüft Bit-perfect, Tempo, Cover, CD-Import (mit Testsignal) und speichert Screenshots."""
        from gi.repository import Gst
        from . import ripper
        sink = Gst.ElementFactory.make("fakesink", None)
        sink.set_property("sync", True)
        self.engine.pb.set_property("audio-sink", sink)
        self.res = {"errors": []}
        self._st_levels = 0
        self.engine.connect("level", lambda *_: setattr(self, "_st_levels", self._st_levels + 1))
        self.engine.connect("error", lambda _e, m: self.res["errors"].append(m))
        self.settings["locations"] = [SELFTEST]
        self.settings["auto_covers"] = False
        self.win.refresh_sidebar()
        self._scan_waiter = self._selftest_scanned
        self.rescan()
        self._ripper_mod = ripper
        GLib.timeout_add_seconds(150, self._selftest_timeout)
        return False

    def _selftest_timeout(self):
        print("SELFTEST FAILED timeout", json.dumps(self.res, default=str))
        self.exit_code = 1
        self.quit()
        return False

    def _shot_after(self, name, ms=500):
        GLib.timeout_add(ms, lambda: (self._shot(name), False)[1])

    def _shot(self, name):
        out = os.environ.get("MMP1_SCREENSHOTS")
        if out and self.win:
            os.makedirs(out, exist_ok=True)
            self.win.screenshot(os.path.join(out, name + ".png"))

    def _selftest_scanned(self):
        print("STEP _selftest_scanned", self.__dict__.get("_st_fmt_i", ""), flush=True)
        r = self.res
        r["tracks"] = len(self.library.tracks)
        r["albums"] = len(self.library.albums())
        r["with_cover"] = sum(1 for a in self.library.albums() if a["cover"])
        r["formats"] = sorted({t["ext"] for t in self.library.all_tracks()})
        self.win.show_view("albums")
        GLib.timeout_add(600, self._selftest_play)
        return False

    def _selftest_play(self):
        print("STEP _selftest_play", self.__dict__.get("_st_fmt_i", ""), flush=True)
        self._shot("01-alben")
        if not self.library.tracks:
            print("SELFTEST FAILED keine Titel gefunden", json.dumps(self.res, default=str))
            self.exit_code = 1
            self.quit()
            return False
        hires = [t for t in self.library.all_tracks() if (t.get("samplerate") or 0) >= 96000]
        tracks = sorted(self.library.all_tracks(), key=lambda t: t["path"])
        self._st_tracks = tracks
        first = hires[0] if hires else tracks[0]
        self.set_queue(tracks, tracks.index(first), play=True)
        GLib.timeout_add(1800, self._selftest_check_play)
        return False

    def _selftest_check_play(self):
        print("STEP _selftest_check_play", self.__dict__.get("_st_fmt_i", ""), flush=True)
        r = self.res
        r["state"] = self.engine.state
        r["pos1_s"] = self.engine.position() / 1e9
        r["resolution"] = self.engine.resolution()
        r["bitperfect"] = self.engine.bitperfect()
        r["display_title"] = self.display_state().title
        self.win.show_view("songs")
        self._shot_after("02-titel")
        self.set_varispeed(120)
        GLib.timeout_add(1500, self._selftest_tempo)
        return False

    def _selftest_tempo(self):
        print("STEP _selftest_tempo", self.__dict__.get("_st_fmt_i", ""), flush=True)
        r = self.res
        r["tempo_state"] = self.engine.state
        r["tempo_dsp"] = not self.engine.bitperfect()
        r["pos2_s"] = self.engine.position() / 1e9
        self.win.show_view("deck")
        self._shot_after("03-deck")
        self.set_varispeed(100)
        # alle Formate kurz anspielen
        self._st_fmt_i = 0
        self._st_fmt_ok = []
        GLib.timeout_add(800, self._selftest_formats)
        return False

    def _selftest_formats(self):
        print("STEP _selftest_formats", self.__dict__.get("_st_fmt_i", ""), flush=True)
        r = self.res
        if self._st_fmt_i > 0:
            t = self._st_tracks[self._st_fmt_i - 1]
            ok = self.engine.state == "playing" and self.engine.position() > 0.2e9
            (self._st_fmt_ok if ok else r["errors"]).append(t["ext"] if ok else "spielt nicht: " + t["path"])
        if self._st_fmt_i == 3:
            al = next((a for a in self.library.albums() if a["cover"] and len(a["tracks"]) > 1), None)
            if al:
                self.win.show_album(al)
                self._shot_after("04-album")
        if self._st_fmt_i == 6:
            self.win.show_view("artists")
            self._shot_after("05-kuenstler")
        if self._st_fmt_i < len(self._st_tracks):
            self.play_index(self._st_fmt_i, play=True)
            self._st_fmt_i += 1
            GLib.timeout_add(900, self._selftest_formats)
            return False
        r["played_formats"] = sorted(set(self._st_fmt_ok))
        self.engine.stop()
        self._selftest_rip()
        return False

    def _selftest_rip(self):
        print("STEP _selftest_rip", self.__dict__.get("_st_fmt_i", ""), flush=True)
        rp = self._ripper_mod
        out = os.path.join(GLib.get_tmp_dir(), "mmp1-rip-test")
        meta = {"artist": "Testinterpret", "album": "Test-CD", "year": "2026", "genre": "Test",
                "disc": 1, "discs": 1}
        tracks = [{"number": 1, "title": "Erster Titel", "length_s": 2},
                  {"number": 2, "title": "Zweiter Titel", "length_s": 2}]
        fmts = [f for f, _n in rp.available_formats()]
        self.res["rip_formats_available"] = fmts
        self._st_rip_fmts = [f for f in ("flac", "alac", "mp3", "opus", "ogg", "wavpack", "wav", "aiff") if f in fmts]
        self._st_rip_out = out
        self._st_rip_meta = meta
        self._st_rip_tracks = tracks
        self.res["rip"] = {}
        self.win.show_view("cd")
        self._shot_after("06-cd", 300)
        self._selftest_rip_next()

    def _selftest_rip_next(self):
        print("STEP _selftest_rip_next", self.__dict__.get("_st_fmt_i", ""), flush=True)
        if not self._st_rip_fmts:
            return self._selftest_finish()
        fmt = self._st_rip_fmts.pop(0)
        cover = None
        cpath = os.path.join(SELFTEST, "cover-test.jpg")
        if os.path.exists(cpath):
            with open(cpath, "rb") as f:
                cover = f.read()
        src = "audiotestsrc num-buffers=86 samplesperbuffer=1024 ! audio/x-raw,format=S16LE,rate=44100,channels=2"
        rp = self._ripper_mod.Ripper(None, self._st_rip_meta, self._st_rip_tracks, fmt,
                                     os.path.join(self._st_rip_out, fmt), cover=cover, source=src)

        def finished(r, ok, err):
            files = r.files
            tags = [self.library.add_file(p) for p in files]
            self.res["rip"][fmt] = {
                "ok": ok, "err": err,
                "titles": [t["title"] if t else None for t in tags],
                "album": tags[0]["album"] if tags and tags[0] else None,
                "track2": tags[1]["track"] if len(tags) > 1 and tags[1] else None,
                "cover": bool(tags and tags[0] and tags[0].get("cover")),
                "tag_errors": r.tag_errors,
            }
            GLib.idle_add(lambda: (self._selftest_rip_next(), False)[1])

        rp.connect("finished", finished)
        rp.start()
        return False

    def _selftest_finish(self):
        print("STEP _selftest_finish", self.__dict__.get("_st_fmt_i", ""), flush=True)
        r = self.res
        r["formats_expected"] = int(os.environ.get("MMP1_SELFTEST_COUNT", "0"))
        r["levels"] = self._st_levels
        rip_ok = all(v["ok"] == 2 and v["titles"] == ["Erster Titel", "Zweiter Titel"]
                     and v["album"] == "Test-CD" and v["track2"] == 2 and v["cover"]
                     for v in r["rip"].values()) and bool(r["rip"])
        checks = {
            "scan": r["tracks"] >= max(1, r["formats_expected"]),
            "cover_folder": r["with_cover"] >= 1,
            "playing": r["state"] == "playing" and r["pos1_s"] > 0.5,
            "bitperfect": r["bitperfect"] is True and "96 kHz" in r["resolution"] and "24 bit" in r["resolution"],
            "tempo": r["tempo_state"] == "playing" and r["tempo_dsp"] is True,
            "all_formats_play": len(self._st_fmt_ok) == len(self._st_tracks),
            "levels": r["levels"] > 5,
            "rip": rip_ok,
        }
        r["checks"] = checks
        ok = all(checks.values())
        print("SELFTEST", "OK" if ok else "FAILED", json.dumps(r, default=str, ensure_ascii=False, indent=1))
        self.exit_code = 0 if ok else 1
        self.quit()
        return False


def check_environment():
    """--check: prüft Bibliotheken und Codecs (für Paket-/Snap-Tests)."""
    from gi.repository import Gst
    from . import ripper
    need = ["playbin", "decodebin", "audioconvert", "level", "flacdec", "mpg123audiodec", "vorbisdec",
            "opusdec", "wavparse", "avdec_aac", "avdec_alac", "avdec_wmav2", "avdec_ape", "wavpackdec",
            "flacenc", "lamemp3enc", "id3v2mux"]
    cd = ripper.cd_source_name()
    missing = [n for n in need if Gst.ElementFactory.find(n) is None]
    print("%s %s · GTK %d.%d · libadwaita %d.%d · GStreamer %s" % (
        APP_NAME, VERSION, Gtk.get_major_version(), Gtk.get_minor_version(),
        Adw.get_major_version(), Adw.get_minor_version(), Gst.version_string()))
    print("CD-Quelle:", cd or "FEHLT")
    print("Wiedergabe-Kern:", Engine().playbin_name)
    print("Import-Formate:", ", ".join(f for f, _n in ripper.available_formats()))
    print("Fehlende Elemente:", ", ".join(missing) or "keine")
    if missing:
        print("GST_PLUGIN_SYSTEM_PATH =", os.environ.get("GST_PLUGIN_SYSTEM_PATH", ""))
        print("GST_PLUGIN_PATH =", os.environ.get("GST_PLUGIN_PATH", ""))
        for name in ("libav", "flac", "lame"):
            p = Gst.Registry.get().find_plugin(name)
            print("Plugin %s: %s" % (name, p.get_filename() if p else "nicht registriert"))
    try:
        import mutagen
        print("mutagen", mutagen.version_string)
    except ImportError:
        print("mutagen FEHLT")
        missing.append("mutagen")
    return 0 if not missing and cd else 1


def main(argv=None):
    argv = list(argv if argv is not None else sys.argv)
    if "--version" in argv:
        print(APP_NAME, VERSION)
        return 0
    if "--check" in argv:
        return check_environment()
    app = MMPApp()
    rc = app.run(argv)
    return rc or app.exit_code


__all__ = ["MMPApp", "main", "fmt_time"]
