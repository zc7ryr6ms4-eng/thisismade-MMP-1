"""Tests ohne GTK/GStreamer: python3 -m unittest tests.test_unit"""
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

from mmp1 import util  # noqa: E402
from mmp1.musicbrainz import credit_name, parse_releases  # noqa: E402
from mmp1.coverart import best_match, deezer_query, parse_deezer  # noqa: E402

MB = {
    "id": "disc1",
    "releases": [{
        "id": "rel-1", "title": "Discovery", "date": "2001-03-12", "country": "FR",
        "artist-credit": [{"name": "Daft Punk", "joinphrase": ""}],
        "genres": [{"name": "house", "count": 3}, {"name": "electronic", "count": 7}],
        "cover-art-archive": {"front": True},
        "media": [
            {"position": 1, "format": "CD", "discs": [{"id": "other"}], "tracks": [
                {"id": "x", "position": 1, "title": "Falsch", "length": 1000, "recording": {"id": "r0"}}]},
            {"position": 2, "format": "CD", "discs": [{"id": "disc1"}], "tracks": [
                {"id": "t1", "position": 1, "title": "One More Time", "length": 320000,
                 "recording": {"id": "r1", "title": "One More Time"}},
                {"id": "t2", "position": 2, "title": "Aerodynamic",
                 "artist-credit": [{"name": "Daft Punk", "joinphrase": " feat. "}, {"name": "Gast"}],
                 "recording": {"id": "r2", "length": 212000}}]},
        ],
    }],
}


class Util(unittest.TestCase):
    def test_safe_name(self):
        self.assertEqual(util.safe_name('AC/DC: "Back"?'), "AC_DC_ _Back__")
        self.assertEqual(util.safe_name("  ..  "), "Unbekannt")
        self.assertEqual(util.safe_name("Ende."), "Ende")

    def test_rip_target(self):
        p = util.rip_target("/m", "Daft Punk", "Discovery", 1, 1, 3, "Digital Love", "flac")
        self.assertEqual(p, "/m/Daft Punk/Discovery/03 Digital Love.flac")
        p = util.rip_target("/m", "", "", 2, 2, 1, "", "mp3")
        self.assertEqual(p, "/m/Unbekannter Interpret/Unbekanntes Album/2-01 Titel 1.mp3")

    def test_sortkey(self):
        names = ["The Beatles", "abba", "Ärzte", "Die Toten Hosen", "10cc", "2Pac"]
        self.assertEqual(sorted(names, key=util.sortkey),
                         ["2Pac", "10cc", "abba", "Ärzte", "The Beatles", "Die Toten Hosen"])

    def test_audio_ext(self):
        for e in ("a.flac", "b.MP3", "c.dsf", "d.wv", "e.ape", "f.m4a", "g.opus", "h.wma", "i.aiff", "j.mka"):
            self.assertTrue(util.is_audio(e), e)
        self.assertFalse(util.is_audio("cover.jpg"))

    def test_fmt(self):
        self.assertEqual(util.fmt_time(65e9), "1:05")
        self.assertEqual(util.fmt_time(3725, ns=False), "1:02:05")
        self.assertEqual(util.fmt_total(3900), "1 Std. 5 Min.")

    def test_m3u(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "x.m3u8")
            util.write_m3u(p, [("a.flac", "A", 10), ("/abs/b.mp3", "B", 20)])
            self.assertEqual(util.parse_m3u(p), [os.path.join(d, "a.flac"), "/abs/b.mp3"])
            pls = os.path.join(d, "y.pls")
            with open(pls, "w") as f:
                f.write("[playlist]\nFile1=c.ogg\nTitle1=C\nFile2=http://radio/x\n")
            self.assertEqual(util.parse_m3u(pls), [os.path.join(d, "c.ogg"), "http://radio/x"])

    def test_folder_cover(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertIsNone(util.find_folder_cover(d))
            open(os.path.join(d, "scan.png"), "w").close()
            open(os.path.join(d, "Folder.jpg"), "w").close()
            self.assertEqual(os.path.basename(util.find_folder_cover(d)), "Folder.jpg")

    def test_discid_full(self):
        # 2 Titel, Leadout 30000, Starts 150 und 15000 (wie libdiscid: 100 Werte à 8 Hex-Zeichen)
        vals = [30000, 150, 15000] + [0] * 97
        full = "0102" + "".join("%08X" % v for v in vals)
        self.assertEqual(util.parse_discid_full(full), "1 2 30000 150 15000")
        self.assertIsNone(util.parse_discid_full("zz"))
        self.assertIsNone(util.parse_discid_full(None))


class MusicBrainz(unittest.TestCase):
    def test_credit(self):
        self.assertEqual(credit_name([{"name": "A", "joinphrase": " & "}, {"name": "B"}]), "A & B")

    def test_parse(self):
        rel = parse_releases(MB, "disc1")
        self.assertEqual(len(rel), 1)
        r = rel[0]
        self.assertEqual((r["title"], r["artist"], r["year"], r["disc"], r["discs"]),
                         ("Discovery", "Daft Punk", "2001", 2, 2))
        self.assertEqual(r["genre"], "Electronic")
        self.assertEqual([t["title"] for t in r["tracks"]], ["One More Time", "Aerodynamic"])
        self.assertEqual(r["tracks"][1]["artist"], "Daft Punk feat. Gast")
        self.assertEqual(r["tracks"][1]["length_ms"], 212000)
        self.assertEqual(r["tracks"][0]["mb_recording"], "r1")

    def test_parse_fuzzy(self):
        rel = parse_releases(MB, None)
        self.assertEqual(rel[0]["tracks"][0]["title"], "Falsch")


class Covers(unittest.TestCase):
    def test_best_match(self):
        c = [{"title": "Discovery (Remastered)", "artist": "Daft Punk"},
             {"title": "Homework", "artist": "Daft Punk"}]
        self.assertIs(best_match(c, "Daft Punk", "Discovery"), c[0])
        self.assertIsNone(best_match(c, "Daft Punk", "Random Access Memories"))
        self.assertIsNone(best_match(c, "Anderer", "Homework"))

    def test_deezer(self):
        self.assertEqual(deezer_query("Daft Punk", "Discovery"), 'artist:"Daft Punk" album:"Discovery"')
        self.assertEqual(deezer_query("Unbekannter Interpret", 'Say "Hi"'), 'album:"Say  Hi"')
        data = {"data": [
            {"title": "Discovery", "md5_image": "abc", "artist": {"name": "Daft Punk"},
             "cover_medium": "https://x/250.jpg", "cover_big": "https://x/500.jpg", "cover_xl": "https://x/1000.jpg"},
            {"title": "Ohne Bild", "md5_image": "", "artist": {"name": "X"}, "cover_xl": "https://x/leer.jpg"}]}
        c = parse_deezer(data)
        self.assertEqual(len(c), 1)
        self.assertEqual((c[0]["source"], c[0]["url"], c[0]["fallback"], c[0]["thumb"]),
                         ("Deezer", "https://x/1000.jpg", "https://x/500.jpg", "https://x/250.jpg"))
        self.assertIs(best_match(c, "Daft Punk", "Discovery"), c[0])
        self.assertEqual(parse_deezer({"error": {"type": "Exception", "code": 4}}), [])


if __name__ == "__main__":
    unittest.main()
