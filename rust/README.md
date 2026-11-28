# thisismade MMP-1 – Rust-Fassung (`mmp-1r`)

Dasselbe Programm wie die Python-Fassung im Hauptordner, geschrieben in Rust mit
gtk4-rs, libadwaita-rs, gstreamer-rs und lofty. Aussehen und Funktionen sind gleich:
Mediathek mit bis zu 40 Orten, CDP-2-Display, bit-perfect-Wiedergabe aller GStreamer-Formate,
Album-Artwork mit Cover-Suche im Internet und Import von Audio-CDs.

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
     gstreamer1.0-plugins-{base,good,bad,ugly} gstreamer1.0-libav
cargo build --release        # Programm: target/release/mmp-1r
cargo test                   # Unit-Tests
bash build-deb.sh            # .deb nach dist/
snapcraft                    # Snap
```

Module: `ui.rs` Oberfläche · `app.rs` Steuerung · `engine.rs` Wiedergabe (aus dem CDP-2r) · `lcd.rs` Display & Disc ·
`library.rs` Mediathek · `ripper.rs` CD-Import · `net.rs` MusicBrainz/Cover · `mpris.rs` GNOME-Mediensteuerung.
