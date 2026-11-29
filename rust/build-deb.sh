#!/usr/bin/env bash
# Baut das Debian/Ubuntu-Paket dist/mmp-1r_<version>_<arch>.deb (Rust-Fassung)
# Voraussetzung: cargo, libgtk-4-dev, libadwaita-1-dev, libgstreamer1.0-dev, libgstreamer-plugins-base1.0-dev
set -euo pipefail
cd "$(dirname "$0")"

VERSION="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
PKG=mmp-1r
APP_ID=io.github.thisismade.mmp1r
ARCH="$(dpkg --print-architecture)"

if [[ ! -x target/release/$PKG || "${REBUILD:-1}" == 1 ]]; then
  cargo build --release
fi

ROOT="$(mktemp -d)"
trap 'rm -rf "$ROOT"' EXIT
chmod 755 "$ROOT"
install -d "$ROOT/DEBIAN" "$ROOT/usr/bin" "$ROOT/usr/share/applications" "$ROOT/usr/share/metainfo" \
           "$ROOT/usr/share/icons/hicolor/scalable/apps" "$ROOT/usr/share/doc/$PKG"
install -m755 "target/release/$PKG" "$ROOT/usr/bin/$PKG"
install -m644 data/$APP_ID.desktop "$ROOT/usr/share/applications/"
install -m644 data/$APP_ID.metainfo.xml "$ROOT/usr/share/metainfo/"
install -m644 data/$APP_ID.svg "$ROOT/usr/share/icons/hicolor/scalable/apps/"
install -Dm644 data/$APP_ID-symbolic.svg "$ROOT/usr/share/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
for s in 16 32 48 64 128 256 512; do
  install -Dm644 "data/icons/$APP_ID-$s.png" "$ROOT/usr/share/icons/hicolor/${s}x${s}/apps/$APP_ID.png"
done
install -m644 LICENSE "$ROOT/usr/share/doc/$PKG/copyright"

SIZE=$(du -sk "$ROOT/usr" | cut -f1)
cat > "$ROOT/DEBIAN/control" <<CTRL
Package: $PKG
Version: $VERSION
Section: sound
Priority: optional
Architecture: $ARCH
Installed-Size: $SIZE
Maintainer: thisismade <noreply@github.com>
Homepage: https://github.com/zc7ryr6ms4-eng/thisismade-MMP-1
Depends: libc6 (>= 2.39), libgtk-4-1 (>= 4.14), libadwaita-1-0 (>= 1.5), libglib2.0-0t64 | libglib2.0-0, libcairo2, libpango-1.0-0, libgdk-pixbuf-2.0-0, libgstreamer1.0-0 (>= 1.24), libgstreamer-plugins-base1.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, gstreamer1.0-plugins-ugly, gstreamer1.0-libav
Recommends: gstreamer1.0-pipewire | gstreamer1.0-pulseaudio, eject, fonts-inter
Description: thisismade MMP-1 RUST – Musik-Mediathek-Player mit CDP-2-Display (Rust)
 Rust-Fassung von MMP-1: Mediathek mit Alben, Künstlern, Titeln, Genres und
 Playlists, kombiniert mit dem roten LED-Display, der drehenden Disc und den
 Tasten des thisismade CDP-2. Bis zu 40 Musikordner, bit-perfect-Wiedergabe
 aller GStreamer-Formate, Album-Artwork mit automatischer Cover-Suche und
 Import von Audio-CDs mit Fehlerkorrektur und MusicBrainz-Daten.
CTRL
cat > "$ROOT/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e
if [ "$1" = configure ]; then
  command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
  command -v update-desktop-database >/dev/null && update-desktop-database -q /usr/share/applications || true
fi
POST
chmod 755 "$ROOT/DEBIAN/postinst"
mkdir -p dist
dpkg-deb --root-owner-group -Zxz --build "$ROOT" "dist/${PKG}_${VERSION}_${ARCH}.deb"
echo "Gebaut: dist/${PKG}_${VERSION}_${ARCH}.deb"
