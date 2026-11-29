//! Hilfsfunktionen ohne GTK (testbar): Formate, Sortierung, Dateinamen, Playlists, Disc-ID.

use std::path::{Path, PathBuf};

pub const APP_ID: &str = "io.github.thisismade.mmp1r";
pub const APP_NAME: &str = "thisismade MMP-1 RUST";
pub const APP_UA: &str = "thisismade-MMP-1r";
pub const APP_SLUG: &str = "mmp-1r";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const HOMEPAGE: &str = "https://github.com/zc7ryr6ms4-eng/thisismade-MMP-1";
pub const MAX_LOCATIONS: usize = 40;

/// Alles, was GStreamer (plugins-good/bad/ugly + libav) abspielen kann.
pub const AUDIO_EXT: &[&str] = &[
    "mp3", "mp2", "mp1", "mpga", "flac", "ogg", "oga", "opus", "spx", "wav", "wave", "w64", "rf64", "bwf",
    "aif", "aiff", "aifc", "caf", "au", "snd", "m4a", "m4b", "m4p", "mp4", "3gp", "aac", "adts", "alac",
    "wma", "asf", "ape", "wv", "mka", "webm", "weba", "mpc", "mp+", "tta", "ac3", "eac3", "ec3", "dts",
    "dtshd", "mlp", "thd", "dsf", "dff", "amr", "awb", "ra", "rm", "shn", "tak", "ofr", "ofs", "voc", "gsm",
    "mid", "midi", "kar", "mod", "xm", "s3m", "it", "669", "mtm", "sid", "nsf", "spc", "vgm", "gym", "vqf",
    "aa3", "oma", "at3", "qcp", "xa",
];
pub const PLAYLIST_EXT: &[&str] = &["m3u", "m3u8", "pls"];
pub const COVER_NAMES: &[&str] = &["cover", "folder", "front", "album", "albumart", "albumartsmall", "artwork"];
pub const IMAGE_EXT: &[&str] = &["jpg", "jpeg", "png", "webp"];

pub fn ext_of(p: &str) -> String {
    Path::new(p).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()
}

pub fn is_audio(p: &str) -> bool {
    AUDIO_EXT.contains(&ext_of(p).as_str())
}

/// Natürliche Sortierung: Zahlen als Zahlen, Groß/klein egal.
#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Debug)]
pub enum Part {
    Num(u64),
    Txt(String),
}

pub fn natkey(s: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut num = String::new();
    let mut txt = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_digit() {
            if !txt.is_empty() {
                out.push(Part::Txt(std::mem::take(&mut txt)));
            }
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push(Part::Num(num.parse().unwrap_or(u64::MAX)));
                num.clear();
            }
            txt.push(c);
        }
    }
    if !num.is_empty() {
        out.push(Part::Num(num.parse().unwrap_or(u64::MAX)));
    }
    if !txt.is_empty() {
        out.push(Part::Txt(txt));
    }
    // Python-Verhalten: Zahlen-Teile vor Text-Teilen (re.split beginnt mit "")
    if matches!(out.first(), Some(Part::Num(_))) {
        out.insert(0, Part::Txt(String::new()));
    }
    out
}

fn strip_accents(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' => 'a',
            'Ä' | 'À' | 'Á' | 'Â' | 'Ã' | 'Å' => 'A',
            'ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ø' => 'o',
            'Ö' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ø' => 'O',
            'ü' | 'ù' | 'ú' | 'û' => 'u',
            'Ü' | 'Ù' | 'Ú' | 'Û' => 'U',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'ñ' => 'n',
            'Ñ' => 'N',
            'ç' => 'c',
            'Ç' => 'C',
            'ß' => 's',
            other => other,
        })
        .collect()
}

/// Sortierschlüssel wie in Musik-Apps üblich: ohne „The“/„Die“ usw., ohne Akzente.
pub fn sortkey(s: &str) -> Vec<Part> {
    let s = s.trim();
    let low = s.to_lowercase();
    let mut rest = s;
    for art in ["the ", "die ", "der ", "das ", "a ", "an "] {
        if low.starts_with(art) && low.len() > art.len() {
            rest = &s[art.len()..];
            break;
        }
    }
    natkey(&strip_accents(rest))
}

pub fn path_to_uri(p: &str) -> String {
    let mut out = String::from("file://");
    for b in p.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(a), Some(b)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((a * 16 + b) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

pub fn fmt_secs(s: f64) -> String {
    let s = if s.is_finite() && s > 0.0 { s as u64 } else { 0 };
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

pub fn fmt_ns(ns: i64) -> String {
    fmt_secs(ns as f64 / 1e9)
}

pub fn fmt_total(seconds: f64) -> String {
    let m = (seconds / 60.0) as u64;
    if m >= 60 {
        format!("{} Std. {} Min.", m / 60, m % 60)
    } else {
        format!("{m} Min.")
    }
}

/// Datei-/Ordnername ohne Zeichen, die auf Linux, FAT/exFAT oder NAS Probleme machen.
pub fn safe_name(s: &str, fallback: &str) -> String {
    let mut out: String = s
        .trim()
        .chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) || (c as u32) < 0x20 { '_' } else { c })
        .collect();
    out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let out = out.trim_matches(|c| c == ' ' || c == '.').to_string();
    let out: String = out.chars().take(120).collect();
    let out = out.trim_end_matches([' ', '.']).to_string();
    if out.is_empty() {
        fallback.to_string()
    } else {
        out
    }
}

/// Zielpfad eines CD-Titels: <Musik>/<Interpret>/<Album>/[CD-]NN Titel.ext
pub fn rip_target(base: &str, albumartist: &str, album: &str, disc: u32, discs: u32, track: u32, title: &str, ext: &str) -> String {
    let folder = Path::new(base)
        .join(safe_name(albumartist, "Unbekannter Interpret"))
        .join(safe_name(album, "Unbekanntes Album"));
    let num = if discs > 1 { format!("{disc}-{track:02}") } else { format!("{track:02}") };
    folder
        .join(format!("{num} {}.{ext}", safe_name(title, &format!("Titel {track}"))))
        .to_string_lossy()
        .to_string()
}

pub fn parse_m3u(path: &str) -> Vec<String> {
    let Ok(text) = std::fs::read(path) else { return Vec::new() };
    let text = String::from_utf8_lossy(&text);
    let base = Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let pls = path.to_lowercase().ends_with(".pls");
    let mut out = Vec::new();
    for line in text.lines() {
        let mut line = line.trim().trim_start_matches('\u{feff}').to_string();
        if pls {
            let low = line.to_lowercase();
            if !low.starts_with("file") {
                continue;
            }
            match line.find('=') {
                Some(i) if line[4..i].chars().all(|c| c.is_ascii_digit()) => line = line[i + 1..].trim().to_string(),
                _ => continue,
            }
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.contains("://") {
            out.push(line);
        } else {
            let p = if Path::new(&line).is_absolute() { PathBuf::from(&line) } else { base.join(&line) };
            out.push(normalize(&p));
        }
    }
    out
}

fn normalize(p: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::CurDir => {}
            std::path::Component::RootDir => parts.clear(),
            other => parts.push(other.as_os_str().to_string_lossy().to_string()),
        }
    }
    format!("/{}", parts.join("/"))
}

pub fn find_folder_cover(folder: &str) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    let mut best = None;
    for n in names {
        let low = n.to_lowercase();
        let p = Path::new(&low);
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !IMAGE_EXT.contains(&ext) {
            continue;
        }
        let stem = p.file_stem().and_then(|e| e.to_str()).unwrap_or("");
        let full = Path::new(folder).join(&n).to_string_lossy().to_string();
        if COVER_NAMES.contains(&stem) {
            return Some(full);
        }
        if best.is_none() {
            best = Some(full);
        }
    }
    best
}

/// GStreamer-Tag „musicbrainz-discid-full“ → MusicBrainz-TOC „erste letzte leadout off1 …“.
pub fn parse_discid_full(full: &str) -> Option<String> {
    let h: String = full.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if h.len() < 20 {
        return None;
    }
    let first = u32::from_str_radix(&h[0..2], 16).ok()?;
    let last = u32::from_str_radix(&h[2..4], 16).ok()?;
    let n = (h.len() - 4) / 8;
    let vals: Vec<u32> = (0..n).filter_map(|i| u32::from_str_radix(&h[4 + i * 8..12 + i * 8], 16).ok()).collect();
    if !(1..=99).contains(&first) || first > last || last > 99 || vals.len() < (last + 1) as usize {
        return None;
    }
    let leadout = vals[0];
    let offs = &vals[first as usize..=last as usize];
    if leadout == 0 || offs.iter().any(|o| *o == 0) {
        return None;
    }
    let mut parts = vec![first.to_string(), last.to_string(), leadout.to_string()];
    parts.extend(offs.iter().map(|o| o.to_string()));
    Some(parts.join(" "))
}

pub fn is_png(d: &[u8]) -> bool {
    d.starts_with(b"\x89PNG\r\n\x1a\n")
}

pub fn hash_hex(data: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h1 = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut h1);
    let mut h2 = std::collections::hash_map::DefaultHasher::new();
    (data.len(), data.first(), data.last()).hash(&mut h2);
    format!("{:016x}{:08x}", h1.finish(), h2.finish() as u32)
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe() {
        assert_eq!(safe_name("AC/DC: \"Back\"?", "x"), "AC_DC_ _Back__");
        assert_eq!(safe_name("  ..  ", "Unbekannt"), "Unbekannt");
        assert_eq!(safe_name("Ende.", "x"), "Ende");
    }

    #[test]
    fn target() {
        assert_eq!(
            rip_target("/m", "Daft Punk", "Discovery", 1, 1, 3, "Digital Love", "flac"),
            "/m/Daft Punk/Discovery/03 Digital Love.flac"
        );
        assert_eq!(rip_target("/m", "", "", 2, 2, 1, "", "mp3"), "/m/Unbekannter Interpret/Unbekanntes Album/2-01 Titel 1.mp3");
    }

    #[test]
    fn sorting() {
        let mut names = vec!["The Beatles", "abba", "Ärzte", "Die Toten Hosen", "10cc", "2Pac"];
        names.sort_by_key(|s| sortkey(s));
        assert_eq!(names, vec!["2Pac", "10cc", "abba", "Ärzte", "The Beatles", "Die Toten Hosen"]);
    }

    #[test]
    fn exts() {
        for e in ["a.flac", "b.MP3", "c.dsf", "d.wv", "e.ape", "f.m4a", "g.opus", "h.wma", "i.aiff", "j.mka"] {
            assert!(is_audio(e), "{e}");
        }
        assert!(!is_audio("cover.jpg"));
    }

    #[test]
    fn fmt() {
        assert_eq!(fmt_ns(65_000_000_000), "1:05");
        assert_eq!(fmt_secs(3725.0), "1:02:05");
        assert_eq!(fmt_total(3900.0), "1 Std. 5 Min.");
    }

    #[test]
    fn uris() {
        let p = "/home/a/Musik/Ä B#1.flac";
        assert_eq!(uri_to_path(&path_to_uri(p)).as_deref(), Some(p));
    }

    #[test]
    fn m3u() {
        let d = std::env::temp_dir().join(format!("mmp1r-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("x.m3u8");
        std::fs::write(&p, "#EXTM3U\n#EXTINF:10,A\na.flac\n/abs/b.mp3\n").unwrap();
        let ds = d.to_string_lossy().to_string();
        assert_eq!(parse_m3u(&p.to_string_lossy()), vec![format!("{ds}/a.flac"), "/abs/b.mp3".to_string()]);
        let pls = d.join("y.pls");
        std::fs::write(&pls, "[playlist]\nFile1=c.ogg\nTitle1=C\nFile2=http://radio/x\n").unwrap();
        assert_eq!(parse_m3u(&pls.to_string_lossy()), vec![format!("{ds}/c.ogg"), "http://radio/x".to_string()]);
        std::fs::write(d.join("scan.png"), b"").unwrap();
        std::fs::write(d.join("Folder.jpg"), b"").unwrap();
        assert!(find_folder_cover(&ds).unwrap().ends_with("Folder.jpg"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn discid() {
        let mut vals = vec![30000u32, 150, 15000];
        vals.extend(std::iter::repeat(0).take(97));
        let full = format!("0102{}", vals.iter().map(|v| format!("{v:08X}")).collect::<String>());
        assert_eq!(parse_discid_full(&full).as_deref(), Some("1 2 30000 150 15000"));
        assert!(parse_discid_full("zz").is_none());
    }
}
