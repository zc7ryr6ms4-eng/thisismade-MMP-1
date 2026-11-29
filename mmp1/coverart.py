"""Album-Cover im Internet suchen (MusicBrainz + Cover Art Archive, ersatzweise iTunes und Deezer).

Nur Standardbibliothek – läuft in einem Arbeits-Thread.
"""
import json
import re
import time
import urllib.error
import urllib.parse
import urllib.request

from .musicbrainz import API, CAA, UA

_last_mb = [0.0]


def _get(url, binary=False, timeout=15):
    if "musicbrainz.org" in url:              # MusicBrainz erlaubt 1 Anfrage pro Sekunde
        wait = 1.05 - (time.monotonic() - _last_mb[0])
        if wait > 0:
            time.sleep(wait)
        _last_mb[0] = time.monotonic()
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        data = r.read()
    return data if binary else json.loads(data.decode("utf-8"))


def _clean(s):
    s = re.sub(r"[\(\[][^)\]]*(remaster|deluxe|edition|bonus|version|mono|stereo)[^)\]]*[\)\]]",
               "", s or "", flags=re.I)
    return re.sub(r"\s+", " ", s).strip()


def _lucene(s):
    return re.sub(r'([+\-&|!(){}\[\]^"~*?:\\/])', r"\\\1", s)


def search(artist, album, limit=8):
    """Kandidaten [{"source","title","artist","year","thumb","url"}] – thumb/url sind Bild-URLs."""
    out = []
    artist, album = (artist or "").strip(), _clean(album)
    if not album or album.lower().startswith("unbekannt"):
        return out
    # 1) MusicBrainz → Cover Art Archive
    try:
        q = 'release:"%s"' % _lucene(album)
        if artist and not artist.lower().startswith("unbekannt"):
            q += ' AND artist:"%s"' % _lucene(artist)
        data = _get(API + "/release/?" + urllib.parse.urlencode({"query": q, "limit": 15, "fmt": "json"}))
        seen = set()
        for rel in data.get("releases") or []:
            if int(rel.get("score") or 0) < 70:
                continue
            rg = (rel.get("release-group") or {}).get("id")
            key = rg or rel.get("id")
            if key in seen:
                continue
            seen.add(key)
            ac = "".join((c.get("name") or "") + (c.get("joinphrase") or "")
                         for c in rel.get("artist-credit") or [])
            base = CAA + ("/release-group/" + rg if rg else "/release/" + rel["id"])
            out.append({"source": "MusicBrainz", "title": rel.get("title", ""), "artist": ac,
                        "year": (rel.get("date") or "")[:4], "thumb": base + "/front-250",
                        "url": base + "/front-1200", "fallback": base + "/front"})
            if len(out) >= limit:
                break
    except (urllib.error.URLError, OSError, ValueError):
        pass
    # 2) iTunes Search API (große Auswahl, auch bei fehlenden MusicBrainz-Covern)
    try:
        term = ("%s %s" % (artist if not artist.lower().startswith("unbekannt") else "", album)).strip()
        data = _get("https://itunes.apple.com/search?" + urllib.parse.urlencode(
            {"term": term, "entity": "album", "limit": limit, "media": "music"}))
        for r in data.get("results") or []:
            art = r.get("artworkUrl100") or ""
            if not art:
                continue
            out.append({"source": "iTunes", "title": r.get("collectionName", ""),
                        "artist": r.get("artistName", ""),
                        "year": (r.get("releaseDate") or "")[:4],
                        "thumb": art.replace("100x100bb", "300x300bb"),
                        "url": art.replace("100x100bb", "1200x1200bb"),
                        "fallback": art.replace("100x100bb", "600x600bb")})
    except (urllib.error.URLError, OSError, ValueError):
        pass
    # 3) Deezer (frei, ohne Schlüssel; Cover bis 1000×1000)
    try:
        out += _deezer(artist, album, limit)
    except (urllib.error.URLError, OSError, ValueError):
        pass
    return out


def deezer_query(artist, album):
    """Erweiterte Deezer-Suche: album:"…" artist:"…" (Anführungszeichen entfernt)."""
    q = 'album:"%s"' % album.replace('"', " ").strip()
    if artist and not artist.lower().startswith("unbekannt"):
        q = 'artist:"%s" ' % artist.replace('"', " ").strip() + q
    return q


def parse_deezer(data, limit=8):
    """Antwort von api.deezer.com/search/album → Kandidaten (ohne Platzhalter-Cover)."""
    out = []
    if not isinstance(data, dict) or data.get("error"):
        return out
    for r in data.get("data") or []:
        xl, big = r.get("cover_xl") or "", r.get("cover_big") or ""
        if not r.get("md5_image") or not (xl or big):
            continue                                    # Deezer liefert sonst ein leeres Platzhalterbild
        out.append({"source": "Deezer", "title": r.get("title", ""),
                    "artist": (r.get("artist") or {}).get("name", ""), "year": "",
                    "thumb": r.get("cover_medium") or big or xl,
                    "url": xl or big, "fallback": big or xl})
        if len(out) >= limit:
            break
    return out


def _deezer(artist, album, limit):
    url = "https://api.deezer.com/search/album?" + urllib.parse.urlencode(
        {"q": deezer_query(artist, album), "limit": limit})
    res = parse_deezer(_get(url), limit)
    if not res and artist and not artist.lower().startswith("unbekannt"):
        # erweiterte Suche zu streng (z. B. „feat.“, Schreibweise) → freie Suche
        url = "https://api.deezer.com/search/album?" + urllib.parse.urlencode(
            {"q": "%s %s" % (artist, album), "limit": limit})
        res = parse_deezer(_get(url), limit)
    return res


def _norm(s):
    return re.sub(r"[^0-9a-z]+", "", _clean(s).casefold())


def best_match(cands, artist, album):
    """Bester Treffer für das automatische Einsetzen – nur bei eindeutigem Titel."""
    want_album, want_artist = _norm(album), _norm(artist)
    for c in cands:
        have = _norm(c["artist"])
        if _norm(c["title"]) == want_album and (not want_artist or (have and (want_artist in have
                                                                             or have in want_artist))):
            return c
    return None


def download(cand):
    for key in ("url", "fallback"):
        u = cand.get(key)
        if not u:
            continue
        try:
            data = _get(u, binary=True, timeout=25)
        except (urllib.error.URLError, OSError, ValueError):
            continue
        if data and len(data) > 1024 and (data[:3] == b"\xff\xd8\xff" or data[:8] == b"\x89PNG\r\n\x1a\n"):
            return data
    return None


def download_thumb(url):
    try:
        data = _get(url, binary=True, timeout=15)
        return data if data and len(data) > 256 else None
    except (urllib.error.URLError, OSError, ValueError):
        return None


def find_and_fetch(artist, album):
    """Automatisch: sucht, nimmt nur einen sicheren Treffer, liefert Bildbytes oder None."""
    c = best_match(search(artist, album, limit=5), artist, album)
    return download(c) if c else None
