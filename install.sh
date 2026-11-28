#!/usr/bin/env bash
# thisismade MMP-1 – Installer für Ubuntu
#
#   wget -qO- https://raw.githubusercontent.com/zc7ryr6ms4-eng/thisismade-MMP-1/main/install.sh | bash
#
# Lädt das neueste .deb von GitHub und installiert es samt aller Abhängigkeiten über apt.
set -euo pipefail

REPO="zc7ryr6ms4-eng/thisismade-MMP-1"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
HERE="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || echo .)"

if ! command -v apt-get >/dev/null; then
  echo "Dieses Skript ist für Ubuntu/Debian (apt) gedacht. Alternativ: sudo snap install --dangerous mmp-1_*.snap" >&2
  exit 1
fi

DEB="$(ls "$HERE"/mmp-1_*_all.deb "$HERE"/dist/mmp-1_*_all.deb 2>/dev/null | sort -V | tail -1 || true)"
if [[ -z "$DEB" && -f "$HERE/build-deb.sh" ]]; then
  echo "==> Baue Paket aus dem Quellordner"
  bash "$HERE/build-deb.sh"
  DEB="$(ls "$HERE"/dist/mmp-1_*_all.deb | sort -V | tail -1)"
fi
if [[ -z "$DEB" ]]; then
  echo "==> Suche neuestes Release auf github.com/$REPO"
  URL="$(wget -qO- "https://api.github.com/repos/$REPO/releases/latest" 2>/dev/null \
        | grep -o '"browser_download_url": *"[^"]*_all\.deb"' | head -1 | cut -d'"' -f4 || true)"
  if [[ -n "$URL" ]]; then
    DEB="$TMP/$(basename "$URL")"
    wget -q --show-progress -O "$DEB" "$URL"
  else
    echo "==> Kein Release gefunden – lade aktuellen Stand und baue das Paket"
    wget -qO "$TMP/src.tar.gz" "https://github.com/$REPO/archive/refs/heads/main.tar.gz"
    tar xzf "$TMP/src.tar.gz" -C "$TMP"
    SRC="$(find "$TMP" -maxdepth 1 -type d -name '*-main' | head -1)"
    bash "$SRC/build-deb.sh"
    DEB="$(ls "$SRC"/dist/mmp-1_*_all.deb | sort -V | tail -1)"
  fi
fi

echo "==> Installiere $(basename "$DEB") (fragt nach deinem Passwort)"
cp "$DEB" "$TMP/pkg.deb"
chmod 644 "$TMP/pkg.deb"
sudo apt-get update -qq || true
sudo apt-get install -y "$TMP/pkg.deb"
echo
echo "Fertig! „thisismade MMP-1“ findest du jetzt in der GNOME-Übersicht. Im Terminal: mmp-1"
