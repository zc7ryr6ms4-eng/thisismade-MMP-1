//! Internet: MusicBrainz (CD-Daten), Cover Art Archive, iTunes und Deezer (Cover). Blockierend – nur in Threads aufrufen.

use crate::util::{APP_UA, HOMEPAGE, VERSION};
use serde_json::Value;
use std::io::Read;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const API: &str = "https://musicbrainz.org/ws/2";
const CAA: &str = "https://coverartarchive.org";

static LAST_MB: Mutex<Option<Instant>> = Mutex::new(None);

fn ua() -> String {
    format!("{APP_UA}/{VERSION} ( {HOMEPAGE} )")
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn get_bytes(url: &str, timeout: u64) -> Result<Vec<u8>, String> {
    if url.contains("musicbrainz.org") {
        // MusicBrainz erlaubt eine Anfrage pro Sekunde
        let mut g = LAST_MB.lock().map_err(|e| e.to_string())?;
        if let Some(t) = *g {
            let el = t.elapsed();
            if el < Duration::from_millis(1050) {
                std::thread::sleep(Duration::from_millis(1050) - el);
            }
        }
        *g = Some(Instant::now());
    }
    let resp = ureq::get(url)
        .set("User-Agent", &ua())
        .timeout(Duration::from_secs(timeout))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("HTTP {code}"),
            other => other.to_string(),
        })?;
    let mut buf = Vec::new();
    resp.into_reader().take(30 * 1024 * 1024).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

fn get_json(url: &str) -> Result<Value, String> {
    let b = get_bytes(url, 15)?;
    serde_json::from_slice(&b).map_err(|e| e.to_string())
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

pub fn credit_name(ac: Option<&Value>) -> String {
    let Some(arr) = ac.and_then(Value::as_array) else { return String::new() };
    let mut out = String::new();
    for c in arr {
        let name = c.get("name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| {
            c.get("artist").map(|a| s(a, "name")).unwrap_or_default()
        });
        out.push_str(&name);
        out.push_str(c.get("joinphrase").and_then(Value::as_str).unwrap_or(""));
    }
    out.trim().to_string()
}

#[derive(Clone, Debug, Default)]
pub struct MbTrack {
    pub number: u32,
    pub title: String,
    pub artist: String,
    pub length_ms: u64,
    pub mb_recording: String,
}

#[derive(Clone, Debug, Default)]
pub struct Release {
    pub mb_release: String,
    pub title: String,
    pub artist: String,
    pub year: String,
    pub country: String,
    pub disc: u32,
    pub discs: u32,
    pub genre: String,
    pub tracks: Vec<MbTrack>,
}

fn title_case(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Antwort von /discid/… → Alben passend zur eingelegten CD.
pub fn parse_releases(data: &Value, discid: Option<&str>) -> Vec<Release> {
    let mut out = Vec::new();
    for rel in data.get("releases").and_then(Value::as_array).cloned().unwrap_or_default() {
        let media = rel.get("media").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut chosen = None;
        if let Some(id) = discid {
            chosen = media.iter().find(|m| {
                m.get("discs")
                    .and_then(Value::as_array)
                    .map(|d| d.iter().any(|x| x.get("id").and_then(Value::as_str) == Some(id)))
                    .unwrap_or(false)
            });
        }
        if chosen.is_none() {
            chosen = media.iter().find(|m| m.get("tracks").and_then(Value::as_array).map(|t| !t.is_empty()).unwrap_or(false));
        }
        let Some(m) = chosen else { continue };
        let album_artist = credit_name(rel.get("artist-credit"));
        let mut tracks = Vec::new();
        for t in m.get("tracks").and_then(Value::as_array).cloned().unwrap_or_default() {
            let rec = t.get("recording").cloned().unwrap_or(Value::Null);
            let mut artist = credit_name(t.get("artist-credit"));
            if artist.is_empty() {
                artist = credit_name(rec.get("artist-credit"));
            }
            if artist.is_empty() {
                artist = album_artist.clone();
            }
            let pos = t.get("position").and_then(Value::as_u64).unwrap_or(tracks.len() as u64 + 1) as u32;
            let mut title = s(&t, "title");
            if title.is_empty() {
                title = s(&rec, "title");
            }
            let len = t.get("length").and_then(Value::as_u64).or_else(|| rec.get("length").and_then(Value::as_u64)).unwrap_or(0);
            tracks.push(MbTrack { number: pos, title, artist, length_ms: len, mb_recording: s(&rec, "id") });
        }
        let mut genres: Vec<(i64, String)> = rel
            .get("genres")
            .and_then(Value::as_array)
            .map(|g| g.iter().map(|x| (x.get("count").and_then(Value::as_i64).unwrap_or(0), s(x, "name"))).collect())
            .unwrap_or_default();
        genres.sort_by(|a, b| b.0.cmp(&a.0));
        let date = s(&rel, "date");
        let year = if date.len() >= 4 && date[..4].chars().all(|c| c.is_ascii_digit()) { date[..4].to_string() } else { String::new() };
        out.push(Release {
            mb_release: s(&rel, "id"),
            title: s(&rel, "title"),
            artist: album_artist,
            year,
            country: s(&rel, "country"),
            disc: m.get("position").and_then(Value::as_u64).unwrap_or(1) as u32,
            discs: media.len().max(1) as u32,
            genre: genres.first().map(|g| title_case(&g.1)).unwrap_or_default(),
            tracks,
        });
    }
    out
}

/// Sucht die CD bei MusicBrainz. Liefert (Alben, Fehlermeldung).
pub fn lookup(discid: Option<&str>, toc: Option<&str>) -> (Vec<Release>, Option<String>) {
    let inc = "artist-credits+recordings+genres";
    let url = match (discid, toc) {
        (Some(id), Some(t)) => format!("{API}/discid/{}?inc={inc}&fmt=json&toc={}", enc(id), enc(t)),
        (Some(id), None) => format!("{API}/discid/{}?inc={inc}&fmt=json", enc(id)),
        (None, Some(t)) => format!("{API}/discid/-?inc={inc}&fmt=json&toc={}", enc(t)),
        (None, None) => return (Vec::new(), Some("Keine Disc-ID".into())),
    };
    match get_json(&url) {
        Ok(v) => {
            let r = parse_releases(&v, discid);
            if r.is_empty() {
                (r, Some("CD bei MusicBrainz nicht gefunden".into()))
            } else {
                (r, None)
            }
        }
        Err(e) if e == "HTTP 404" => (Vec::new(), Some("CD bei MusicBrainz nicht gefunden".into())),
        Err(e) => (Vec::new(), Some(format!("Keine Verbindung zu MusicBrainz ({e})"))),
    }
}

fn is_image(d: &[u8]) -> bool {
    d.len() > 1024 && (d.starts_with(&[0xff, 0xd8, 0xff]) || crate::util::is_png(d))
}

pub fn fetch_release_cover(mbid: &str) -> Option<Vec<u8>> {
    if mbid.is_empty() {
        return None;
    }
    for suffix in ["/front-1200", "/front-500", "/front"] {
        if let Ok(d) = get_bytes(&format!("{CAA}/release/{mbid}{suffix}"), 25) {
            if is_image(&d) {
                return Some(d);
            }
        }
    }
    None
}

// ======================================================================= Cover-Suche
#[derive(Clone, Debug)]
pub struct Candidate {
    pub source: String,
    pub title: String,
    pub artist: String,
    pub year: String,
    pub thumb: String,
    pub url: String,
    pub fallback: String,
}

pub fn clean_album(s: &str) -> String {
    // „(Remastered)“, „[Deluxe Edition]“ usw. entfernen
    let mut out = String::new();
    let mut depth = 0;
    let mut buf = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' => {
                depth += 1;
                buf.clear();
                buf.push(c);
            }
            ')' | ']' if depth > 0 => {
                depth -= 1;
                buf.push(c);
                let low = buf.to_lowercase();
                let drop = ["remaster", "deluxe", "edition", "bonus", "version", "mono", "stereo"].iter().any(|k| low.contains(k));
                if !drop {
                    out.push_str(&buf);
                }
                buf.clear();
            }
            _ if depth > 0 => buf.push(c),
            _ => out.push(c),
        }
    }
    out.push_str(&buf);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lucene(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "+-&|!(){}[]^\"~*?:\\/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn unknown(s: &str) -> bool {
    s.trim().is_empty() || s.to_lowercase().starts_with("unbekannt")
}

pub fn search(artist: &str, album: &str, limit: usize) -> Vec<Candidate> {
    let mut out = Vec::new();
    let album = clean_album(album);
    if unknown(&album) {
        return out;
    }
    let mut q = format!("release:\"{}\"", lucene(&album));
    if !unknown(artist) {
        q.push_str(&format!(" AND artist:\"{}\"", lucene(artist)));
    }
    if let Ok(v) = get_json(&format!("{API}/release/?query={}&limit=15&fmt=json", enc(&q))) {
        let mut seen = std::collections::HashSet::new();
        for rel in v.get("releases").and_then(Value::as_array).cloned().unwrap_or_default() {
            if rel.get("score").and_then(Value::as_i64).unwrap_or(0) < 70 {
                continue;
            }
            let rg = rel.get("release-group").map(|g| s(g, "id")).unwrap_or_default();
            let key = if rg.is_empty() { s(&rel, "id") } else { rg.clone() };
            if !seen.insert(key) {
                continue;
            }
            let base = if rg.is_empty() { format!("{CAA}/release/{}", s(&rel, "id")) } else { format!("{CAA}/release-group/{rg}") };
            out.push(Candidate {
                source: "MusicBrainz".into(),
                title: s(&rel, "title"),
                artist: credit_name(rel.get("artist-credit")),
                year: s(&rel, "date").chars().take(4).collect(),
                thumb: format!("{base}/front-250"),
                url: format!("{base}/front-1200"),
                fallback: format!("{base}/front"),
            });
            if out.len() >= limit {
                break;
            }
        }
    }
    let term = if unknown(artist) { album.clone() } else { format!("{artist} {album}") };
    if let Ok(v) = get_json(&format!("https://itunes.apple.com/search?term={}&entity=album&limit={limit}&media=music", enc(&term))) {
        for r in v.get("results").and_then(Value::as_array).cloned().unwrap_or_default() {
            let art = s(&r, "artworkUrl100");
            if art.is_empty() {
                continue;
            }
            out.push(Candidate {
                source: "iTunes".into(),
                title: s(&r, "collectionName"),
                artist: s(&r, "artistName"),
                year: s(&r, "releaseDate").chars().take(4).collect(),
                thumb: art.replace("100x100bb", "300x300bb"),
                url: art.replace("100x100bb", "1200x1200bb"),
                fallback: art.replace("100x100bb", "600x600bb"),
            });
        }
    }
    // Deezer: frei, ohne Schlüssel, Cover bis 1000×1000
    let dz = |q: &str| {
        get_json(&format!("https://api.deezer.com/search/album?q={}&limit={limit}", enc(q)))
            .map(|v| parse_deezer(&v, limit))
            .unwrap_or_default()
    };
    let mut d = dz(&deezer_query(artist, &album));
    if d.is_empty() && !unknown(artist) {
        d = dz(&format!("{artist} {album}")); // erweiterte Suche zu streng → freie Suche
    }
    out.extend(d);
    out
}

/// Erweiterte Deezer-Suche: artist:"…" album:"…" (Anführungszeichen entfernt).
pub fn deezer_query(artist: &str, album: &str) -> String {
    let mut q = format!("album:\"{}\"", album.replace('"', " ").trim());
    if !unknown(artist) {
        q = format!("artist:\"{}\" {q}", artist.replace('"', " ").trim());
    }
    q
}

/// Antwort von api.deezer.com/search/album → Kandidaten (ohne Platzhalter-Cover).
pub fn parse_deezer(v: &Value, limit: usize) -> Vec<Candidate> {
    let mut out = Vec::new();
    if v.get("error").is_some() {
        return out;
    }
    for r in v.get("data").and_then(Value::as_array).cloned().unwrap_or_default() {
        let (xl, big, med) = (s(&r, "cover_xl"), s(&r, "cover_big"), s(&r, "cover_medium"));
        if s(&r, "md5_image").is_empty() || (xl.is_empty() && big.is_empty()) {
            continue; // Deezer liefert sonst ein leeres Platzhalterbild
        }
        let url = if xl.is_empty() { big.clone() } else { xl.clone() };
        let fallback = if big.is_empty() { xl.clone() } else { big.clone() };
        out.push(Candidate {
            source: "Deezer".into(),
            title: s(&r, "title"),
            artist: r.get("artist").map(|a| s(a, "name")).unwrap_or_default(),
            year: String::new(),
            thumb: if med.is_empty() { fallback.clone() } else { med },
            url,
            fallback,
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn norm(s: &str) -> String {
    clean_album(s).to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Bester Treffer für das automatische Einsetzen – nur bei eindeutigem Titel und passendem Interpreten.
pub fn best_match<'a>(cands: &'a [Candidate], artist: &str, album: &str) -> Option<&'a Candidate> {
    let (wa, wb) = (norm(album), norm(artist));
    cands.iter().find(|c| {
        let have = norm(&c.artist);
        norm(&c.title) == wa && (wb.is_empty() || (!have.is_empty() && (have.contains(&wb) || wb.contains(&have))))
    })
}

pub fn download(c: &Candidate) -> Option<Vec<u8>> {
    for u in [&c.url, &c.fallback] {
        if let Ok(d) = get_bytes(u, 25) {
            if is_image(&d) {
                return Some(d);
            }
        }
    }
    None
}

pub fn download_thumb(url: &str) -> Option<Vec<u8>> {
    get_bytes(url, 15).ok().filter(|d| d.len() > 256)
}

pub fn find_and_fetch(artist: &str, album: &str) -> Option<Vec<u8>> {
    let c = search(artist, album, 5);
    best_match(&c, artist, album).and_then(download)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse() {
        let v: Value = serde_json::from_str(
            r#"{"releases":[{"id":"rel-1","title":"Discovery","date":"2001-03-12","country":"FR",
            "artist-credit":[{"name":"Daft Punk","joinphrase":""}],
            "genres":[{"name":"house","count":3},{"name":"electronic","count":7}],
            "media":[{"position":1,"discs":[{"id":"other"}],"tracks":[{"position":1,"title":"Falsch","recording":{"id":"r0"}}]},
                     {"position":2,"discs":[{"id":"disc1"}],"tracks":[
                        {"position":1,"title":"One More Time","length":320000,"recording":{"id":"r1"}},
                        {"position":2,"title":"Aerodynamic","artist-credit":[{"name":"Daft Punk","joinphrase":" feat. "},{"name":"Gast"}],
                         "recording":{"id":"r2","length":212000}}]}]}]}"#,
        )
        .unwrap();
        let r = parse_releases(&v, Some("disc1"));
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].title.as_str(), r[0].artist.as_str(), r[0].year.as_str(), r[0].disc, r[0].discs), ("Discovery", "Daft Punk", "2001", 2, 2));
        assert_eq!(r[0].genre, "Electronic");
        assert_eq!(r[0].tracks[1].artist, "Daft Punk feat. Gast");
        assert_eq!(r[0].tracks[1].length_ms, 212000);
        assert_eq!(parse_releases(&v, None)[0].tracks[0].title, "Falsch");
    }

    #[test]
    fn matching() {
        let c = |t: &str, a: &str| Candidate {
            source: String::new(), title: t.into(), artist: a.into(), year: String::new(),
            thumb: String::new(), url: String::new(), fallback: String::new(),
        };
        let cands = vec![c("Discovery (Remastered)", "Daft Punk"), c("Homework", "Daft Punk"), c("Homework", "")];
        assert_eq!(best_match(&cands, "Daft Punk", "Discovery").map(|x| x.title.as_str()), Some("Discovery (Remastered)"));
        assert!(best_match(&cands, "Daft Punk", "Random Access Memories").is_none());
        assert!(best_match(&cands, "Anderer", "Homework").is_none());
    }

    #[test]
    fn deezer() {
        assert_eq!(deezer_query("Daft Punk", "Discovery"), r#"artist:"Daft Punk" album:"Discovery""#);
        assert_eq!(deezer_query("Unbekannter Interpret", r#"Say "Hi""#), r#"album:"Say  Hi""#);
        let v: Value = serde_json::from_str(
            r#"{"data":[{"title":"Discovery","md5_image":"abc","artist":{"name":"Daft Punk"},
            "cover_medium":"https://x/250.jpg","cover_big":"https://x/500.jpg","cover_xl":"https://x/1000.jpg"},
            {"title":"Ohne Bild","md5_image":"","artist":{"name":"X"},"cover_xl":"https://x/leer.jpg"}]}"#,
        )
        .unwrap();
        let c = parse_deezer(&v, 8);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].source.as_str(), c[0].url.as_str(), c[0].fallback.as_str(), c[0].thumb.as_str()),
                   ("Deezer", "https://x/1000.jpg", "https://x/500.jpg", "https://x/250.jpg"));
        assert!(best_match(&c, "Daft Punk", "Discovery").is_some());
        let e: Value = serde_json::from_str(r#"{"error":{"type":"Exception","code":4}}"#).unwrap();
        assert!(parse_deezer(&e, 8).is_empty());
    }
}
