"""MusicBrainz- und Cover-Art-Archive-Abfrage für den CD-Import (nur Standardbibliothek)."""
import json
import urllib.error
import urllib.parse
import urllib.request

from .util import APP_NAME, HOMEPAGE, VERSION

API = "https://musicbrainz.org/ws/2"
CAA = "https://coverartarchive.org"
UA = "%s/%s ( %s )" % (APP_NAME, VERSION, HOMEPAGE)


def _get(url, timeout=15, binary=False):
    req = urllib.request.Request(url, headers={"User-Agent": UA,
                                               "Accept": "*/*" if binary else "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        data = r.read()
    return data if binary else json.loads(data.decode("utf-8"))


def credit_name(ac):
    """artist-credit-Liste → „A feat. B“."""
    if not ac:
        return ""
    out = ""
    for c in ac:
        out += (c.get("name") or (c.get("artist") or {}).get("name") or "") + (c.get("joinphrase") or "")
    return out.strip()


def parse_releases(data, discid=None):
    """Antwort von /discid/… → Liste von Alben (dicts) passend zur eingelegten CD."""
    out = []
    for rel in data.get("releases") or []:
        media = rel.get("media") or []
        disc_count = len(media)
        chosen = None
        for m in media:
            if discid and any(d.get("id") == discid for d in (m.get("discs") or [])):
                chosen = m
                break
        if chosen is None:
            # Fuzzy-Treffer (TOC) liefern keine Disc-IDs → ersten Datenträger mit Titeln nehmen
            chosen = next((m for m in media if m.get("tracks")), None)
        if chosen is None:
            continue
        album_artist = credit_name(rel.get("artist-credit"))
        tracks = []
        for t in chosen.get("tracks") or []:
            rec = t.get("recording") or {}
            tracks.append({
                "number": int(t.get("position") or len(tracks) + 1),
                "title": t.get("title") or rec.get("title") or "",
                "artist": credit_name(t.get("artist-credit") or rec.get("artist-credit")) or album_artist,
                "length_ms": t.get("length") or rec.get("length") or 0,
                "mb_track": t.get("id", ""),
                "mb_recording": rec.get("id", ""),
            })
        genres = [g.get("name", "") for g in sorted(rel.get("genres") or [],
                                                     key=lambda g: -int(g.get("count") or 0))]
        date = rel.get("date") or ""
        out.append({
            "mb_release": rel.get("id", ""),
            "title": rel.get("title") or "",
            "artist": album_artist,
            "year": date[:4] if date[:4].isdigit() else "",
            "date": date,
            "country": rel.get("country") or "",
            "disc": int(chosen.get("position") or 1),
            "discs": disc_count or 1,
            "format": chosen.get("format") or "",
            "genre": genres[0].title() if genres and genres[0] else "",
            "tracks": tracks,
            "has_cover": bool((rel.get("cover-art-archive") or {}).get("front")),
        })
    return out


def lookup(discid, toc=None):
    """Sucht die CD bei MusicBrainz. Liefert (alben, fehlermeldung_oder_None)."""
    inc = "artist-credits+recordings+genres"
    urls = []
    if discid:
        q = {"inc": inc, "fmt": "json"}
        if toc:
            q["toc"] = toc
        urls.append(API + "/discid/" + urllib.parse.quote(discid) + "?" + urllib.parse.urlencode(q))
    elif toc:
        urls.append(API + "/discid/-?" + urllib.parse.urlencode({"toc": toc, "inc": inc, "fmt": "json"}))
    err = None
    for url in urls:
        try:
            data = _get(url)
            rel = parse_releases(data, discid)
            if rel:
                return rel, None
            err = "CD bei MusicBrainz nicht gefunden"
        except urllib.error.HTTPError as ex:
            err = "CD bei MusicBrainz nicht gefunden" if ex.code == 404 else "MusicBrainz: HTTP %d" % ex.code
        except (urllib.error.URLError, OSError, ValueError) as ex:
            err = "Keine Verbindung zu MusicBrainz (%s)" % getattr(ex, "reason", ex)
    return [], err or "Keine Disc-ID"


def fetch_cover(mb_release, size=1200):
    """Frontcover vom Cover Art Archive (JPEG-Bytes) oder None."""
    if not mb_release:
        return None
    for suffix in ("/front-%d" % size, "/front-500", "/front"):
        try:
            data = _get(CAA + "/release/" + mb_release + suffix, timeout=20, binary=True)
            if data and len(data) > 512:
                return data
        except (urllib.error.URLError, OSError, ValueError):
            continue
    return None
