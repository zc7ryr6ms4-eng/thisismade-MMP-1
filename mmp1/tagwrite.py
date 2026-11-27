"""Tags und Cover nach dem CD-Import mit mutagen schreiben – einheitlich für alle Formate.

GStreamer-Encoder übernehmen gesetzte Tags je nach Element und Version unterschiedlich;
mutagen schreibt sie zuverlässig in FLAC, Ogg Vorbis, Opus, MP3, M4A (ALAC/AAC), WavPack,
WAV und AIFF.
"""
import base64
import os


def _mime(data):
    return "image/png" if data[:8] == b"\x89PNG\r\n\x1a\n" else "image/jpeg"


def _picture(cover):
    from mutagen.flac import Picture
    pic = Picture()
    pic.type = 3                      # Frontcover
    pic.mime = _mime(cover)
    pic.desc = "Cover"
    pic.data = cover
    return pic


def _common(meta, t):
    total = int(meta.get("track_count") or 0)
    discs = int(meta.get("discs") or 1)
    return {
        "title": t.get("title") or "",
        "artist": t.get("artist") or meta.get("artist") or "",
        "album": meta.get("album") or "",
        "albumartist": meta.get("artist") or "",
        "genre": meta.get("genre") or "",
        "date": str(meta.get("year") or ""),
        "track": int(t["number"]),
        "total": total,
        "disc": int(meta.get("disc") or 1) if discs > 1 else 0,
        "discs": discs if discs > 1 else 0,
        "mb_album": meta.get("mb_release") or "",
        "mb_track": t.get("mb_recording") or "",
    }


def _vorbis(f, c, cover, flac=False):
    m = {"title": c["title"], "artist": c["artist"], "album": c["album"], "albumartist": c["albumartist"],
         "genre": c["genre"], "date": c["date"], "tracknumber": str(c["track"]),
         "musicbrainz_albumid": c["mb_album"], "musicbrainz_trackid": c["mb_track"]}
    if c["total"]:
        m["tracktotal"] = m["totaltracks"] = str(c["total"])
    if c["disc"]:
        m["discnumber"] = str(c["disc"])
        m["disctotal"] = m["totaldiscs"] = str(c["discs"])
    if f.tags is None:
        f.add_tags()
    for k, v in m.items():
        if v:
            f[k] = [v]
    if cover:
        if flac:
            f.clear_pictures()
            f.add_picture(_picture(cover))
        else:
            f["metadata_block_picture"] = [base64.b64encode(_picture(cover).write()).decode("ascii")]
    f.save()


def _id3(f, c, cover):
    from mutagen import id3
    if f.tags is None:
        f.add_tags()
    tg = f.tags
    enc = 3
    for frame, val in ((id3.TIT2, c["title"]), (id3.TPE1, c["artist"]), (id3.TALB, c["album"]),
                       (id3.TPE2, c["albumartist"]), (id3.TCON, c["genre"]), (id3.TDRC, c["date"])):
        if val:
            tg.add(frame(encoding=enc, text=[val]))
    tg.add(id3.TRCK(encoding=enc, text=["%d/%d" % (c["track"], c["total"]) if c["total"] else str(c["track"])]))
    if c["disc"]:
        tg.add(id3.TPOS(encoding=enc, text=["%d/%d" % (c["disc"], c["discs"])]))
    if c["mb_album"]:
        tg.add(id3.TXXX(encoding=enc, desc="MusicBrainz Album Id", text=[c["mb_album"]]))
    if c["mb_track"]:
        tg.add(id3.UFID(owner="http://musicbrainz.org", data=c["mb_track"].encode()))
    if cover:
        tg.delall("APIC")
        tg.add(id3.APIC(encoding=enc, mime=_mime(cover), type=3, desc="Cover", data=cover))
    f.save()


def _mp4(f, c, cover):
    from mutagen.mp4 import MP4Cover
    if f.tags is None:
        f.add_tags()
    for k, v in (("\xa9nam", c["title"]), ("\xa9ART", c["artist"]), ("\xa9alb", c["album"]),
                 ("aART", c["albumartist"]), ("\xa9gen", c["genre"]), ("\xa9day", c["date"])):
        if v:
            f[k] = [v]
    f["trkn"] = [(c["track"], c["total"])]
    if c["disc"]:
        f["disk"] = [(c["disc"], c["discs"])]
    if cover:
        fmt = MP4Cover.FORMAT_PNG if _mime(cover) == "image/png" else MP4Cover.FORMAT_JPEG
        f["covr"] = [MP4Cover(cover, imageformat=fmt)]
    f.save()


def _ape(f, c, cover):
    from mutagen.apev2 import APEValue, BINARY
    if f.tags is None:
        f.add_tags()
    for k, v in (("Title", c["title"]), ("Artist", c["artist"]), ("Album", c["album"]),
                 ("Album Artist", c["albumartist"]), ("Genre", c["genre"]), ("Year", c["date"])):
        if v:
            f[k] = v
    f["Track"] = "%d/%d" % (c["track"], c["total"]) if c["total"] else str(c["track"])
    if c["disc"]:
        f["Disc"] = "%d/%d" % (c["disc"], c["discs"])
    if cover:
        name = b"cover.png" if _mime(cover) == "image/png" else b"cover.jpg"
        f["Cover Art (Front)"] = APEValue(name + b"\x00" + cover, BINARY)
    f.save()


def write_tags(path, meta, track, cover=None, ext=None):
    """Schreibt Tags/Cover in eine fertige Datei. Liefert None oder eine Fehlermeldung."""
    try:
        import mutagen  # noqa: F401
    except ImportError:
        return "mutagen fehlt"
    ext = (ext or os.path.splitext(path)[1][1:]).lower()
    c = _common(meta, track)
    try:
        if ext == "flac":
            from mutagen.flac import FLAC
            _vorbis(FLAC(path), c, cover, flac=True)
        elif ext == "ogg":
            from mutagen.oggvorbis import OggVorbis
            _vorbis(OggVorbis(path), c, cover)
        elif ext == "opus":
            from mutagen.oggopus import OggOpus
            _vorbis(OggOpus(path), c, cover)
        elif ext == "mp3":
            from mutagen.mp3 import MP3
            _id3(MP3(path), c, cover)
        elif ext in ("aif", "aiff"):
            from mutagen.aiff import AIFF
            _id3(AIFF(path), c, cover)
        elif ext == "wav":
            from mutagen.wave import WAVE
            _id3(WAVE(path), c, cover)
        elif ext in ("m4a", "mp4"):
            from mutagen.mp4 import MP4
            _mp4(MP4(path), c, cover)
        elif ext == "wv":
            from mutagen.wavpack import WavPack
            _ape(WavPack(path), c, cover)
        else:
            return "Format %s: keine Tags" % ext
    except Exception as ex:  # noqa: BLE001 – Tags dürfen den Import nicht abbrechen
        return "Tags (%s): %s" % (ext, ex)
    return None
