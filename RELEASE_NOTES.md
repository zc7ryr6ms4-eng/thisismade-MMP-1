## MMP-1 1.0.0

Erste Version des Musik-Mediathek-Players: CDP-2-Display trifft Mediathek.

**Installieren**
- **.deb (Ubuntu 24.04 / 26.04 / 26.10):** `mmp-1_*_all.deb` doppelt anklicken oder `sudo apt install ./mmp-1_*_all.deb`
- **Snap:** `sudo snap install --dangerous ./mmp-1_*_amd64.snap`, dann `sudo snap connect mmp-1:optical-drive` und `sudo snap connect mmp-1:removable-media`
- **Ein Befehl:** `wget -qO- https://raw.githubusercontent.com/zc7ryr6ms4-eng/thisismade-MMP-1/main/install.sh | bash`

**Neu**
- Mediathek mit Alben, Künstlern, Titeln, Genres, Playlists und Suche; bis zu 40 Musikordner
- Bit-perfect-Wiedergabe aller GStreamer-Formate; Display zeigt Interpret, Dateityp und Auflösung
- Album-Artwork, automatische Cover-Suche im Internet, Speichern als cover.jpg im Album-Ordner
- Audio-CDs abspielen und importieren (cdparanoia, MusicBrainz, Cover Art Archive)
- Deck im CDP-2-Stil mit drehender Disc, Memory-Cues, Shuttle und Tempo/Key Lock
