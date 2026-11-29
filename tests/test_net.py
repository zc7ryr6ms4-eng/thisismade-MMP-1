"""Netz-Test (nur in CI): echte Abfragen bei MusicBrainz, Cover Art Archive, iTunes und Deezer."""
import json
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
from mmp1 import coverart, musicbrainz  # noqa: E402

res = {}
c = coverart.search("Daft Punk", "Discovery")
res["cover_candidates"] = len(c)
res["sources"] = sorted({x["source"] for x in c})
dz = [x for x in c if x["source"] == "Deezer"]
res["deezer_candidates"] = len(dz)
dzm = coverart.best_match(dz, "Daft Punk", "Discovery")
res["deezer_bytes"] = len((coverart.download(dzm) if dzm else None) or b"")
m = coverart.best_match(c, "Daft Punk", "Discovery")
res["best"] = m and {k: m[k] for k in ("source", "title", "artist")}
data = coverart.download(m) if m else None
res["cover_bytes"] = len(data or b"")
rels, err = musicbrainz.lookup("I5l9cCSFccLKFEKS.7wqSZAorPU-")
res["discid_releases"] = [(r["artist"], r["title"], len(r["tracks"])) for r in rels][:3]
res["discid_err"] = err
print(json.dumps(res, ensure_ascii=False, indent=1))
ok = (res["cover_candidates"] > 0 and res["cover_bytes"] > 10000 and bool(rels)
      and res["deezer_bytes"] > 10000)
print("NETTEST", "OK" if ok else "FAILED")
sys.exit(0 if ok else 1)
