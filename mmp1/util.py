"""Hilfsfunktionen ohne GTK/GStreamer (lassen sich ohne Oberfläche testen)."""
import os
import re
import unicodedata
from urllib.parse import quote, unquote, urlparse

APP_ID = "io.github.thisismade.mmp1"
APP_NAME = "thisismade MMP-1"
APP_UA = "thisismade-MMP-1"
APP_SLUG = "mmp-1"
VERSION = "1.0.2"
HOMEPAGE = "https://github.com/zc7ryr6ms4-eng/thisismade-MMP-1"

# Alles, was GStreamer (mit plugins-good/bad/ugly und libav) abspielen kann.
AUDIO_EXT = {
    ".mp3", ".mp2", ".mp1", ".mpga", ".flac", ".ogg", ".oga", ".opus", ".spx", ".wav", ".wave",
    ".w64", ".rf64", ".bwf", ".aif", ".aiff", ".aifc", ".caf", ".au", ".snd", ".m4a", ".m4b",
    ".m4p", ".mp4", ".3gp", ".aac", ".adts", ".alac", ".wma", ".asf", ".ape", ".wv", ".mka",
    ".webm", ".weba", ".mpc", ".mp+", ".tta", ".ac3", ".eac3", ".ec3", ".dts", ".dtshd", ".mlp",
    ".thd", ".dsf", ".dff", ".amr", ".awb", ".ra", ".rm", ".shn", ".tak", ".ofr", ".ofs",
    ".voc", ".gsm", ".mid", ".midi", ".kar", ".mod", ".xm", ".s3m", ".it", ".669", ".mtm",
    ".sid", ".nsf", ".spc", ".vgm", ".gym", ".vqf", ".aa3", ".oma", ".at3", ".qcp", ".xa",
}
PLAYLIST_EXT = {".m3u", ".m3u8", ".pls"}
COVER_NAMES = ("cover", "folder", "front", "album", "albumart", "albumartsmall", "artwork")
IMAGE_EXT = (".jpg", ".jpeg", ".png", ".webp")


def natkey(s):
    return [int(t) if t.isdigit() else t for t in re.split(r"(\d+)", (s or "").casefold())]


def sortkey(s):
    """Sortierschlüssel wie in Musik-Apps üblich: ohne „The“/„Die“ usw., ohne Akzente."""
    s = (s or "").strip()
    low = s.casefold()
    for art in ("the ", "die ", "der ", "das ", "a ", "an "):
        if low.startswith(art) and len(low) > len(art):
            s = s[len(art):]
            break
    s = unicodedata.normalize("NFKD", s)
    s = "".join(c for c in s if not unicodedata.combining(c))
    return natkey(s)


def is_audio(path):
    return os.path.splitext(path)[1].lower() in AUDIO_EXT


def path_to_uri(path):
    return "file://" + quote(os.path.abspath(path))


def uri_to_path(uri):
    if uri and uri.startswith("file://"):
        return unquote(urlparse(uri).path)
    return None


def fmt_time(ns_or_s, ns=True):
    s = int((ns_or_s / 1e9) if ns else ns_or_s)
    if s < 0:
        s = 0
    h, rest = divmod(s, 3600)
    m, sec = divmod(rest, 60)
    return "%d:%02d:%02d" % (h, m, sec) if h else "%d:%02d" % (m, sec)


def fmt_total(seconds):
    m = int(seconds // 60)
    if m >= 60:
        return "%d Std. %d Min." % (m // 60, m % 60)
    return "%d Min." % m


_BAD = re.compile(r'[\\/:*?"<>|\x00-\x1f]')


def safe_name(s, fallback="Unbekannt", maxlen=120):
    """Datei-/Ordnername ohne Zeichen, die auf Linux, USB-Sticks (FAT/exFAT) oder NAS Probleme machen."""
    s = _BAD.sub("_", (s or "").strip())
    s = re.sub(r"\s+", " ", s).strip(" .")
    if not s:
        s = fallback
    return s[:maxlen].rstrip(" .") or fallback


def rip_target(base, albumartist, album, disc, discs, track, title, ext):
    """Zielpfad eines CD-Titels: <Musik>/<Interpret>/<Album>/[CD-]NN Titel.ext"""
    folder = os.path.join(base, safe_name(albumartist, "Unbekannter Interpret"),
                          safe_name(album, "Unbekanntes Album"))
    num = ("%d-%02d" % (disc, track)) if discs and discs > 1 else "%02d" % track
    return os.path.join(folder, "%s %s.%s" % (num, safe_name(title, "Titel %d" % track), ext))


def parse_m3u(path):
    """Liefert Pfade/URIs aus .m3u/.m3u8/.pls (relativ zum Playlist-Ordner)."""
    out = []
    base = os.path.dirname(os.path.abspath(path))
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            lines = f.read().splitlines()
    except OSError:
        return out
    pls = path.lower().endswith(".pls")
    for line in lines:
        line = line.strip().lstrip("﻿")
        if pls:
            m = re.match(r"File\d+=(.*)", line, re.I)
            if not m:
                continue
            line = m.group(1).strip()
        if not line or line.startswith("#"):
            continue
        if re.match(r"^[a-z][a-z0-9+.-]*://", line, re.I):
            out.append(line)
        else:
            p = line if os.path.isabs(line) else os.path.join(base, line)
            out.append(os.path.normpath(p))
    return out


def write_m3u(path, entries):
    """entries: [(pfad, titel, sekunden)]"""
    with open(path, "w", encoding="utf-8") as f:
        f.write("#EXTM3U\n")
        for p, title, secs in entries:
            f.write("#EXTINF:%d,%s\n%s\n" % (int(secs or -1), (title or "").replace("\n", " "), p))


def find_folder_cover(folder):
    try:
        names = os.listdir(folder)
    except OSError:
        return None
    best = None
    for n in sorted(names):
        stem, ext = os.path.splitext(n.lower())
        if ext not in IMAGE_EXT:
            continue
        if stem in COVER_NAMES:
            return os.path.join(folder, n)
        if best is None:
            best = os.path.join(folder, n)
    return best


def parse_discid_full(full):
    """GStreamer-Tag 'musicbrainz-discid-full' → MusicBrainz-TOC 'erste letzte leadout off1 …'.

    Das Tag enthält (wie libdiscid) 2+2 Hex-Zeichen für ersten/letzten Titel und
    100 × 8 Hex-Zeichen (Leadout, danach die Startsektoren der Titel 1–99).
    """
    if not full:
        return None
    h = re.sub(r"[^0-9A-Fa-f]", "", full)
    if len(h) < 4 + 16:
        return None
    try:
        first = int(h[0:2], 16)
        last = int(h[2:4], 16)
        vals = [int(h[4 + i * 8:12 + i * 8], 16) for i in range((len(h) - 4) // 8)]
    except ValueError:
        return None
    if not (1 <= first <= last <= 99) or len(vals) < last + 1:
        return None
    leadout = vals[0]
    offs = vals[first:last + 1]
    if not leadout or any(o <= 0 for o in offs):
        return None
    return " ".join(str(x) for x in [first, last, leadout] + offs)


def xdg_music_dir():
    try:
        import subprocess
        p = subprocess.run(["xdg-user-dir", "MUSIC"], capture_output=True, text=True, timeout=3)
        d = p.stdout.strip()
        if d and d != os.path.expanduser("~") and os.path.isdir(d):
            return d
    except (OSError, ValueError, Exception):  # noqa: BLE001
        pass
    for name in ("Musik", "Music"):
        d = os.path.expanduser("~/" + name)
        if os.path.isdir(d):
            return d
    return os.path.expanduser("~/Musik")
