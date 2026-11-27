#!/usr/bin/env bash
# Erzeugt eine kleine Test-Mediathek in vielen Formaten (für den Selbsttest in GitHub Actions).
#   tests/make_testlib.sh <zielordner>   → gibt die Anzahl erzeugter Audiodateien aus
set -u
OUT="${1:?Zielordner fehlt}"
A="$OUT/Artist A/Album A"
B="$OUT/Artist B/Album B (Hi-Res)"
mkdir -p "$A" "$B"
N=0

gen() {  # gen <datei> <titel> <interpret> <album> <nr> <caps> <encoder-kette>
  local f="$1" title="$2" artist="$3" album="$4" nr="$5" caps="$6" enc="$7"
  if gst-launch-1.0 -q audiotestsrc num-buffers=130 freq=$((300 + nr * 40)) ! "audio/x-raw,channels=2,$caps" \
       ! audioconvert ! taginject tags="title=\"$title\",artist=\"$artist\",album=\"$album\",track-number=(uint)$nr" \
       ! $enc ! filesink location="$f" >/dev/null 2>&1 && [ -s "$f" ]; then
    N=$((N + 1)); echo "ok   $f" >&2
  else
    rm -f "$f"; echo "skip $f" >&2
  fi
}

gen "$B/01 Hi-Res.flac" "Hi-Res" "Artist B" "Album B (Hi-Res)" 1 "rate=96000" "audio/x-raw,format=S24_32LE ! flacenc"
gen "$A/01 Eins.mp3"   "Eins"   "Artist A" "Album A" 1 "rate=44100" "lamemp3enc ! id3v2mux"
gen "$A/02 Zwei.ogg"   "Zwei"   "Artist A" "Album A" 2 "rate=44100" "vorbisenc ! oggmux"
gen "$A/03 Drei.opus"  "Drei"   "Artist A" "Album A" 3 "rate=48000" "opusenc ! oggmux"
gen "$A/04 Vier.m4a"   "Vier"   "Artist A" "Album A" 4 "rate=44100" "avenc_aac ! mp4mux"
gen "$A/05 Fuenf.wav"  "Fuenf"  "Artist A" "Album A" 5 "rate=44100,format=S16LE" "wavenc"
gen "$A/06 Sechs.wv"   "Sechs"  "Artist A" "Album A" 6 "rate=44100" "wavpackenc ! apev2mux"
gen "$A/07 Sieben.aiff" "Sieben" "Artist A" "Album A" 7 "rate=44100,format=S16BE" "aiffmux"
gen "$A/08 Acht.flac"  "Acht"   "Artist A" "Album A" 8 "rate=44100,format=S16LE" "flacenc"
gen "$A/09 Neun.m4a"   "Neun"   "Artist A" "Album A" 9 "rate=44100" "avenc_alac ! mp4mux"
gen "$A/10 Zehn.wma"   "Zehn"   "Artist A" "Album A" 10 "rate=44100" "avenc_wmav2 ! asfmux"
gen "$A/11 Elf.mka"    "Elf"    "Artist A" "Album A" 11 "rate=44100,format=S16LE" "flacenc ! matroskamux"

# Ordner-Cover für Album A, Bild für die eingebetteten Cover beim CD-Import-Test
gst-launch-1.0 -q videotestsrc num-buffers=1 ! video/x-raw,width=400,height=400 ! jpegenc ! \
  filesink location="$A/cover.jpg" >/dev/null 2>&1 || true
cp "$A/cover.jpg" "$OUT/cover-test.jpg" 2>/dev/null || true
echo "$N"
