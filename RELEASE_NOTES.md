## thisismade MMP-1 1.0.3

**Neu in 1.0.3:** Versionsnummer oben in der Kopfzeile hinter „MMP-1“. Die Rust-Fassung heißt jetzt **thisismade MMP-1 RUST** (Kopfzeile, GNOME-Übersicht, Über-Dialog, Mediensteuerung).

**Neu in 1.0.2:** Cover-Suche zusätzlich bei **Deezer** (Python- und Rust-Fassung). Treffer erscheinen im Dialog „Cover suchen …“ und werden bei der automatischen Suche eingesetzt, wenn Album und Interpret eindeutig passen.

Neuer Name: **thisismade MMP-1** (Python- und Rust-Fassung). Neu ist die Rust-Fassung (`mmp-1r`) mit gleichem Aussehen und gleichen Funktionen.

**Installieren**
| Datei | Fassung | Installation |
|---|---|---|
| `mmp-1_1.0.3_all.deb` | Python | `sudo apt install ./mmp-1_1.0.3_all.deb` |
| `mmp-1_1.0.3_amd64.snap` | Python | `sudo snap install --dangerous ./mmp-1_1.0.3_amd64.snap` |
| `mmp-1r_1.0.3_amd64.deb` | Rust | `sudo apt install ./mmp-1r_1.0.3_amd64.deb` |
| `mmp-1r_1.0.3_amd64.snap` | Rust | `sudo snap install --dangerous ./mmp-1r_1.0.3_amd64.snap` |

Beim Snap danach einmal: `sudo snap connect mmp-1:optical-drive` (bzw. `mmp-1r:optical-drive`) und `…:removable-media`.
Läuft auf Ubuntu 24.04 LTS, 26.04 LTS und 26.10 (GNOME 46–51).

**Funktionen**
- Mediathek mit Alben, Künstlern, Titeln, Genres, Playlists und Suche; bis zu 40 Musikordner
- Bit-perfect-Wiedergabe aller GStreamer-Formate; Display zeigt Interpret, Dateityp und Auflösung
- Album-Artwork, automatische Cover-Suche im Internet (MusicBrainz, iTunes, Deezer), Speichern als cover.jpg im Album-Ordner
- Audio-CDs abspielen und importieren (cdparanoia, MusicBrainz, Cover Art Archive)
- Deck im CDP-2-Stil mit drehender Disc, Memory-Cues, Shuttle und Tempo/Key Lock
