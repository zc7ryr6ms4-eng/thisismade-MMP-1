# thisismade MMP-1

**Musik Mediathek Player – all deine Musik an einem Platz.**

MMP-1 kombiniert die Gerätefront des [thisismade CDP-2](https://github.com/zc7ryr6ms4-eng/thisismade-CDP-2)
(rotes 7-Segment-Display mit Pegel, drehende Disc, weiße Tasten, orange Play-Taste) mit einer Mediathek
(Seitenleiste, Album-Raster mit Covern, Albumansicht, Titelliste).
Für **Ubuntu 26.10 / GNOME 51**, läuft auch auf Ubuntu 26.04 LTS und 24.04 LTS.

![MMP-1](data/screenshot.png)

## Installieren

Unter [**Releases**](../../releases/latest) liegen die fertigen Pakete:

| Paket | So installierst du es |
|---|---|
| `mmp-1_*_all.deb` | doppelt anklicken (App-Zentrum) oder `sudo apt install ./mmp-1_*_all.deb` |
| `mmp-1_*_amd64.snap` | `sudo snap install --dangerous ./mmp-1_*_amd64.snap` – danach einmal: `sudo snap connect mmp-1:optical-drive` und `sudo snap connect mmp-1:removable-media` |

Oder mit einem Befehl (lädt das neueste .deb und installiert alle Abhängigkeiten):

```bash
wget -qO- https://raw.githubusercontent.com/zc7ryr6ms4-eng/thisismade-MMP-1/main/install.sh | bash
```

Start: **thisismade MMP-1** in der GNOME-Übersicht, oder `mmp-1` im Terminal.

## Rust-Fassung (mmp-1r)

Im Ordner [`rust/`](rust) liegt die Rust-Fassung von **thisismade MMP-1** (Befehl `mmp-1r`), dasselbe Programm in Rust (gtk4-rs, libadwaita-rs, gstreamer-rs, lofty),
mit gleichem Aussehen und gleichen Funktionen, wie beim CDP-2r. Es lässt sich parallel zu MMP-1 installieren:

| Paket | So installierst du es |
|---|---|
| `mmp-1r_*_amd64.deb` | `sudo apt install ./mmp-1r_*_amd64.deb` |
| `mmp-1r_*_amd64.snap` | `sudo snap install --dangerous ./mmp-1r_*_amd64.snap`, dann `sudo snap connect mmp-1r:optical-drive` |

Selbst bauen: `cd rust && cargo build --release` (braucht `libgtk-4-dev libadwaita-1-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev`),
`.deb` mit `bash rust/build-deb.sh`, Snap mit `cd rust && snapcraft`.

## Funktionen

- **Mediathek:** Zuletzt hinzugefügt, Künstler, Alben, Titel, Genres, Lieblingstitel, Meistgespielt, Playlists, Suche
- **Bis zu 40 Orte:** Musikordner auswählen (auch externe Platten/NAS) – jeder Ort einzeln durchsuch- und abspielbar,
  alle zusammen bilden die Mediathek. Ordner einfach ins Fenster ziehen geht auch.
- **Alle Formate**, die GStreamer kennt: MP3, FLAC, ALAC, AAC/M4A, Ogg Vorbis, Opus, WAV, AIFF, WMA, APE,
  WavPack, Musepack, TTA, DSD (DSF/DFF), MKA, AC3/DTS u. v. m. Fehlt ein Codec, bietet GNOME die Installation an.
- **Bit-perfect:** keine Umrechnung, kein Resampling, keine Software-Lautstärke (die Lautstärke regelt PipeWire).
  Das Display zeigt **BIT-PERFECT**, unten **Interpret – Titel** und rechts **Auflösung · Dateityp**
  (z. B. `96 kHz · 24 bit · FLAC`) – wie beim CDP-2.
- **Album-Artwork:** aus der Datei oder dem Ordner (cover.jpg, folder.jpg …). Fehlende Cover sucht MMP-1 automatisch
  im Internet (MusicBrainz/Cover Art Archive, ersatzweise iTunes und Deezer) und legt sie als `cover.jpg` in den Original-Ordner.
  In der Albumansicht: **Cover suchen …** zum Auswählen.
- **Audio-CD:** abspielen und **importieren** mit Fehlerkorrektur (cdparanoia), Titeldaten und Cover von MusicBrainz,
  wählbar FLAC, ALAC, MP3, AAC, Opus, Ogg, WavPack, WAV, AIFF. Ablage: `<Ziel>/<Interpret>/<Album>/NN Titel.ext`.
- **Deck (CDP-2):** drehende Disc mit Cover (drehen = spulen), Memory A/B/C, Shuttle, Tempo 50–150 % mit Key Lock
- **GNOME:** Medientasten, Sperrbildschirm und Mediensteuerung (MPRIS), kein Ruhezustand während der Wiedergabe

## Tastenkürzel

`Leertaste` Play/Pause · `Strg+→/←` Titel · `Shift+→/←` ±10 s · `Strg+F` Suchen · `Strg+O` Ort hinzufügen ·
`Strg+D` Audio-CD · `Strg+R` neu einlesen · `Strg+,` Einstellungen · `F1` Tastenkürzel

## Bit-perfect mit PipeWire

MMP-1 gibt die Samples unverändert aus. Damit PipeWire die Abtastrate jedes Titels übernimmt (statt auf 48 kHz
umzurechnen), einmalig anlegen:

```bash
mkdir -p ~/.config/pipewire/pipewire.conf.d
printf 'context.properties = {\n  default.clock.allowed-rates = [ 44100 48000 88200 96000 176400 192000 ]\n}\n' \
  > ~/.config/pipewire/pipewire.conf.d/10-rates.conf
systemctl --user restart pipewire
```

## Aus dem Quellcode

```bash
sudo apt install python3-gi python3-gi-cairo python3-mutagen gir1.2-gtk-4.0 gir1.2-adw-1 \
     gir1.2-gstreamer-1.0 gir1.2-gst-plugins-base-1.0 gstreamer1.0-plugins-{base,good,bad,ugly} gstreamer1.0-libav
python3 -m mmp1            # starten
python3 -m mmp1 --check    # Codecs und CD-Unterstützung prüfen
bash build-deb.sh          # .deb nach dist/
snapcraft                  # Snap bauen
```

Jeder Push wird auf GitHub Actions auf **Ubuntu 24.04, 26.04 und 26.10** mit echtem GTK4/libadwaita/GStreamer
getestet: Mediathek in 12 Formaten einlesen, jedes Format abspielen, Bit-perfect (96 kHz/24 bit), Tempo,
CD-Import-Kette (FLAC/MP3/Opus/Ogg/WAV mit Tags und Cover), Screenshots; dazu .deb und Snap bauen und installieren.
Ein Tag `v*` veröffentlicht ein Release mit .deb und Snap.

## Projektaufbau

* `mmp1/` – Programm (Python, GTK4, libadwaita, GStreamer)
  * `window.py` Oberfläche · `app.py` Steuerung · `engine.py` Wiedergabe (aus dem CDP-2) · `lcd.py` Display & Disc
  * `library.py` Mediathek · `ripper.py` CD-Import · `tagwrite.py` Tags/Cover · `musicbrainz.py`, `coverart.py` Internet-Daten
* `rust/` – die Rust-Fassung (mmp-1r) (eigenes .deb und eigener Snap)
* `build-deb.sh`, `install.sh`, `snap/snapcraft.yaml` – Pakete
* `tests/` – Tests

Lizenz: BSD 3-Clause (siehe LICENSE)
