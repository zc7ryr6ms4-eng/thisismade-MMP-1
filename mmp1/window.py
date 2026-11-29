"""MMP-1 – Hauptfenster.

Mediathek (Seitenleiste, Album-Raster, Albumansicht, Titelliste)
kombiniert mit der Gerätefront des thisismade CDP-2 (rotes 7-Segment-Display mit Pegel,
runde/eckige weiße Tasten, orange Play-Taste, nummerierte Sektionen, drehende Disc).
"""
import io
import os
import queue as _queue
import sys
import threading
import warnings

import cairo
import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
gi.require_version("GdkPixbuf", "2.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, GdkPixbuf, Gio, GLib, GObject, Gtk, Pango  # noqa: E402

from . import coverart, lcd, ripper  # noqa: E402
from . import musicbrainz  # noqa: E402
from .util import APP_ID, APP_NAME, HOMEPAGE, VERSION, fmt_time, fmt_total, sortkey  # noqa: E402

warnings.filterwarnings("ignore", category=DeprecationWarning)

ADW = (Adw.get_major_version(), Adw.get_minor_version())

CSS = """
@define-color accent_bg_color #ff6600;
@define-color accent_color #d95400;
@define-color accent_fg_color #ffffff;
window.mmp1 { background-color: #f4f4f2; color: #1f1f21; }
.mmp-sidebar { background-color: #eeeeec;
  background-image: radial-gradient(circle, #cfcfd1 1px, transparent 1.6px);
  background-size: 14px 14px; border-right: 1px solid #c4c4c6; }
.mmp-sidebar list { background: transparent; }
.mmp-sidebar row { border-radius: 8px; margin: 1px 8px; padding: 5px 8px; }
.mmp-sidebar row:selected { background-color: #ff6600; color: #ffffff; }
.mmp-sidebar row:selected image { color: #ffffff; }
.mmp-sidebar row image { color: #ff6600; }
.side-head { font-family: monospace; font-size: 8.5pt; color: #7d7d82; margin: 14px 16px 4px 16px; }
.brand { font-size: 17pt; font-weight: 400; letter-spacing: -0.5px; }
.brand-sub { font-family: monospace; font-size: 8pt; color: #7d7d82; }
.deck { background-color: #f4f4f2; border-bottom: 1px solid #c4c4c6; padding: 8px 16px 10px 16px; }
.sec { font-family: monospace; font-size: 8pt; color: #7d7d82; }
button.key { background: #fbfbfa; border: 1px solid #bdbdbf; border-radius: 10px;
  min-width: 46px; min-height: 36px; box-shadow: none; color: #1f1f21; padding: 0 6px; }
button.key:hover { background: #f0f0ee; }
button.key:active, button.key:checked { background: #ff6600; border-color: #ff6600; color: #ffffff; }
button.key.play { background: #ff6600; border-color: #ff6600; color: #ffffff; min-width: 70px; }
button.key.play:hover { background: #ff7a1f; }
button.pill { background: #fbfbfa; border: 1px solid #bdbdbf; border-radius: 999px;
  min-height: 24px; padding: 0 10px; font-size: 9pt; box-shadow: none; color: #1f1f21; }
button.pill:checked { background: #fbfbfa; color: #1f1f21; }
.led { min-width: 7px; min-height: 7px; background-color: #e0d2c6; border-radius: 1px; }
.led.on { background-color: #ff6600; }
.lcd-frame { background: #0e0d0d; border-radius: 10px; }
scale.seek trough { min-height: 4px; background-color: #d9d9d7; border-radius: 2px; }
scale.seek highlight { background-color: #ff6600; border-radius: 2px; }
scale.seek slider { min-width: 16px; min-height: 16px; margin: -6px; background: #ff6600; border: none; box-shadow: none; }
.cover { border-radius: 8px; background-color: #e2e2e0; }
.cover-small { border-radius: 5px; background-color: #e2e2e0; }
.album-tile { padding: 8px; border-radius: 12px; }
.album-tile:hover { background-color: rgba(0,0,0,0.04); }
.tile-title { font-weight: 600; font-size: 10.5pt; }
.tile-sub { color: #7d7d82; font-size: 9.5pt; }
.hero-title { font-size: 24pt; font-weight: 700; }
.hero-artist { font-size: 17pt; color: #ff6600; font-weight: 500; }
.hero-meta { font-family: monospace; font-size: 9pt; color: #7d7d82; }
.page-title { font-size: 22pt; font-weight: 700; margin: 18px 24px 6px 24px; }
.track-row { padding: 6px 10px; }
.track-num { font-family: monospace; color: #7d7d82; min-width: 28px; }
.track-playing { color: #ff6600; font-weight: 600; }
.dim { color: #7d7d82; }
columnview > listview > row { padding-top: 2px; padding-bottom: 2px; }
.cd-tracks row { padding: 2px 6px; }
.mono { font-family: monospace; }
"""


def _load_css(prov, css):
    if hasattr(prov, "load_from_string"):
        prov.load_from_string(css)
        return
    try:
        prov.load_from_data(css.encode())
    except TypeError:
        prov.load_from_data(css, -1)


class Item(GObject.Object):
    __gtype_name__ = "MMPItem"

    def __init__(self, data):
        super().__init__()
        self.data = data


# ======================================================================= Cover-Cache
class CoverCache:
    """Lädt Cover verkleinert in einem Hintergrund-Thread; Texturen werden zwischengespeichert."""

    def __init__(self, library):
        self.library = library
        self.tex = {}
        self.q = _queue.Queue()
        self.waiting = {}
        threading.Thread(target=self._work, daemon=True).start()

    def clear(self):
        self.tex.clear()

    def get(self, name, size, cb=None):
        if not name:
            return None
        key = (name, size)
        t = self.tex.get(key)
        if t is not None or cb is None:
            return t
        lst = self.waiting.setdefault(key, [])
        lst.append(cb)
        if len(lst) == 1:
            self.q.put(key)
        return None

    def _work(self):
        while True:
            key = self.q.get()
            name, size = key
            path = self.library.cover_path(name)
            pb = None
            if path:
                try:
                    pb = GdkPixbuf.Pixbuf.new_from_file_at_scale(path, size, size, True)
                except GLib.Error:
                    pb = None
            GLib.idle_add(self._done, key, pb)

    def _done(self, key, pb):
        tex = Gdk.Texture.new_for_pixbuf(pb) if pb is not None else None
        if tex is not None:
            self.tex[key] = tex
        for cb in self.waiting.pop(key, []):
            try:
                cb(tex)
            except Exception as ex:  # noqa: BLE001
                print("Cover:", ex, file=sys.stderr)
        return False


def surface_from_file(path, size=600):
    try:
        pb = GdkPixbuf.Pixbuf.new_from_file(path)
        return _surface_from_pixbuf(pb, size)
    except GLib.Error:
        return None


def surface_from_bytes(data, size=600):
    try:
        loader = GdkPixbuf.PixbufLoader()
        loader.write(data)
        loader.close()
        return _surface_from_pixbuf(loader.get_pixbuf(), size)
    except (GLib.Error, TypeError):
        return None


def _surface_from_pixbuf(pb, size):
    if pb is None:
        return None
    w, h = pb.get_width(), pb.get_height()
    s = min(w, h)
    pb = pb.new_subpixbuf((w - s) // 2, (h - s) // 2, s, s).scale_simple(size, size, GdkPixbuf.InterpType.BILINEAR)
    ok, buf = pb.save_to_bufferv("png", [], [])
    if not ok:
        return None
    try:
        return cairo.ImageSurface.create_from_png(io.BytesIO(buf))
    except (cairo.Error, OSError):
        return None


def texture_from_bytes(data):
    try:
        return Gdk.Texture.new_from_bytes(GLib.Bytes.new(data))
    except (GLib.Error, TypeError):
        return None


def label(text="", css=None, xalign=0.0, ellipsize=True, wrap=False):
    lab = Gtk.Label(label=text, xalign=xalign)
    if ellipsize and not wrap:
        lab.set_ellipsize(Pango.EllipsizeMode.END)
    if wrap:
        lab.set_wrap(True)
    for c in (css or "").split():
        lab.add_css_class(c)
    return lab


def cover_picture(size, css="cover"):
    pic = Gtk.Picture()
    pic.set_size_request(size, size)
    pic.set_can_shrink(True)
    try:
        pic.set_content_fit(Gtk.ContentFit.COVER)
    except AttributeError:
        pic.set_keep_aspect_ratio(False)
    pic.add_css_class(css)
    pic.set_overflow(Gtk.Overflow.HIDDEN)
    return pic


def placeholder_texture(size=256):
    """Leeres Cover: kleine CDP-2-Disc auf grauem Grund."""
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, size, size)
    cr = cairo.Context(surf)
    cr.set_source_rgb(0.89, 0.89, 0.885)
    cr.paint()
    lcd.draw_disc(cr, size / 2, size / 2, size * 0.36, 0.6, lines=())
    buf = io.BytesIO()
    surf.write_to_png(buf)
    return texture_from_bytes(buf.getvalue())


# ======================================================================= Hauptfenster
class MainWindow(Adw.ApplicationWindow):
    def __init__(self, app):
        super().__init__(application=app, title=APP_NAME)
        self.app = app
        self.lib = app.library
        self.covers = CoverCache(self.lib)
        self.placeholder = placeholder_texture()
        self.set_default_size(1320, 860)
        self.set_size_request(760, 560)
        self.add_css_class("mmp1")
        self.set_icon_name(APP_ID)
        prov = Gtk.CssProvider()
        _load_css(prov, CSS)
        Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), prov,
                                                  Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        self.view = "albums"
        self.view_arg = None
        self.prev_view = ("albums", None)
        self.search_text = ""
        self.cd_reading = False
        self.ripper = None
        self._seek_drag = False
        self._last_frame = None
        self._idle_acc = 0.0
        self.disc_angle = 0.0
        self.disc_surface = None
        self.disc_surface_key = None

        self.toasts = Adw.ToastOverlay()
        self.split = Adw.OverlaySplitView()
        self.split.set_min_sidebar_width(220)
        self.split.set_max_sidebar_width(270)
        self.toasts.set_child(self.split)
        self.set_content(self.toasts)

        self.split.set_sidebar(self._build_sidebar())
        self.split.set_content(self._build_content())

        try:
            bp = Adw.Breakpoint.new(Adw.BreakpointCondition.parse("max-width: 900sp"))
            bp.add_setter(self.split, "collapsed", True)
            self.add_breakpoint(bp)
        except (AttributeError, TypeError):
            pass

        keys = Gtk.EventControllerKey()
        keys.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
        keys.connect("key-pressed", self._on_key)
        self.add_controller(keys)
        drop = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)
        drop.connect("drop", self._on_drop)
        self.add_controller(drop)

        self.lcd_area.add_tick_callback(self._tick)
        self.connect("close-request", self._on_close)
        self.refresh_all()

    # ================================================================ Aufbau: Seitenleiste
    def _build_sidebar(self):
        tv = Adw.ToolbarView()
        tv.add_css_class("mmp-sidebar")
        hb = Adw.HeaderBar()
        hb.set_show_end_title_buttons(False)
        brand = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        brand.append(label("thisismade", "brand"))
        brand.append(label("MMP-1 %s / MUSIK MEDIATHEK PLAYER" % util.VERSION, "brand-sub"))
        hb.set_title_widget(brand)
        hb.add_css_class("flat")
        tv.add_top_bar(hb)

        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.search = Gtk.SearchEntry(placeholder_text="Suchen")
        self.search.set_margin_start(12)
        self.search.set_margin_end(12)
        self.search.set_margin_bottom(4)
        self.search.connect("search-changed", self._on_search)
        box.append(self.search)

        self.side = Gtk.ListBox()
        self.side.set_selection_mode(Gtk.SelectionMode.SINGLE)
        self.side.add_css_class("navigation-sidebar")
        self.side.set_header_func(self._side_header)
        self.side.connect("row-activated", self._on_side_row)
        sc = Gtk.ScrolledWindow(vexpand=True)
        sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        sc.set_child(self.side)
        box.append(sc)

        self.status_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.status_box.set_margin_start(16)
        self.status_box.set_margin_end(16)
        self.status_box.set_margin_bottom(10)
        self.status_spin = Gtk.Spinner()
        self.status_label = label("", "sec")
        self.status_box.append(self.status_spin)
        self.status_box.append(self.status_label)
        self.status_box.set_visible(False)
        box.append(self.status_box)
        tv.set_content(box)
        self._scan_msg = None
        self._cover_msg = None
        return tv

    def _side_row(self, icon, text, key, section, suffix=None):
        row = Gtk.ListBoxRow()
        b = Gtk.Box(spacing=10)
        img = Gtk.Image.new_from_icon_name(icon)
        b.append(img)
        lab = label(text)
        lab.set_hexpand(True)
        b.append(lab)
        if suffix is not None:
            b.append(suffix)
        row.set_child(b)
        row.key = key
        row.section = section
        row.set_tooltip_text(key[1] if key[0] == "loc" else text)
        return row

    def _side_header(self, row, before):
        if before is None or before.section != row.section:
            row.set_header(label(row.section.upper(), "side-head"))
        else:
            row.set_header(None)

    def refresh_sidebar(self):
        sel = self.view, self.view_arg
        while (r := self.side.get_first_child()) is not None:
            self.side.remove(r)
        S = "01 Mediathek"
        for icon, text, v in (("document-open-recent-symbolic", "Zuletzt hinzugefügt", "recent"),
                              ("avatar-default-symbolic", "Künstler", "artists"),
                              ("media-optical-symbolic", "Alben", "albums"),
                              ("audio-x-generic-symbolic", "Titel", "songs"),
                              ("view-grid-symbolic", "Genres", "genres"),
                              ("starred-symbolic", "Lieblingstitel", "loved"),
                              ("go-top-symbolic", "Meistgespielt", "top")):
            self.side.append(self._side_row(icon, text, (v, None), S))
        self.side.append(self._side_row("media-playback-start-symbolic", "Deck (Wiedergabe)", ("deck", None),
                                        "02 Player"))
        cd_text = "Audio-CD"
        if self.app.cd_info:
            cd_text = (self.app.cd_info.get("meta") or {}).get("album") or "Audio-CD"
        self.side.append(self._side_row("media-optical-cd-audio-symbolic", cd_text, ("cd", None), "03 Geräte"))
        S = "04 Orte (%d/%d)" % (len(self.app.locations()), 40)
        for p in self.app.locations():
            name = os.path.basename(p.rstrip("/")) or p
            icon = "folder-music-symbolic" if os.path.isdir(p) else "folder-remote-symbolic"
            n = len(self.lib.tracks_in(p))
            self.side.append(self._side_row(icon, name, ("loc", p), S, label(str(n), "dim")))
        self.side.append(self._side_row("list-add-symbolic", "Ort hinzufügen …", ("add-loc", None), S))
        S = "05 Playlists"
        for name in sorted(self.app.settings["playlists"], key=sortkey):
            self.side.append(self._side_row("view-list-symbolic", name, ("pl", name), S))
        self.side.append(self._side_row("list-add-symbolic", "Neue Playlist …", ("add-pl", None), S))
        self._select_side(*sel)

    def _select_side(self, view, arg):
        r = self.side.get_first_child()
        while r is not None:
            if getattr(r, "key", None) == (view, arg if view in ("loc", "pl") else None):
                self.side.select_row(r)
                return
            r = r.get_next_sibling()
        self.side.unselect_all()

    def _on_side_row(self, _lb, row):
        kind, arg = row.key
        if kind == "add-loc":
            self.add_location_dialog()
            self._select_side(self.view, self.view_arg)
        elif kind == "add-pl":
            self.new_playlist_dialog()
            self._select_side(self.view, self.view_arg)
        else:
            self.show_view(kind, arg)
        if self.split.get_collapsed():
            self.split.set_show_sidebar(False)

    # ================================================================ Aufbau: Inhalt
    def _build_content(self):
        tv = Adw.ToolbarView()
        tv.set_top_bar_style(Adw.ToolbarStyle.FLAT)
        hb = Adw.HeaderBar()
        self.side_btn = Gtk.ToggleButton(icon_name="sidebar-show-symbolic")
        self.side_btn.set_tooltip_text("Seitenleiste")
        self.split.bind_property("show-sidebar", self.side_btn, "active",
                                 GObject.BindingFlags.BIDIRECTIONAL | GObject.BindingFlags.SYNC_CREATE)
        self.split.bind_property("collapsed", self.side_btn, "visible", GObject.BindingFlags.SYNC_CREATE)
        hb.pack_start(self.side_btn)
        self.back_btn = Gtk.Button(icon_name="go-previous-symbolic")
        self.back_btn.set_tooltip_text("Zurück")
        self.back_btn.connect("clicked", lambda *_: self.show_view(*self.prev_view))
        self.back_btn.set_visible(False)
        hb.pack_start(self.back_btn)
        self.title = Adw.WindowTitle(title="Alben", subtitle="")
        hb.set_title_widget(self.title)

        menu = Gio.Menu()
        s = Gio.Menu()
        s.append("Ort hinzufügen …", "app.add-location")
        s.append("Dateien öffnen …", "app.open-files")
        s.append("Mediathek neu einlesen", "app.rescan")
        s.append("Fehlende Cover im Internet suchen", "app.find-covers")
        menu.append_section(None, s)
        s = Gio.Menu()
        s.append("Einstellungen", "app.preferences")
        s.append("Tastenkürzel", "app.shortcuts")
        s.append("Über thisismade MMP-1", "app.about")
        menu.append_section(None, s)
        mb = Gtk.MenuButton(icon_name="open-menu-symbolic", menu_model=menu)
        mb.set_tooltip_text("Menü")
        hb.pack_end(mb)
        tv.add_top_bar(hb)
        tv.add_top_bar(self._build_deck_bar())

        self.stack = Gtk.Stack()
        self.stack.set_transition_type(Gtk.StackTransitionType.CROSSFADE)
        self.stack.set_transition_duration(120)
        self.stack.add_named(self._build_album_grid_page(), "grid")
        self.stack.add_named(self._build_album_page(), "album")
        self.stack.add_named(self._build_songs_page(), "songs")
        self.stack.add_named(self._build_browse_page(), "browse")
        self.stack.add_named(self._build_deck_page(), "deck")
        self.stack.add_named(self._build_cd_page(), "cd")
        self.empty = Adw.StatusPage(icon_name="folder-music-symbolic", title="Noch keine Musik",
                                    description="Füge einen Ordner mit Musik hinzu – bis zu 40 Orte sind möglich.")
        add = Gtk.Button(label="Ort hinzufügen …")
        add.add_css_class("suggested-action")
        add.add_css_class("pill")
        add.set_halign(Gtk.Align.CENTER)
        add.connect("clicked", lambda *_: self.add_location_dialog())
        self.empty.set_child(add)
        self.stack.add_named(self.empty, "empty")
        tv.set_content(self.stack)
        return tv

    # ---------------------------------------------------------------- CDP-2-Leiste oben
    def _sec(self, text):
        return label(text, "sec")

    def _key(self, icon=None, text=None, css="key", tooltip=None, cb=None, toggle=False):
        b = Gtk.ToggleButton() if toggle else Gtk.Button()
        if icon:
            b.set_child(Gtk.Image.new_from_icon_name(icon))
        elif text:
            b.set_label(text)
        for c in css.split():
            b.add_css_class(c)
        if tooltip:
            b.set_tooltip_text(tooltip)
        if cb:
            b.connect("clicked", lambda *_: cb())
        return b

    def _pill(self, text, cb):
        b = Gtk.Button()
        box = Gtk.Box(spacing=8)
        box.append(Gtk.Label(label=text))
        led = Gtk.Box()
        led.add_css_class("led")
        led.set_valign(Gtk.Align.CENTER)
        box.append(led)
        b.set_child(box)
        b.add_css_class("pill")
        b.connect("clicked", lambda *_: cb())
        b.led = led
        return b

    def _build_deck_bar(self):
        bar = Gtk.Box(spacing=18)
        bar.add_css_class("deck")

        left = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        left.set_valign(Gtk.Align.CENTER)
        left.append(self._sec("05 TRANSPORT"))
        tr = Gtk.Box(spacing=6)
        tr.append(self._key("media-skip-backward-symbolic", tooltip="Zurück",
                            cb=lambda: self.app.prev_track()))
        tr.append(self._key("media-skip-forward-symbolic", tooltip="Weiter", cb=self.app.next_track))
        tr.append(self._key("media-playback-stop-symbolic", tooltip="Stopp", cb=self.app.stop))
        self.play_btn = self._key("media-playback-start-symbolic", css="key play",
                                  tooltip="Abspielen/Pause (Leertaste)", cb=self.app.play_pause)
        tr.append(self.play_btn)
        left.append(tr)
        left.append(self._sec("07 MODE"))
        md = Gtk.Box(spacing=6)
        self.shuffle_btn = self._pill("shuffle", lambda: self.app.set_shuffle(not self.app.shuffle))
        self.repeat_btn = self._pill("repeat", self.app.cycle_repeat)
        self.keylock_btn = self._pill("key lock", lambda: self.app.set_keylock(not self.app.settings["keylock"]))
        for b in (self.shuffle_btn, self.repeat_btn, self.keylock_btn):
            md.append(b)
        left.append(md)
        bar.append(left)

        mid = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        mid.set_hexpand(True)
        self.lcd_area = Gtk.DrawingArea()
        self.lcd_area.set_content_height(124)
        self.lcd_area.set_content_width(480)
        self.lcd_area.set_hexpand(True)
        self.lcd_area.set_draw_func(self._draw_lcd)
        self.lcd_area.set_tooltip_text("Klick: vergangene Zeit ↔ Restzeit")
        click = Gtk.GestureClick()
        click.connect("released", lambda *_: self._toggle_remain())
        self.lcd_area.add_controller(click)
        mid.append(self.lcd_area)
        pos = Gtk.Box(spacing=8)
        self.pos_label = label("0:00", "sec mono")
        self.dur_label = label("0:00", "sec mono", xalign=1.0)
        self.seek = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 1, 1)
        self.seek.set_draw_value(False)
        self.seek.set_hexpand(True)
        self.seek.add_css_class("seek")
        self.seek.connect("change-value", self._on_seek)
        pos.append(self.pos_label)
        pos.append(self.seek)
        pos.append(self.dur_label)
        mid.append(pos)
        bar.append(mid)

        right = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        right.set_valign(Gtk.Align.CENTER)
        top = Gtk.Box(spacing=10)
        self.now_cover = cover_picture(76, "cover-small")
        self.now_cover.set_paintable(self.placeholder)
        self.now_cover.set_tooltip_text("Deck öffnen")
        g = Gtk.GestureClick()
        g.connect("released", lambda *_: self.show_view("deck"))
        self.now_cover.add_controller(g)
        top.append(self.now_cover)
        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        vbox.set_valign(Gtk.Align.CENTER)
        vbox.append(self._sec("02 VOLUME"))
        self.vol = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
        self.vol.set_draw_value(False)
        self.vol.set_size_request(130, -1)
        self.vol.add_css_class("seek")
        self.vol.set_value(self.app.level)
        self.vol.connect("value-changed", lambda s: self.app.set_level(s.get_value()))
        vbox.append(self.vol)
        out = Gtk.Button(label="output")
        out.add_css_class("pill")
        out.set_halign(Gtk.Align.START)
        out.set_tooltip_text("GNOME-Klangeinstellungen (Ausgabegerät)")
        out.connect("clicked", lambda *_: self._launch(["gnome-control-center", "sound"]))
        vbox.append(out)
        top.append(vbox)
        right.append(top)
        bar.append(right)
        return bar

    # ---------------------------------------------------------------- Album-Raster
    def _build_album_grid_page(self):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.grid_title = label("Alben", "page-title")
        box.append(self.grid_title)
        self.album_store = Gio.ListStore(item_type=Item)
        f = Gtk.SignalListItemFactory()
        f.connect("setup", self._album_setup)
        f.connect("bind", self._album_bind)
        self.album_grid = Gtk.GridView(model=Gtk.NoSelection(model=self.album_store), factory=f)
        self.album_grid.set_max_columns(12)
        self.album_grid.set_min_columns(2)
        self.album_grid.set_single_click_activate(True)
        self.album_grid.connect("activate", self._on_album_activate)
        self.album_grid.set_margin_start(16)
        self.album_grid.set_margin_end(16)
        sc = Gtk.ScrolledWindow(vexpand=True)
        sc.set_child(self.album_grid)
        box.append(sc)
        return box

    def _album_setup(self, _f, li):
        b = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        b.add_css_class("album-tile")
        pic = cover_picture(180)
        b.append(pic)
        t = label("", "tile-title")
        a = label("", "tile-sub")
        t.set_max_width_chars(20)
        a.set_max_width_chars(20)
        b.append(t)
        b.append(a)
        b.pic, b.t, b.a = pic, t, a
        li.set_child(b)

    def _album_bind(self, _f, li):
        b = li.get_child()
        al = li.get_item().data
        b.t.set_label(al["album"])
        b.a.set_label(al["artist"] + ("  ·  " + al["year"] if al.get("year") else ""))
        b.set_tooltip_text("%s – %s" % (al["artist"], al["album"]))
        self._set_cover(b.pic, al.get("cover"), 360)

    def _set_cover(self, pic, name, size):
        pic.cover_name = name
        tex = self.covers.get(name, size, lambda t, p=pic, n=name: (
            p.set_paintable(t or self.placeholder) if getattr(p, "cover_name", None) == n else None))
        pic.set_paintable(tex or self.placeholder)

    def _on_album_activate(self, grid, pos):
        item = grid.get_model().get_item(pos)
        if item:
            self.show_album(item.data)

    # ---------------------------------------------------------------- Albumansicht
    def _build_album_page(self):
        sc = Gtk.ScrolledWindow(vexpand=True)
        clamp = Adw.Clamp(maximum_size=1100)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18)
        box.set_margin_top(24)
        box.set_margin_bottom(24)
        box.set_margin_start(24)
        box.set_margin_end(24)
        hero = Gtk.Box(spacing=26)
        self.al_cover = cover_picture(250)
        self.al_cover.set_valign(Gtk.Align.START)
        hero.append(self.al_cover)
        info = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        info.set_valign(Gtk.Align.END)
        info.set_hexpand(True)
        self.al_title = label("", "hero-title", wrap=True)
        self.al_artist = label("", "hero-artist")
        self.al_meta = label("", "hero-meta")
        info.append(self.al_title)
        info.append(self.al_artist)
        info.append(self.al_meta)
        btns = Gtk.Box(spacing=8)
        btns.set_margin_top(12)
        play = Gtk.Button(label="▶  Abspielen")
        play.add_css_class("suggested-action")
        play.add_css_class("pill")
        play.connect("clicked", lambda *_: self._play_album(False))
        shuf = Gtk.Button(label="Zufällig")
        shuf.add_css_class("pill")
        shuf.connect("clicked", lambda *_: self._play_album(True))
        cov = Gtk.Button(label="Cover suchen …")
        cov.add_css_class("flat")
        cov.connect("clicked", lambda *_: self.cover_search_dialog(self.cur_album))
        folder = Gtk.Button(icon_name="folder-open-symbolic")
        folder.add_css_class("flat")
        folder.set_tooltip_text("Ordner öffnen")
        folder.connect("clicked", lambda *_: self._open_folder(self.cur_album["tracks"][0]["path"]))
        for w in (play, shuf, cov, folder):
            btns.append(w)
        info.append(btns)
        hero.append(info)
        box.append(hero)
        self.al_list = Gtk.ListBox()
        self.al_list.add_css_class("boxed-list")
        self.al_list.set_selection_mode(Gtk.SelectionMode.NONE)
        self.al_list.connect("row-activated", self._on_album_track)
        box.append(self.al_list)
        self.al_foot = label("", "dim")
        box.append(self.al_foot)
        clamp.set_child(box)
        sc.set_child(clamp)
        self.cur_album = None
        return sc

    def show_album(self, al):
        if self.view != "album":
            self.prev_view = (self.view, self.view_arg)
        self.cur_album = al
        self.view, self.view_arg = "album", al["key"]
        self._select_side(*self.prev_view)
        self._fill_album()
        self.stack.set_visible_child_name("album")
        self.back_btn.set_visible(True)
        self.title.set_title(al["album"])
        self.title.set_subtitle(al["artist"])

    def _fill_album(self):
        al = self.cur_album
        if not al:
            return
        self._set_cover(self.al_cover, al.get("cover"), 500)
        self.al_title.set_label(al["album"])
        self.al_artist.set_label(al["artist"])
        t0 = al["tracks"][0]
        res = self.app._res_from_track(t0)
        meta = [x for x in (al.get("genre", "").upper(), al.get("year", ""), res) if x]
        self.al_meta.set_label("  ·  ".join(meta))
        while (r := self.al_list.get_first_child()) is not None:
            self.al_list.remove(r)
        cur = self.app.current()
        discs = len({t.get("disc") or 1 for t in al["tracks"]})
        for t in al["tracks"]:
            row = Gtk.ListBoxRow()
            row.track = t
            b = Gtk.Box(spacing=12)
            b.add_css_class("track-row")
            num = t.get("track") or ""
            if discs > 1 and num:
                num = "%d-%d" % (t.get("disc") or 1, num)
            b.append(label(str(num), "track-num", xalign=1.0))
            col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
            col.set_hexpand(True)
            tl = label(t["title"])
            if cur and cur.get("path") == t["path"]:
                tl.add_css_class("track-playing")
            col.append(tl)
            if t["artist"] != al["artist"]:
                col.append(label(t["artist"], "dim"))
            b.append(col)
            if t.get("loved"):
                b.append(Gtk.Image.new_from_icon_name("starred-symbolic"))
            b.append(label(fmt_time(t.get("duration") or 0, ns=False), "dim mono"))
            row.set_child(b)
            self.al_list.append(row)
        self.al_foot.set_label("%d Titel, %s" % (len(al["tracks"]), fmt_total(al["duration"])))

    def _on_album_track(self, _lb, row):
        tracks = self.cur_album["tracks"]
        self.app.set_queue(tracks, tracks.index(row.track), play=True)

    def _play_album(self, shuffle):
        if not self.cur_album:
            return
        if shuffle != self.app.shuffle:
            self.app.set_shuffle(shuffle)
        self.app.set_queue(self.cur_album["tracks"], 0, play=True)

    # ---------------------------------------------------------------- Titelliste
    def _build_songs_page(self):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.songs_title = label("Titel", "page-title")
        box.append(self.songs_title)
        self.song_store = Gio.ListStore(item_type=Item)
        self.song_filter = Gtk.CustomFilter.new(self._song_match, None)
        filtered = Gtk.FilterListModel(model=self.song_store, filter=self.song_filter)
        self.song_view = Gtk.ColumnView()
        self.song_sort = Gtk.SortListModel(model=filtered, sorter=self.song_view.get_sorter())
        self.song_sel = Gtk.SingleSelection(model=self.song_sort)
        self.song_sel.set_autoselect(False)
        self.song_view.set_model(self.song_sel)
        self.song_view.add_css_class("data-table")
        self.song_view.set_show_row_separators(False)
        self.song_view.connect("activate", self._on_song_activate)
        self.song_sel.connect("notify::selected", lambda *_: self._update_song_actions())

        def col(title, text_fn, key_fn, expand=False, width=None, xalign=0.0, css=None):
            f = Gtk.SignalListItemFactory()

            def setup(_f, li):
                lab = label("", css, xalign=xalign)
                li.set_child(lab)

            def bind(_f, li):
                t = li.get_item().data
                lab = li.get_child()
                lab.set_label(text_fn(t))
                cur = self.app.current()
                if cur and cur.get("path") and cur.get("path") == t.get("path"):
                    lab.add_css_class("track-playing")
                else:
                    lab.remove_css_class("track-playing")

            f.connect("setup", setup)
            f.connect("bind", bind)
            c = Gtk.ColumnViewColumn(title=title, factory=f)
            c.set_resizable(True)
            c.set_expand(expand)
            if width:
                c.set_fixed_width(width)
            if key_fn:
                def cmp(a, b, _d=None, k=key_fn):
                    ka, kb = k(a.data), k(b.data)
                    return -1 if ka < kb else (1 if ka > kb else 0)
                c.set_sorter(Gtk.CustomSorter.new(cmp, None))
            self.song_view.append_column(c)
            return c

        first = col("Titel", lambda t: t["title"], lambda t: sortkey(t["title"]), expand=True)
        col("Interpret", lambda t: t["artist"], lambda t: sortkey(t["artist"]), expand=True)
        col("Album", lambda t: t["album"],
            lambda t: (sortkey(t["album"]), t.get("disc") or 0, t.get("track") or 0), expand=True)
        col("Dauer", lambda t: fmt_time(t.get("duration") or 0, ns=False), lambda t: t.get("duration") or 0,
            width=70, xalign=1.0, css="mono")
        col("Genre", lambda t: t.get("genre") or "", lambda t: sortkey(t.get("genre")), width=120)
        col("Jahr", lambda t: t.get("year") or "", lambda t: t.get("year") or "", width=60)
        col("Format", lambda t: self.app._res_from_track(t), lambda t: (t.get("ext"), t.get("samplerate") or 0),
            width=190, css="mono dim")
        col("♥", lambda t: "♥" if t.get("loved") else "", lambda t: t.get("loved") or 0, width=36)
        col("Wdh.", lambda t: str(t.get("plays") or "") , lambda t: t.get("plays") or 0, width=56, xalign=1.0)
        self._song_first_col = first
        self._song_order = None         # Playlist: feste Reihenfolge
        sc = Gtk.ScrolledWindow(vexpand=True)
        sc.set_child(self.song_view)
        box.append(sc)

        ab = Gtk.ActionBar()
        self.song_info = label("", "dim")
        ab.pack_start(self.song_info)
        self.love_btn = Gtk.Button(icon_name="starred-symbolic", tooltip_text="Lieblingstitel an/aus")
        self.love_btn.connect("clicked", lambda *_: self._love_selected())
        self.pl_btn = Gtk.MenuButton(icon_name="list-add-symbolic", tooltip_text="Zu Playlist hinzufügen")
        self.pl_remove_btn = Gtk.Button(icon_name="list-remove-symbolic", tooltip_text="Aus Playlist entfernen")
        self.pl_remove_btn.connect("clicked", lambda *_: self._remove_from_playlist())
        self.folder_btn = Gtk.Button(icon_name="folder-open-symbolic", tooltip_text="Im Ordner zeigen")
        self.folder_btn.connect("clicked", lambda *_: self._selected_song() and
                                self._open_folder(self._selected_song()["path"]))
        for w in (self.folder_btn, self.pl_remove_btn, self.pl_btn, self.love_btn):
            ab.pack_end(w)
        box.append(ab)
        return box

    def _song_match(self, item, _d=None):
        if not self.search_text:
            return True
        t = item.data
        hay = " ".join((t["title"], t["artist"], t["album"], t.get("genre") or "",
                        t.get("composer") or "")).casefold()
        return all(w in hay for w in self.search_text.split())

    def _visible_songs(self):
        m = self.song_sort
        return [m.get_item(i).data for i in range(m.get_n_items())]

    def _on_song_activate(self, _cv, pos):
        tracks = self._visible_songs()
        if 0 <= pos < len(tracks):
            self.app.set_queue(tracks, pos, play=True)

    def _selected_song(self):
        it = self.song_sel.get_selected_item()
        return it.data if it else None

    def _update_song_actions(self):
        t = self._selected_song()
        for w in (self.love_btn, self.pl_btn, self.folder_btn):
            w.set_sensitive(t is not None)
        self.pl_remove_btn.set_visible(self.view == "pl")
        self.pl_remove_btn.set_sensitive(t is not None)
        menu = Gio.Menu()
        for name in sorted(self.app.settings["playlists"], key=sortkey):
            menu.append(name, "win.add-to-pl::" + name)
        menu.append("Neue Playlist …", "win.add-to-pl::__new__")
        self.pl_btn.set_menu_model(menu)
        if not hasattr(self, "_pl_action"):
            self._pl_action = Gio.SimpleAction.new("add-to-pl", GLib.VariantType.new("s"))
            self._pl_action.connect("activate", lambda _a, p: self._add_selected_to_playlist(p.unpack()))
            self.add_action(self._pl_action)

    def _love_selected(self):
        t = self._selected_song()
        if t:
            self.lib.set_loved(t["path"], not t.get("loved"))
            self._refresh_song_rows()

    def _add_selected_to_playlist(self, name):
        t = self._selected_song()
        if not t:
            return
        if not name or name == "__new__":
            self.new_playlist_dialog(initial=[t["path"]])
            return
        self.app.settings["playlists"].setdefault(name, []).append(t["path"])
        self.app._save_settings()
        self.toast("„%s“ zu %s hinzugefügt" % (t["title"], name))

    def _remove_from_playlist(self):
        t = self._selected_song()
        if t and self.view == "pl":
            lst = self.app.settings["playlists"].get(self.view_arg, [])
            if t["path"] in lst:
                lst.remove(t["path"])
                self.app._save_settings()
                self._fill_view()

    def _refresh_song_rows(self):
        n = self.song_store.get_n_items()
        self.song_store.items_changed(0, n, n)

    # ---------------------------------------------------------------- Künstler/Genres
    def _build_browse_page(self):
        pane = Gtk.Paned(orientation=Gtk.Orientation.HORIZONTAL)
        pane.set_position(250)
        self.browse_list = Gtk.ListBox()
        self.browse_list.add_css_class("navigation-sidebar")
        self.browse_list.connect("row-selected", self._on_browse_row)
        sc = Gtk.ScrolledWindow()
        sc.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        sc.set_child(self.browse_list)
        pane.set_start_child(sc)
        pane.set_shrink_start_child(False)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.browse_title = label("", "page-title")
        box.append(self.browse_title)
        self.browse_store = Gio.ListStore(item_type=Item)
        f = Gtk.SignalListItemFactory()
        f.connect("setup", self._album_setup)
        f.connect("bind", self._album_bind)
        gv = Gtk.GridView(model=Gtk.NoSelection(model=self.browse_store), factory=f)
        gv.set_max_columns(10)
        gv.set_single_click_activate(True)
        gv.connect("activate", self._on_album_activate)
        gv.set_margin_start(12)
        gv.set_margin_end(12)
        sc2 = Gtk.ScrolledWindow(vexpand=True, hexpand=True)
        sc2.set_child(gv)
        box.append(sc2)
        pane.set_end_child(box)
        return pane

    def _fill_browse(self, kind):
        self._browse_kind = kind
        self._browse_fill_lock = True
        while (r := self.browse_list.get_first_child()) is not None:
            self.browse_list.remove(r)
        names = self.lib.artists() if kind == "artists" else self.lib.genres()
        sel = None
        for n in names:
            row = Gtk.ListBoxRow()
            row.name = n
            row.set_child(label(n))
            self.browse_list.append(row)
            if n == getattr(self, "_browse_sel_" + kind, None):
                sel = row
        self._browse_fill_lock = False
        first = sel or self.browse_list.get_row_at_index(0)
        if first:
            self.browse_list.select_row(first)
        else:
            self.browse_store.remove_all()
            self.browse_title.set_label("")

    def _on_browse_row(self, _lb, row):
        if row is None or getattr(self, "_browse_fill_lock", False):
            return
        kind = self._browse_kind
        setattr(self, "_browse_sel_" + kind, row.name)
        self.browse_title.set_label(row.name)
        key = row.name.casefold()
        if kind == "artists":
            als = [a for a in self.lib.albums() if a["artist"].casefold() == key
                   or any(t["artist"].casefold() == key for t in a["tracks"])]
        else:
            als = [a for a in self.lib.albums() if any(t["genre"].casefold() == key for t in a["tracks"])]
        als.sort(key=lambda a: (a.get("year") or "9999", sortkey(a["album"])))
        self.browse_store.splice(0, self.browse_store.get_n_items(), [Item(a) for a in als])

    # ---------------------------------------------------------------- Deck (CDP-2)
    def _build_deck_page(self):
        box = Gtk.Box(spacing=24)
        box.set_margin_top(18)
        box.set_margin_bottom(18)
        box.set_margin_start(24)
        box.set_margin_end(24)
        self.disc_area = Gtk.DrawingArea(hexpand=True, vexpand=True)
        self.disc_area.set_draw_func(self._draw_disc)
        click = Gtk.GestureClick()
        click.connect("released", lambda *_: self.app.play_pause())
        self.disc_area.add_controller(click)
        drag = Gtk.GestureDrag()
        drag.connect("drag-begin", self._disc_drag_begin)
        drag.connect("drag-update", self._disc_drag_update)
        drag.connect("drag-end", self._disc_drag_end)
        self.disc_area.add_controller(drag)
        self._disc_drag = None
        box.append(self.disc_area)

        side = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        side.set_size_request(260, -1)
        side.append(self._sec("03 MEMORY"))
        mem = Gtk.Box(spacing=8, homogeneous=True)
        self.cue_btns = []
        for i in range(3):
            b = Gtk.Button()
            bb = Gtk.Box(spacing=10)
            bb.set_halign(Gtk.Align.CENTER)
            bb.append(Gtk.Label(label="abc"[i]))
            led = Gtk.Box()
            led.add_css_class("led")
            led.set_valign(Gtk.Align.CENTER)
            bb.append(led)
            b.set_child(bb)
            b.led = led
            b.add_css_class("key")
            b.set_tooltip_text("Leer: Merkpunkt setzen · belegt: anspringen · Rechtsklick: löschen")
            b.connect("clicked", lambda _b, k=i: self.app.cue_press(k))
            rc = Gtk.GestureClick(button=3)
            rc.connect("released", lambda *_a, k=i: self.app.cue_clear(k))
            b.add_controller(rc)
            mem.append(b)
            self.cue_btns.append(b)
        side.append(mem)
        side.append(self._sec("04 SHUTTLE"))
        sh = Gtk.Box(spacing=6, homogeneous=True)
        for txt, d in (("−30 s", -30), ("−5 s", -5), ("+5 s", 5), ("+30 s", 30)):
            sh.append(self._key(text=txt, cb=lambda dd=d: self.app.seek_relative(dd * 1e9)))
        side.append(sh)
        side.append(self._sec("06 TEMPO"))
        tbox = Gtk.Box(spacing=10)
        self.tempo = Gtk.Scale.new_with_range(Gtk.Orientation.VERTICAL, self.app.VS_MIN, self.app.VS_MAX, 1)
        self.tempo.set_inverted(True)
        self.tempo.set_value(100)
        self.tempo.add_mark(100, Gtk.PositionType.RIGHT, "100")
        for v in (50, 75, 125, 150):
            self.tempo.add_mark(v, Gtk.PositionType.RIGHT, str(v))
        self.tempo.set_size_request(-1, 260)
        self.tempo.set_vexpand(True)
        self.tempo.set_draw_value(False)
        self.tempo.add_css_class("seek")
        self.tempo.connect("value-changed", lambda s: self.app.set_varispeed(s.get_value()))
        tbox.append(self.tempo)
        tinfo = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        tinfo.set_valign(Gtk.Align.CENTER)
        reset = self._key(text="100 %", cb=lambda: self.tempo.set_value(100))
        tinfo.append(reset)
        tinfo.append(label("Tempo ≠ 100 % schaltet\ndie Bit-perfect-Wiedergabe\nvorübergehend aus.", "dim",
                           wrap=True))
        tinfo.append(label("KEY LOCK an: nur Tempo\n(Tonhöhe bleibt).", "dim", wrap=True))
        tbox.append(tinfo)
        side.append(tbox)
        self.deck_info = label("", "hero-meta", wrap=True)
        side.append(self.deck_info)
        box.append(side)
        return box

    def _draw_disc(self, _a, cr, w, h):
        cr.set_source_rgb(0.957, 0.957, 0.949)
        cr.paint()
        cr.set_source_rgb(0.80, 0.80, 0.81)       # Punktraster wie beim CDP-2
        for yy in range(8, h, 14):
            for xx in range(8, w, 14):
                cr.rectangle(xx, yy, 1.2, 1.2)
        cr.fill()
        r = min(w, h) / 2 / 1.12
        t = self.app.current() or {}
        key = t.get("cover") or (id(t.get("_cdcover")) if t.get("_cdcover") else None)
        if key != self.disc_surface_key:
            self.disc_surface_key = key
            self.disc_surface = None
            if t.get("cover"):
                p = self.lib.cover_path(t["cover"])
                self.disc_surface = surface_from_file(p) if p else None
            elif t.get("_cdcover"):
                self.disc_surface = surface_from_bytes(t["_cdcover"])
        lines = [t.get("title", "") or "mmp-1", t.get("artist", ""), t.get("album", ""),
                 "track %02d / %02d" % (self.app.index + 1, len(self.app.queue)) if t else ""]
        lcd.draw_disc(cr, w / 2, h / 2, r, self.disc_angle, self.disc_surface, lines)

    def _disc_drag_begin(self, g, x, y):
        w, h = self.disc_area.get_width(), self.disc_area.get_height()
        self._disc_drag = (w / 2, h / 2, None, self.app.engine.position())

    def _disc_drag_update(self, g, dx, dy):
        import math
        if self._disc_drag is None:
            return
        cx, cy, last, pos = self._disc_drag
        ok, sx, sy = g.get_start_point()
        ang = math.atan2(sy + dy - cy, sx + dx - cx)
        if last is None:
            self._disc_drag = (cx, cy, ang, pos)
            return
        d = (ang - last + math.pi) % (2 * math.pi) - math.pi
        self.disc_angle += d
        pos = max(0, pos + d / (2 * math.pi) * 1.8e9)      # eine Umdrehung = 1,8 s, wie CDP-2
        self._disc_drag = (cx, cy, ang, pos)

    def _disc_drag_end(self, g, dx, dy):
        if self._disc_drag and self._disc_drag[2] is not None and (abs(dx) + abs(dy)) > 6:
            self.app.seek_to(self._disc_drag[3])
        self._disc_drag = None

    # ---------------------------------------------------------------- Audio-CD
    def _build_cd_page(self):
        sc = Gtk.ScrolledWindow(vexpand=True)
        clamp = Adw.Clamp(maximum_size=1000)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=16)
        for m in ("top", "bottom", "start", "end"):
            getattr(box, "set_margin_" + m)(22)

        top = Gtk.Box(spacing=10)
        top.append(self._sec("03 GERÄTE  ·  AUDIO-CD"))
        sp = Gtk.Box(hexpand=True)
        top.append(sp)
        self.cd_drive = Gtk.DropDown.new_from_strings(ripper.list_drives() or ["/dev/sr0"])
        self.cd_drive.set_tooltip_text("CD-Laufwerk")
        top.append(self.cd_drive)
        self.cd_read_btn = self._key(text="CD lesen", cb=self.read_cd)
        top.append(self.cd_read_btn)
        top.append(self._key(text="eject", cb=self._eject))
        box.append(top)

        self.cd_status = Adw.StatusPage(icon_name="media-optical-cd-audio-symbolic", title="Audio-CD",
                                        description="Lege eine Audio-CD ein und klicke auf „CD lesen“.")
        self.cd_status.set_vexpand(True)
        box.append(self.cd_status)

        self.cd_body = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=16)
        self.cd_body.set_visible(False)
        hero = Gtk.Box(spacing=24)
        self.cd_cover = cover_picture(220)
        self.cd_cover.set_paintable(self.placeholder)
        self.cd_cover.set_valign(Gtk.Align.START)
        hero.append(self.cd_cover)
        grp = Adw.PreferencesGroup()
        grp.set_hexpand(True)
        self.cd_release = Adw.ComboRow(title="Veröffentlichung (MusicBrainz)")
        self.cd_release.connect("notify::selected", lambda *_: self._cd_release_changed())
        grp.add(self.cd_release)
        self.cd_album = Adw.EntryRow(title="Album")
        self.cd_artist = Adw.EntryRow(title="Interpret")
        self.cd_year = Adw.EntryRow(title="Jahr")
        self.cd_genre = Adw.EntryRow(title="Genre")
        for r in (self.cd_album, self.cd_artist, self.cd_year, self.cd_genre):
            grp.add(r)
        hero.append(grp)
        self.cd_body.append(hero)

        self.cd_list = Gtk.ListBox()
        self.cd_list.add_css_class("boxed-list")
        self.cd_list.add_css_class("cd-tracks")
        self.cd_list.set_selection_mode(Gtk.SelectionMode.NONE)
        self.cd_body.append(self.cd_list)

        act = Gtk.Box(spacing=10)
        play = Gtk.Button(label="▶  CD abspielen")
        play.add_css_class("pill")
        play.connect("clicked", lambda *_: self.app.play_cd(0))
        act.append(play)
        act.append(Gtk.Box(hexpand=True))
        self.fmt_ids = [f for f, _n in ripper.available_formats()] or [ripper.DEFAULT_FORMAT]
        names = [dict(ripper.available_formats()).get(f, f) for f in self.fmt_ids]
        self.cd_fmt = Gtk.DropDown.new_from_strings(names)
        cur = self.app.settings["import_format"]
        if cur in self.fmt_ids:
            self.cd_fmt.set_selected(self.fmt_ids.index(cur))
        self.cd_fmt.connect("notify::selected", lambda d, _p: self.app.setting(
            "import_format", self.fmt_ids[d.get_selected()]))
        act.append(self.cd_fmt)
        self.cd_import_btn = Gtk.Button(label="Importieren")
        self.cd_import_btn.add_css_class("suggested-action")
        self.cd_import_btn.add_css_class("pill")
        self.cd_import_btn.connect("clicked", lambda *_: self.start_import())
        act.append(self.cd_import_btn)
        self.cd_body.append(act)
        self.cd_target = label("", "dim")
        self.cd_body.append(self.cd_target)
        self.cd_progress = Gtk.ProgressBar(show_text=True)
        self.cd_progress.set_visible(False)
        self.cd_body.append(self.cd_progress)
        box.append(self.cd_body)
        clamp.set_child(box)
        sc.set_child(clamp)
        self.cd_rows = []
        self.cd_releases = []
        return sc

    def _drive(self):
        it = self.cd_drive.get_selected_item()
        return it.get_string() if it else "/dev/sr0"

    def read_cd(self):
        if self.cd_reading or (self.ripper and self.ripper.running):
            return
        drives = ripper.list_drives()
        if not drives:
            self.cd_status.set_title("Kein CD-Laufwerk gefunden")
            self.cd_status.set_description("Schließe ein CD/DVD-Laufwerk an (auch USB) und versuche es erneut.")
            self.cd_status.set_visible(True)
            self.cd_body.set_visible(False)
            return
        self.cd_drive.set_model(Gtk.StringList.new(drives))
        dev = self._drive()
        self.cd_reading = True
        if self.app.engine.uri and self.app.engine.uri.startswith("cdda://"):
            self.app.stop()
        self.cd_status.set_title("CD wird gelesen …")
        self.cd_status.set_description(dev)
        self.cd_status.set_visible(True)
        self.cd_body.set_visible(False)
        ripper.read_disc(dev, self._cd_read_done)

    def _cd_read_done(self, info, err):
        self.cd_reading = False
        if err or not info:
            self.cd_status.set_title("Keine Audio-CD")
            self.cd_status.set_description(err or "")
            self.app.cd_info = None
            self.refresh_sidebar()
            return False
        info["meta"] = {"album": info["cdtext"].get("album") or "Audio-CD",
                        "artist": info["cdtext"].get("artist") or "Unbekannter Interpret",
                        "year": "", "genre": "", "disc": 1, "discs": 1}
        info["cover"] = None
        self.app.cd_info = info
        self.cd_releases = []
        self._fill_cd()
        self.cd_status.set_visible(False)
        self.cd_body.set_visible(True)
        self.refresh_sidebar()
        self.toast("CD mit %d Titeln gelesen – suche bei MusicBrainz …" % len(info["tracks"]))
        discid, toc = info.get("discid"), info.get("toc")

        def work():
            rels, e = musicbrainz.lookup(discid, toc)
            GLib.idle_add(self._cd_mb_done, rels, e)

        threading.Thread(target=work, daemon=True).start()
        return False

    def _cd_mb_done(self, rels, err):
        if not self.app.cd_info:
            return False
        if err:
            self.toast(err + " – du kannst Album und Titel selbst eintragen")
        self.cd_releases = rels
        labels = ["%s – %s%s%s" % (r["artist"], r["title"], " (%s)" % r["year"] if r["year"] else "",
                                   " [%s]" % r["country"] if r["country"] else "") for r in rels]
        self._cd_release_lock = True
        self.cd_release.set_model(Gtk.StringList.new(labels or ["Keine Daten gefunden"]))
        self.cd_release.set_sensitive(bool(rels))
        self._cd_release_lock = False
        if rels:
            self.cd_release.set_selected(0)
            self._cd_release_changed()
        return False

    def _cd_release_changed(self):
        if getattr(self, "_cd_release_lock", False) or not self.cd_releases or not self.app.cd_info:
            return
        i = self.cd_release.get_selected()
        if not (0 <= i < len(self.cd_releases)):
            return
        rel = self.cd_releases[i]
        info = self.app.cd_info
        info["meta"] = {"album": rel["title"], "artist": rel["artist"], "year": rel["year"],
                        "genre": rel["genre"], "disc": rel["disc"], "discs": rel["discs"],
                        "mb_release": rel["mb_release"]}
        by_num = {t["number"]: t for t in rel["tracks"]}
        for t in info["tracks"]:
            m = by_num.get(t["number"])
            if m:
                t.update({"title": m["title"], "artist": m["artist"], "mb_recording": m["mb_recording"]})
        self._fill_cd()
        info["cover"] = None
        if self.app.settings["import_cover"]:
            mbid = rel["mb_release"]

            def work():
                data = musicbrainz.fetch_cover(mbid)
                if data is None:
                    data = coverart.find_and_fetch(rel["artist"], rel["title"])
                GLib.idle_add(self._cd_cover_done, mbid, data)

            threading.Thread(target=work, daemon=True).start()

    def _cd_cover_done(self, mbid, data):
        info = self.app.cd_info
        if info and (info.get("meta") or {}).get("mb_release") == mbid and data:
            info["cover"] = data
            tex = texture_from_bytes(data)
            if tex:
                self.cd_cover.set_paintable(tex)
        return False

    def _fill_cd(self):
        info = self.app.cd_info
        meta = info["meta"]
        self.cd_album.set_text(meta.get("album") or "")
        self.cd_artist.set_text(meta.get("artist") or "")
        self.cd_year.set_text(meta.get("year") or "")
        self.cd_genre.set_text(meta.get("genre") or "")
        self.cd_cover.set_paintable(texture_from_bytes(info["cover"]) if info.get("cover") else self.placeholder)
        while (r := self.cd_list.get_first_child()) is not None:
            self.cd_list.remove(r)
        self.cd_rows = []
        for t in info["tracks"]:
            row = Gtk.ListBoxRow()
            b = Gtk.Box(spacing=10)
            chk = Gtk.CheckButton(active=True)
            chk.set_tooltip_text("Importieren")
            b.append(chk)
            b.append(label("%02d" % t["number"], "track-num"))
            ent = Gtk.Entry(text=t.get("title") or "Titel %d" % t["number"], hexpand=True)
            ent.add_css_class("flat")
            b.append(ent)
            st = Gtk.Image()
            b.append(st)
            b.append(label(fmt_time(t.get("length_s") or 0, ns=False), "dim mono"))
            pb = Gtk.Button(icon_name="media-playback-start-symbolic")
            pb.add_css_class("flat")
            pb.connect("clicked", lambda _b, n=t["number"]: self._cd_play(n))
            b.append(pb)
            row.set_child(b)
            self.cd_list.append(row)
            self.cd_rows.append((t, chk, ent, st))
        self._update_cd_target()

    def _cd_play(self, number):
        self._cd_collect()
        self.app.play_cd(number - 1)

    def _cd_collect(self):
        info = self.app.cd_info
        meta = info["meta"]
        meta["album"] = self.cd_album.get_text().strip() or "Audio-CD"
        meta["artist"] = self.cd_artist.get_text().strip() or "Unbekannter Interpret"
        meta["year"] = self.cd_year.get_text().strip()[:4]
        meta["genre"] = self.cd_genre.get_text().strip()
        sel = []
        for t, chk, ent, _st in self.cd_rows:
            t["title"] = ent.get_text().strip() or "Titel %d" % t["number"]
            if chk.get_active():
                sel.append(t)
        return meta, sel

    def import_dir(self):
        d = self.app.settings.get("import_dir") or ""
        if d and os.path.isdir(d):
            return d
        locs = [p for p in self.app.locations() if os.path.isdir(p) and os.access(p, os.W_OK)]
        from .app import music_dir
        return locs[0] if locs else music_dir()

    def _update_cd_target(self):
        self.cd_target.set_label("Ziel: %s   ·   Fehlerkorrektur: %s" % (
            self.import_dir(), "an (cdparanoia)" if self.app.settings["import_paranoia"] else "aus"))

    def start_import(self):
        if not self.app.cd_info:
            return
        if self.ripper and self.ripper.running:
            self.ripper.cancel()
            return
        meta, sel = self._cd_collect()
        if not sel:
            self.toast("Keine Titel ausgewählt")
            return
        if self.app.engine.uri and self.app.engine.uri.startswith("cdda://"):
            self.app.stop()
        fmt = self.fmt_ids[self.cd_fmt.get_selected()] if self.fmt_ids else ripper.DEFAULT_FORMAT
        base = self.import_dir()
        meta["track_count"] = len(self.app.cd_info["tracks"])     # Titelzahl der CD, nicht der Auswahl
        self.ripper = ripper.Ripper(self.app.cd_info["device"], meta, sel, fmt, base,
                                    cover=self.app.cd_info.get("cover"),
                                    paranoia=self.app.settings["import_paranoia"])
        self.ripper.connect("progress", self._rip_progress)
        self.ripper.connect("track-done", self._rip_track_done)
        self.ripper.connect("finished", self._rip_finished)
        self.cd_import_btn.set_label("Abbrechen")
        self.cd_import_btn.remove_css_class("suggested-action")
        self.cd_import_btn.add_css_class("destructive-action")
        self.cd_progress.set_visible(True)
        self.cd_progress.set_fraction(0)
        for _t, _c, _e, st in self.cd_rows:
            st.set_from_icon_name(None)
        self.ripper.start()

    def _rip_progress(self, r, i, frac, total):
        self.cd_progress.set_fraction(total)
        t = r.tracks[min(i, len(r.tracks) - 1)]
        self.cd_progress.set_text("Titel %d von %d: %s  ·  %d %%" % (i + 1, len(r.tracks), t["title"],
                                                                   round(total * 100)))
        for tt, _c, _e, st in self.cd_rows:
            if tt["number"] == t["number"] and frac < 1:
                st.set_from_icon_name("media-record-symbolic")

    def _rip_track_done(self, _r, number, path):
        for tt, _c, _e, st in self.cd_rows:
            if tt["number"] == number:
                st.set_from_icon_name("object-select-symbolic")
        self.lib.add_file(path)

    def _rip_finished(self, r, ok, err):
        self.cd_import_btn.set_label("Importieren")
        self.cd_import_btn.remove_css_class("destructive-action")
        self.cd_import_btn.add_css_class("suggested-action")
        if err:
            self.cd_progress.set_text("%d Titel importiert – %s" % (ok, err))
            self.toast("CD-Import: " + err)
        else:
            self.cd_progress.set_text("Fertig: %d Titel importiert" % ok)
            self.toast("CD importiert: %d Titel in der Mediathek" % ok)
            if self.app.settings["import_eject"]:
                ripper.eject(r.device)
        base = r.base_dir
        if not any(base == p or base.startswith(os.path.join(p, "")) for p in self.app.locations()) \
                and os.path.abspath(base) != os.path.expanduser("~"):
            if len(self.app.locations()) < 40:
                self.app.settings["locations"].append(base)
                self.app._save_settings()
        self.refresh_all()

    def _eject(self):
        if self.app.engine.uri and self.app.engine.uri.startswith("cdda://"):
            self.app.stop()
        ripper.eject(self._drive())
        self.app.cd_info = None
        self.cd_status.set_title("Audio-CD")
        self.cd_status.set_description("Lege eine Audio-CD ein und klicke auf „CD lesen“.")
        self.cd_status.set_visible(True)
        self.cd_body.set_visible(False)
        self.refresh_sidebar()

    # ================================================================ Ansichten
    TITLES = {"recent": "Zuletzt hinzugefügt", "artists": "Künstler", "albums": "Alben", "songs": "Titel",
              "genres": "Genres", "loved": "Lieblingstitel", "top": "Meistgespielt", "deck": "Deck",
              "cd": "Audio-CD", "search": "Suche"}

    def show_view(self, view, arg=None):
        self.view, self.view_arg = view, arg
        self.back_btn.set_visible(False)
        self._fill_view()
        if view not in ("search",):
            self._select_side(view, arg)

    def _fill_view(self):
        v, arg = self.view, self.view_arg
        has_music = bool(self.lib.tracks)
        if v == "album":
            al = next((a for a in self.lib.albums() if a["key"] == arg), None)
            if al:
                self.cur_album = al
                self._fill_album()
                return
            v = self.view = "albums"
        title = self.TITLES.get(v, "")
        sub = ""
        if v in ("albums", "recent"):
            als = self.lib.albums()
            if v == "recent":
                als = sorted(als, key=lambda a: -a["added"])[:120]
            self.album_store.splice(0, self.album_store.get_n_items(), [Item(a) for a in als])
            self.grid_title.set_label(title)
            sub = "%d Alben" % len(als)
            page = "grid" if has_music else "empty"
        elif v in ("songs", "loved", "top", "loc", "pl", "search"):
            tracks = self.lib.all_tracks()
            if v == "loved":
                tracks = [t for t in tracks if t.get("loved")]
            elif v == "top":
                tracks = sorted((t for t in tracks if t.get("plays")), key=lambda t: -t["plays"])[:200]
            elif v == "loc":
                tracks = self.lib.tracks_in(arg)
                tracks.sort(key=lambda t: t["path"])
                title = os.path.basename(arg.rstrip("/")) or arg
                sub = arg
            elif v == "pl":
                tracks = [self.lib.get(p) for p in self.app.settings["playlists"].get(arg, [])]
                tracks = [t for t in tracks if t]
                title = arg
            elif v == "songs":
                tracks.sort(key=lambda t: (sortkey(t["artist"]), sortkey(t["album"]),
                                           t.get("disc") or 0, t.get("track") or 0))
            if v not in ("songs", "search"):
                self.song_view.sort_by_column(None, Gtk.SortType.ASCENDING)
            self.song_store.splice(0, self.song_store.get_n_items(), [Item(t) for t in tracks])
            self.song_filter.changed(Gtk.FilterChange.DIFFERENT)
            self.songs_title.set_label(title)
            dur = sum(t.get("duration") or 0 for t in tracks)
            sub = sub or "%d Titel · %s" % (len(tracks), fmt_total(dur))
            self.song_info.set_label("%d Titel · %s" % (len(tracks), fmt_total(dur)))
            self._update_song_actions()
            page = "songs" if (has_music or v == "pl") else "empty"
        elif v in ("artists", "genres"):
            self._fill_browse(v)
            page = "browse" if has_music else "empty"
        elif v == "deck":
            page = "deck"
            self.modes_changed()
        elif v == "cd":
            page = "cd"
            self._update_cd_target()
            if not self.app.cd_info and not self.cd_reading and ripper.list_drives():
                self.read_cd()
        else:
            page = "grid"
        self.title.set_title(title)
        self.title.set_subtitle(sub)
        self.stack.set_visible_child_name(page)

    def refresh_all(self):
        self.covers.clear()
        self.refresh_sidebar()
        if self.view == "album":
            self._fill_view()
        else:
            self._fill_view()

    def album_cover_changed(self):
        self.covers.clear()
        if self.view in ("albums", "recent"):
            self._fill_view()
        elif self.view == "album" and self.cur_album:
            self._fill_view()
        elif self.view in ("artists", "genres"):
            row = self.browse_list.get_selected_row()
            if row:
                self._on_browse_row(self.browse_list, row)
        self.track_changed()
        return False

    def _on_search(self, entry):
        self.search_text = entry.get_text().strip().casefold()
        if self.search_text:
            if self.view not in ("songs", "loc", "pl", "loved", "top", "search"):
                self.view, self.view_arg = "search", None
                self._fill_view()
                self.side.unselect_all()
            self.song_filter.changed(Gtk.FilterChange.DIFFERENT)
            n = self.song_sort.get_n_items()
            self.title.set_subtitle("%d Treffer" % n)
        else:
            self.song_filter.changed(Gtk.FilterChange.LESS_STRICT)
            if self.view == "search":
                self.show_view("songs")

    def focus_search(self):
        self.split.set_show_sidebar(True)
        self.search.grab_focus()

    # ================================================================ Rückmeldungen von der App
    def set_scan_status(self, text):
        self._scan_msg = text
        self._update_status()
        return False

    def set_cover_status(self, text):
        self._cover_msg = text
        self._update_status()
        return False

    def _update_status(self):
        text = self._scan_msg or self._cover_msg
        self.status_box.set_visible(bool(text))
        self.status_label.set_label(text or "")
        if text:
            self.status_spin.start()
        else:
            self.status_spin.stop()

    def queue_changed(self):
        self.track_changed()

    def track_changed(self):
        t = self.app.current() or {}
        if t.get("cover"):
            self._set_cover(self.now_cover, t["cover"], 160)
        elif t.get("_cdcover"):
            self.now_cover.cover_name = None
            self.now_cover.set_paintable(texture_from_bytes(t["_cdcover"]) or self.placeholder)
        else:
            self.now_cover.cover_name = None
            self.now_cover.set_paintable(self.placeholder)
        if self.view == "album" and self.cur_album:
            self._fill_album()
        elif self.stack.get_visible_child_name() == "songs":
            self._refresh_song_rows()
        self.disc_area.queue_draw()
        self.modes_changed()
        self.lcd_area.queue_draw()

    def state_changed(self):
        playing = self.app.engine.state == "playing"
        self.play_btn.set_child(Gtk.Image.new_from_icon_name(
            "media-playback-pause-symbolic" if playing else "media-playback-start-symbolic"))
        self.lcd_area.queue_draw()

    def display_changed(self):
        self.lcd_area.queue_draw()

    def modes_changed(self):
        s = self.app.settings
        for b, on in ((self.shuffle_btn, s["shuffle"]), (self.repeat_btn, s["repeat"] > 0),
                      (self.keylock_btn, s["keylock"])):
            (b.led.add_css_class if on else b.led.remove_css_class)("on")
        self.repeat_btn.get_child().get_first_child().set_label("repeat 1" if s["repeat"] == 2 else "repeat")
        cues = self.app.cues()
        for b, c in zip(self.cue_btns, cues):
            (b.led.add_css_class if c is not None else b.led.remove_css_class)("on")
        if abs(self.tempo.get_value() - self.app.tempo) > 0.5:
            self.tempo.set_value(self.app.tempo)
        t = self.app.current() or {}
        bp = self.app.engine.bitperfect()
        self.deck_info.set_label("%s\n%s\n%s" % (
            self.app._res_from_track(t) if t else "—",
            "BIT-PERFECT: Samples werden unverändert ausgegeben" if bp
            else ("TEMPO %d %% · %s" % (self.app.tempo, "TIME STRETCH" if s["keylock"] else "VARISPEED")
                  if self.app.tempo != 100 else "Lautstärke unter 100 % – PipeWire regelt digital"),
            "Bit-perfect bei Tempo 100 % und Lautstärke 100 %\n(leiser stellen am Verstärker/Gerät)"))
        self.lcd_area.queue_draw()

    def toast(self, text):
        t = Adw.Toast.new(text)
        t.set_timeout(4)
        self.toasts.add_toast(t)
        return False

    # ================================================================ Display & Takt
    def _draw_lcd(self, _a, cr, w, h):
        lcd.draw_display(cr, w, h, self.app.display_state())

    def _toggle_remain(self):
        self.app.setting("remain", not self.app.settings["remain"])
        self.lcd_area.queue_draw()

    def _tick(self, widget, clock):
        t = clock.get_frame_time() / 1e6
        dt = 0.0 if self._last_frame is None else min(0.1, t - self._last_frame)
        self._last_frame = t
        busy = self.app.animate(dt)
        playing = self.app.engine.state == "playing"
        if playing and self._disc_drag is None:
            self.disc_angle += dt * 2 * 3.14159 * 0.55 * self.app.tempo / 100
        self._idle_acc += dt
        if busy or self._idle_acc > 0.25:
            widget.queue_draw()
            if self.stack.get_visible_child_name() == "deck" and (playing or self._disc_drag):
                self.disc_area.queue_draw()
        if self._idle_acc > 0.25:
            self._idle_acc = 0.0
            self._update_seek()
        return True

    def _update_seek(self):
        e = self.app.engine
        dur = e.duration()
        if not dur:
            t = self.app.current()
            dur = int((t.get("duration") or 0) * 1e9) if t else 0
        pos = e.position()
        if not self._seek_drag:
            self.seek.set_range(0, max(1, dur / 1e9))
            self.seek.set_value(pos / 1e9)
        self.pos_label.set_label(fmt_time(pos))
        self.dur_label.set_label("-" + fmt_time(max(0, dur - pos)) if dur else "0:00")

    def _on_seek(self, _s, _scroll, value):
        # Beim Ziehen nicht bei jeder Mausbewegung springen: kurz warten, dann einmal spulen.
        self._seek_drag = True
        self._seek_target = value
        if getattr(self, "_seek_timer", 0):
            GLib.source_remove(self._seek_timer)
        self._seek_timer = GLib.timeout_add(180, self._do_seek)
        return False

    def _do_seek(self):
        self._seek_timer = 0
        self._seek_drag = False
        self.app.seek_to(int(self._seek_target * 1e9))
        return False

    # ================================================================ Tastatur, Drop
    def _on_key(self, _c, keyval, _code, state):
        focus = self.get_focus()
        if isinstance(focus, (Gtk.Editable, Gtk.Text)) or (focus and focus.get_ancestor(Gtk.Entry)):
            return False
        ctrl = bool(state & Gdk.ModifierType.CONTROL_MASK)
        if keyval == Gdk.KEY_space and not ctrl:
            self.app.play_pause()
            return True
        if keyval in (Gdk.KEY_Left, Gdk.KEY_Right) and state & Gdk.ModifierType.SHIFT_MASK:
            self.app.seek_relative((10 if keyval == Gdk.KEY_Right else -10) * 1e9)
            return True
        if keyval in (Gdk.KEY_AudioPlay, Gdk.KEY_AudioPause):
            self.app.play_pause()
            return True
        if keyval == Gdk.KEY_AudioNext:
            self.app.next_track()
            return True
        if keyval == Gdk.KEY_AudioPrev:
            self.app.prev_track(True)
            return True
        return False

    def _on_drop(self, _t, value, _x, _y):
        files = value.get_files() if hasattr(value, "get_files") else []
        paths = [f.get_path() for f in files if f.get_path()]
        dirs = [p for p in paths if os.path.isdir(p)]
        if dirs and len(dirs) == len(paths):
            for d in dirs:
                self.app.add_location(d)
        else:
            self.app.open_paths(paths)
        return True

    def _on_close(self, *_):
        return False

    # ================================================================ Dialoge
    def add_location_dialog(self):
        if len(self.app.locations()) >= 40:
            self.toast("Höchstens 40 Orte möglich – entferne zuerst einen Ort in den Einstellungen")
            return
        dlg = Gtk.FileDialog(title="Musikordner hinzufügen", modal=True)

        def done(d, res):
            try:
                if hasattr(d, "select_multiple_folders_finish"):
                    files = d.select_multiple_folders_finish(res)
                    paths = [files.get_item(i).get_path() for i in range(files.get_n_items())]
                else:
                    paths = [d.select_folder_finish(res).get_path()]
            except GLib.Error:
                return
            for p in paths:
                if p:
                    self.app.add_location(p)

        if hasattr(dlg, "select_multiple_folders"):
            dlg.select_multiple_folders(self, None, done)
        else:
            dlg.select_folder(self, None, done)

    def open_files_dialog(self):
        dlg = Gtk.FileDialog(title="Dateien öffnen", modal=True)
        flt = Gtk.FileFilter()
        flt.set_name("Audio und Playlists")
        flt.add_mime_type("audio/*")
        for ext in ("m3u", "m3u8", "pls", "flac", "ape", "wv", "dsf", "dff", "mka", "opus"):
            flt.add_suffix(ext)
        store = Gio.ListStore(item_type=Gtk.FileFilter)
        store.append(flt)
        dlg.set_filters(store)

        def done(d, res):
            try:
                files = d.open_multiple_finish(res)
            except GLib.Error:
                return
            self.app.open_paths([files.get_item(i).get_path() for i in range(files.get_n_items())])

        dlg.open_multiple(self, None, done)

    def _alert(self, heading, body, extra=None, responses=(("cancel", "Abbrechen"),), default=None, cb=None):
        if hasattr(Adw, "AlertDialog"):
            d = Adw.AlertDialog(heading=heading, body=body)
        else:
            d = Adw.MessageDialog(transient_for=self, heading=heading, body=body)
        for rid, lab in responses:
            d.add_response(rid, lab)
        if default:
            d.set_default_response(default)
            d.set_response_appearance(default, Adw.ResponseAppearance.SUGGESTED)
        if extra is not None:
            d.set_extra_child(extra)
        if cb:
            d.connect("response", lambda _d, r: cb(r))
        if hasattr(Adw, "AlertDialog"):
            d.present(self)
        else:
            d.present()
        return d

    def new_playlist_dialog(self, initial=None):
        ent = Gtk.Entry(placeholder_text="Name der Playlist", activates_default=True)

        def resp(r):
            name = ent.get_text().strip()
            if r == "ok" and name:
                self.app.settings["playlists"].setdefault(name, []).extend(initial or [])
                self.app._save_settings()
                self.refresh_sidebar()
                self._update_song_actions()

        self._alert("Neue Playlist", "", ent, (("cancel", "Abbrechen"), ("ok", "Anlegen")), "ok", resp)

    def cover_search_dialog(self, album):
        if not album:
            return
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        q = Gtk.Box(spacing=6)
        e_artist = Gtk.Entry(text=album["artist"], hexpand=True)
        e_album = Gtk.Entry(text=album["album"], hexpand=True)
        go = Gtk.Button(icon_name="system-search-symbolic")
        q.append(e_artist)
        q.append(e_album)
        q.append(go)
        box.append(q)
        flow = Gtk.FlowBox(max_children_per_line=4, min_children_per_line=2, selection_mode=Gtk.SelectionMode.NONE,
                           homogeneous=True, row_spacing=8, column_spacing=8)
        sc = Gtk.ScrolledWindow(min_content_height=380, min_content_width=600)
        sc.set_child(flow)
        box.append(sc)
        status = label("Suche …", "dim")
        box.append(status)
        lib_tracks = album["tracks"]
        dlg_ref = {}

        def pick(cand):
            status.set_label("Lade Cover …")

            def work():
                data = coverart.download(cand)
                GLib.idle_add(apply, data)

            threading.Thread(target=work, daemon=True).start()

        def apply(data):
            if not data:
                status.set_label("Download fehlgeschlagen")
                return False
            _name, written = self.lib.set_album_cover(lib_tracks, data,
                                                      write_folder=self.app.settings["covers_to_folder"])
            self.toast("Cover gesetzt" + (" und als %s gespeichert" % os.path.basename(written[0])
                                          if written else ""))
            d = dlg_ref.get("d")
            if d is not None:
                (d.close if hasattr(d, "close") else d.destroy)()
            self.album_cover_changed()
            return False

        def show(cands):
            while (c := flow.get_first_child()) is not None:
                flow.remove(c)
            status.set_label("%d Treffer – zum Übernehmen anklicken" % len(cands) if cands else
                             "Nichts gefunden – Suchbegriffe ändern")
            for c in cands:
                b = Gtk.Button()
                b.add_css_class("flat")
                v = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
                pic = cover_picture(140)
                pic.set_paintable(self.placeholder)
                v.append(pic)
                v.append(label(c["title"], "tile-title"))
                v.append(label("%s · %s · %s" % (c["artist"], c["year"] or "–", c["source"]), "tile-sub"))
                b.set_child(v)
                b.connect("clicked", lambda _b, cc=c: pick(cc))
                flow.append(b)

                def thumb(url=c["thumb"], p=pic):
                    data = coverart.download_thumb(url)
                    if data:
                        GLib.idle_add(lambda: (p.set_paintable(texture_from_bytes(data) or self.placeholder),
                                               False)[1])
                threading.Thread(target=thumb, daemon=True).start()
            return False

        def search(*_):
            status.set_label("Suche …")
            a, b = e_artist.get_text(), e_album.get_text()
            threading.Thread(target=lambda: GLib.idle_add(show, coverart.search(a, b)), daemon=True).start()

        go.connect("clicked", search)
        e_album.connect("activate", search)
        e_artist.connect("activate", search)
        search()
        dlg_ref["d"] = self._alert("Cover suchen", "%s – %s" % (album["artist"], album["album"]), box,
                                   (("cancel", "Schließen"),))

    def show_preferences(self):
        use_dialog = hasattr(Adw, "PreferencesDialog")
        win = Adw.PreferencesDialog() if use_dialog else Adw.PreferencesWindow(transient_for=self, modal=True)
        s = self.app.settings

        page = Adw.PreferencesPage(title="Mediathek", icon_name="folder-music-symbolic")
        grp = Adw.PreferencesGroup(title="Orte (%d von 40)" % len(self.app.locations()),
                                   description="Ordner, die thisismade MMP-1 nach Musik durchsucht – auch externe "
                                               "Laufwerke und Netzwerkfreigaben.")
        add = Gtk.Button(icon_name="list-add-symbolic", valign=Gtk.Align.CENTER)
        add.add_css_class("flat")
        add.set_tooltip_text("Ort hinzufügen")

        def add_clicked(*_):
            (win.close if use_dialog else win.destroy)()
            self.add_location_dialog()

        add.connect("clicked", add_clicked)
        grp.set_header_suffix(add)
        for p in self.app.locations():
            row = Adw.ActionRow(title=os.path.basename(p.rstrip("/")) or p, subtitle=p)
            row.set_subtitle_selectable(True)
            n = len(self.lib.tracks_in(p))
            row.add_suffix(label("%d Titel" % n, "dim"))
            rm = Gtk.Button(icon_name="user-trash-symbolic", valign=Gtk.Align.CENTER)
            rm.add_css_class("flat")
            rm.set_tooltip_text("Ort entfernen (Dateien bleiben erhalten)")

            def remove(_b, path=p, r=row, g=grp):
                self.app.remove_location(path)
                g.remove(r)
            rm.connect("clicked", remove)
            row.add_suffix(rm)
            grp.add(row)
        page.add(grp)
        g2 = Adw.PreferencesGroup(title="Album-Artwork")
        r1 = Adw.SwitchRow(title="Fehlende Cover automatisch im Internet suchen",
                           subtitle="MusicBrainz / Cover Art Archive, ersatzweise iTunes und Deezer")
        r1.set_active(s["auto_covers"])
        r1.connect("notify::active", lambda r, _p: self.app.setting("auto_covers", r.get_active()))
        r2 = Adw.SwitchRow(title="Gefundene Cover in den Album-Ordner speichern",
                           subtitle="als cover.jpg – nur wenn dort noch keine Grafik liegt")
        r2.set_active(s["covers_to_folder"])
        r2.connect("notify::active", lambda r, _p: self.app.setting("covers_to_folder", r.get_active()))
        g2.add(r1)
        g2.add(r2)
        page.add(g2)
        win.add(page)

        page2 = Adw.PreferencesPage(title="CD-Import", icon_name="media-optical-cd-audio-symbolic")
        g3 = Adw.PreferencesGroup(title="Import")
        fmts = ripper.available_formats()
        fr = Adw.ComboRow(title="Format", model=Gtk.StringList.new([n for _f, n in fmts]))
        ids = [f for f, _n in fmts]
        if s["import_format"] in ids:
            fr.set_selected(ids.index(s["import_format"]))
        fr.connect("notify::selected", lambda r, _p: ids and self.app.setting("import_format", ids[r.get_selected()]))
        g3.add(fr)
        dr = Adw.ActionRow(title="Zielordner", subtitle=self.import_dir())
        ch = Gtk.Button(label="Ändern …", valign=Gtk.Align.CENTER)

        def choose(*_):
            d = Gtk.FileDialog(title="Zielordner für CD-Importe")

            def done(dd, res):
                try:
                    f = dd.select_folder_finish(res)
                except GLib.Error:
                    return
                self.app.setting("import_dir", f.get_path())
                dr.set_subtitle(f.get_path())
                self._update_cd_target()
            d.select_folder(self, None, done)
        ch.connect("clicked", choose)
        dr.add_suffix(ch)
        g3.add(dr)
        for key, title, sub in (("import_paranoia", "Fehlerkorrektur (cdparanoia)",
                                 "Langsamer, aber exakte Kopie auch bei Kratzern"),
                                ("import_cover", "Cover laden", "Albumcover aus dem Internet einbetten"),
                                ("import_eject", "Nach dem Import auswerfen", "")):
            r = Adw.SwitchRow(title=title, subtitle=sub)
            r.set_active(s[key])
            r.connect("notify::active", lambda rr, _p, k=key: (self.app.setting(k, rr.get_active()),
                                                               self._update_cd_target()))
            g3.add(r)
        page2.add(g3)
        g4 = Adw.PreferencesGroup(title="Hinweis",
                                  description="Beim Import wird nichts umgerechnet: CD-Audio bleibt 44,1 kHz / 16 bit "
                                              "(Ausnahme Opus: das Format kennt nur 48 kHz). "
                                              "Die Titel landen in <Ziel>/<Interpret>/<Album>/.")
        page2.add(g4)
        win.add(page2)

        page3 = Adw.PreferencesPage(title="Wiedergabe", icon_name="audio-speakers-symbolic")
        g5 = Adw.PreferencesGroup(title="Bit-perfect",
                                  description="thisismade MMP-1 verändert die Auflösung nicht: kein Resampling, keine "
                                              "Software-Lautstärke, keine Umrechnung – bei Tempo 100 % und "
                                              "Lautstärke 100 % (dann leuchtet BIT-PERFECT im Display). "
                                              "Damit PipeWire die Abtastrate des Titels übernimmt, kann in "
                                              "~/.config/pipewire/pipewire.conf.d/ default.clock.allowed-rates "
                                              "gesetzt werden (z. B. [ 44100 48000 88200 96000 176400 192000 ]).")
        page3.add(g5)
        win.add(page3)
        if use_dialog:
            win.present(self)
        else:
            win.present()

    def show_about(self):
        kw = dict(application_name=APP_NAME, application_icon=APP_ID, developer_name="thisismade",
                  version=VERSION, website=HOMEPAGE, license_type=Gtk.License.BSD,
                  comments="Musik-Mediathek-Player für GNOME – CDP-2-Display trifft Mediathek.\n"
                           "Spielt alle Formate, die GStreamer kennt, bit-perfect; importiert Audio-CDs.")
        if hasattr(Adw, "AboutDialog"):
            Adw.AboutDialog(**kw).present(self)
        else:
            Adw.AboutWindow(transient_for=self, **kw).present()

    def show_shortcuts(self):
        text = ("<tt>Leertaste</tt>  Abspielen/Pause\n<tt>Strg+→ / Strg+←</tt>  nächster/vorheriger Titel\n"
                "<tt>Shift+→ / Shift+←</tt>  ±10 s\n<tt>Strg+.</tt>  Stopp\n<tt>Strg+F</tt>  Suchen\n"
                "<tt>Strg+O</tt>  Ort hinzufügen\n<tt>Strg+Shift+O</tt>  Dateien öffnen\n<tt>Strg+R</tt>  neu einlesen\n"
                "<tt>Strg+D</tt>  Audio-CD\n<tt>Strg+,</tt>  Einstellungen\n<tt>Strg+Q</tt>  Beenden\n\n"
                "Display anklicken: vergangene Zeit ↔ Restzeit · Disc im Deck drehen: spulen · "
                "Medientasten und GNOME-Mediensteuerung über MPRIS")
        lab = Gtk.Label(xalign=0)
        lab.set_markup(text)
        self._alert("Tastenkürzel", "", lab, (("cancel", "Schließen"),))

    # ================================================================ Hilfen
    def _open_folder(self, path):
        try:
            Gtk.FileLauncher.new(Gio.File.new_for_path(path)).open_containing_folder(self, None, None)
        except (AttributeError, TypeError):
            self._launch(["xdg-open", os.path.dirname(path)])

    def _launch(self, argv):
        try:
            Gio.Subprocess.new(argv, Gio.SubprocessFlags.NONE)
        except GLib.Error as ex:
            self.toast("Konnte nicht starten: %s" % ex.message)

    def screenshot(self, path):
        """Fenster als PNG speichern (für den Selbsttest)."""
        w, h = self.get_width(), self.get_height()
        paintable = Gtk.WidgetPaintable.new(self)
        snap = Gtk.Snapshot()
        paintable.snapshot(snap, w, h)
        node = snap.to_node()
        if node is None:
            return False
        renderer = self.get_renderer()
        tex = renderer.render_texture(node, None)
        tex.save_to_png(path)
        print("Screenshot", path, w, h, flush=True)
        return True
