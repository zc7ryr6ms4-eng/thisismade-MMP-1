#!/usr/bin/env bash
# Baut das Debian/Ubuntu-Paket dist/mmp-1_<version>_all.deb
set -euo pipefail
cd "$(dirname "$0")"

VERSION="${1:-$(python3 -c 'import re;print(re.search(r"VERSION = \"([^\"]+)\"", open("mmp1/util.py").read()).group(1))')}"
PKG=mmp-1
APP_ID=io.github.thisismade.mmp1
ROOT="$(mktemp -d)"
trap 'rm -rf "$ROOT"' EXIT
chmod 755 "$ROOT"

install -d "$ROOT/DEBIAN" "$ROOT/usr/bin" "$ROOT/usr/share/$PKG/mmp1" \
           "$ROOT/usr/share/applications" "$ROOT/usr/share/metainfo" \
           "$ROOT/usr/share/icons/hicolor/scalable/apps" "$ROOT/usr/share/doc/$PKG"

install -m644 mmp1/*.py "$ROOT/usr/share/$PKG/mmp1/"
install -m755 data/mmp-1 "$ROOT/usr/bin/$PKG"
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
Architecture: all
Installed-Size: $SIZE
Maintainer: thisismade <noreply@github.com>
Homepage: https://github.com/zc7ryr6ms4-eng/thisismade-MMP-1
Depends: python3 (>= 3.10), python3-gi, python3-gi-cairo, python3-cairo, python3-mutagen, gir1.2-gtk-4.0, gir1.2-adw-1, gir1.2-gdkpixbuf-2.0, gir1.2-gstreamer-1.0, gir1.2-gst-plugins-base-1.0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, gstreamer1.0-plugins-ugly, gstreamer1.0-libav
Recommends: gstreamer1.0-pipewire | gstreamer1.0-pulseaudio, gstreamer1.0-packagekit, eject, xdg-user-dirs
Suggests: gstreamer1.0-fdkaac
Description: thisismade MMP-1 – Musik-Mediathek-Player mit CDP-2-Display und CD-Import
 Alle Musik an einem Platz: Mediathek mit Alben, Künstlern, Titeln, Genres und
 Playlists im Stil einer modernen Musik-App, kombiniert mit dem roten
 LED-Display, der drehenden Disc und den Tasten des thisismade CDP-2.
 .
 Bis zu 40 Musikordner, bit-perfect-Wiedergabe aller GStreamer-Formate
 (MP3, FLAC, ALAC, AAC, Ogg, Opus, WAV, AIFF, WMA, APE, WavPack, DSD u. a.),
 Album-Artwork mit automatischer Cover-Suche im Internet und Import von
 Audio-CDs mit Fehlerkorrektur und MusicBrainz-Daten.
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
dpkg-deb --root-owner-group -Zxz --build "$ROOT" "dist/${PKG}_${VERSION}_all.deb"
echo "Gebaut: dist/${PKG}_${VERSION}_all.deb"
