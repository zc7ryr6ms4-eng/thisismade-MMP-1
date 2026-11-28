//! Mediathek: Ordner durchsuchen, Tags lesen (lofty, sonst GStreamer-Discoverer), Cover-Cache, Alben bilden.

use crate::util::{self, find_folder_cover, is_audio, path_to_uri, sortkey};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub path: String,
    pub mtime: f64,
    pub size: u64,
    pub title: String,
    pub artist: String,
    pub albumartist: String,
    pub album: String,
    pub track: u32,
    pub disc: u32,
    pub year: String,
    pub genre: String,
    pub composer: String,
    pub duration: f64,
    pub codec: String,
    pub bitrate: u32,
    pub samplerate: u32,
    pub bits: u32,
    pub cover: Option<String>,
    pub added: f64,
    pub plays: u32,
    pub lastplayed: f64,
    pub loved: bool,
    /// nur für CD-Titel (nicht gespeichert)
    #[serde(skip)]
    pub uri_override: Option<String>,
}

impl Track {
    pub fn uri(&self) -> String {
        self.uri_override.clone().unwrap_or_else(|| path_to_uri(&self.path))
    }
    pub fn ext(&self) -> String {
        if self.uri_override.is_some() {
            return "CD".into();
        }
        util::ext_of(&self.path).to_uppercase()
    }
    pub fn is_cd(&self) -> bool {
        self.uri_override.as_deref().map(|u| u.starts_with("cdda://")).unwrap_or(false)
    }
    /// Angezeigte Werte mit Ersatz für fehlende Tags.
    fn finish(mut self) -> Track {
        if self.title.is_empty() {
            self.title = Path::new(&self.path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        }
        if self.artist.is_empty() {
            self.artist = if self.albumartist.is_empty() { "Unbekannter Interpret".into() } else { self.albumartist.clone() };
        }
        if self.album.is_empty() {
            self.album = "Unbekanntes Album".into();
        }
        if self.albumartist.is_empty() {
            self.albumartist = self.artist.clone();
        }
        self.year = self.year.chars().take(4).collect();
        self
    }
    /// z. B. „96 kHz · 24 bit · FLAC“ bzw. „44.1 kHz · 320 kbps · MP3“
    pub fn resolution(&self) -> String {
        let mut parts = Vec::new();
        if self.samplerate > 0 {
            let s = format!("{:.1}", self.samplerate as f64 / 1000.0);
            parts.push(format!("{} kHz", s.trim_end_matches('0').trim_end_matches('.')));
        }
        let ext = self.ext();
        let lossy = ["MP3", "OGG", "OPUS", "AAC", "WMA", "M4A"].contains(&ext.as_str()) && self.bits == 0;
        if lossy && self.bitrate > 0 {
            parts.push(format!("{} kbps", self.bitrate));
        } else if self.bits > 0 {
            parts.push(format!("{} bit", self.bits));
        }
        if self.is_cd() {
            parts.push("CD".into());
        } else if !ext.is_empty() {
            parts.push(ext);
        }
        parts.join(" · ")
    }
}

#[derive(Default)]
pub struct Info {
    pub title: String,
    pub artist: String,
    pub albumartist: String,
    pub album: String,
    pub genre: String,
    pub composer: String,
    pub date: String,
    pub track: u32,
    pub disc: u32,
    pub duration: f64,
    pub codec: String,
    pub bitrate: u32,
    pub samplerate: u32,
    pub bits: u32,
    pub cover: Option<Vec<u8>>,
}

// ======================================================================= Tags lesen
pub fn read_tags_lofty(path: &str) -> Option<Info> {
    use lofty::prelude::*;
    use lofty::picture::PictureType;
    use lofty::tag::ItemKey;
    // Format am Inhalt erkennen (nicht nur an der Endung)
    let tf = lofty::probe::Probe::open(path).ok()?.guess_file_type().ok()?.read().ok()?;
    let mut i = Info::default();
    let p = tf.properties();
    i.duration = p.duration().as_secs_f64();
    i.samplerate = p.sample_rate().unwrap_or(0);
    i.bits = p.bit_depth().map(|b| b as u32).unwrap_or(0);
    i.bitrate = p.audio_bitrate().unwrap_or(0);
    i.codec = format!("{:?}", tf.file_type()).to_uppercase();
    if let Some(tag) = tf.primary_tag().or_else(|| tf.first_tag()) {
        i.title = tag.title().map(|s| s.to_string()).unwrap_or_default();
        i.artist = tag.artist().map(|s| s.to_string()).unwrap_or_default();
        i.album = tag.album().map(|s| s.to_string()).unwrap_or_default();
        i.genre = tag.genre().map(|s| s.to_string()).unwrap_or_default();
        i.albumartist = tag.get_string(&ItemKey::AlbumArtist).unwrap_or("").to_string();
        i.composer = tag.get_string(&ItemKey::Composer).unwrap_or("").to_string();
        i.track = tag.track().unwrap_or(0);
        i.disc = tag.disk().unwrap_or(0);
        i.date = tag.get_string(&ItemKey::RecordingDate).unwrap_or("").to_string();
        let pics = tag.pictures();
        let front = pics.iter().find(|p| p.pic_type() == PictureType::CoverFront).or_else(|| pics.first());
        i.cover = front.map(|p| p.data().to_vec());
    }
    // Ein zweiter Tag (z. B. ID3 in WAV neben RIFF-INFO) kann ein Cover haben
    if i.cover.is_none() {
        for t in tf.tags() {
            if let Some(p) = t.pictures().first() {
                i.cover = Some(p.data().to_vec());
                break;
            }
        }
    }
    Some(i)
}

/// Ersatzweg über GStreamer – kennt jedes Format, für das ein Plugin installiert ist (WMA, MKA, AC3 …).
pub fn read_tags_discoverer(path: &str) -> Option<Info> {
    #[allow(unused_imports)]
    use gst_pbutils::prelude::*;
    let disc = gst_pbutils::Discoverer::new(gst::ClockTime::from_seconds(5)).ok()?;
    let di = disc.discover_uri(&path_to_uri(path)).ok()?;
    let streams = di.audio_streams();
    let a = streams.first()?;
    let mut i = Info {
        duration: di.duration().map(|d| d.nseconds() as f64 / 1e9).unwrap_or(0.0),
        samplerate: a.sample_rate(),
        bits: a.depth(),
        bitrate: a.bitrate() / 1000,
        ..Default::default()
    };
    if let Some(tl) = di.tags() {
        i.title = tl.get::<gst::tags::Title>().map(|v| v.get().to_string()).unwrap_or_default();
        i.artist = tl.get::<gst::tags::Artist>().map(|v| v.get().to_string()).unwrap_or_default();
        i.albumartist = tl.get::<gst::tags::AlbumArtist>().map(|v| v.get().to_string()).unwrap_or_default();
        i.album = tl.get::<gst::tags::Album>().map(|v| v.get().to_string()).unwrap_or_default();
        i.genre = tl.get::<gst::tags::Genre>().map(|v| v.get().to_string()).unwrap_or_default();
        i.codec = tl.get::<gst::tags::AudioCodec>().map(|v| v.get().to_string()).unwrap_or_default();
        i.track = tl.get::<gst::tags::TrackNumber>().map(|v| v.get()).unwrap_or(0);
        i.disc = tl.get::<gst::tags::AlbumVolumeNumber>().map(|v| v.get()).unwrap_or(0);
        if let Some(dt) = tl.get::<gst::tags::DateTime>() {
            i.date = dt.get().year().to_string();
        }
        if let Some(img) = tl.get::<gst::tags::Image>() {
            if let Some(buf) = img.get().buffer() {
                if let Ok(map) = buf.map_readable() {
                    i.cover = Some(map.as_slice().to_vec());
                }
            }
        }
    }
    Some(i)
}

pub fn read_tags(path: &str) -> Option<Info> {
    let a = read_tags_lofty(path);
    let need = a.as_ref().map(|i| i.title.is_empty() || i.album.is_empty() || i.duration <= 0.0).unwrap_or(true);
    if !need {
        return a;
    }
    match (a, read_tags_discoverer(path)) {
        (Some(a), Some(mut b)) => {
            // fehlende Felder aus lofty ergänzen
            macro_rules! fill {
                ($f:ident) => {
                    if b.$f.is_empty() {
                        b.$f = a.$f.clone();
                    }
                };
            }
            fill!(title);
            fill!(artist);
            fill!(albumartist);
            fill!(album);
            fill!(genre);
            fill!(composer);
            fill!(date);
            fill!(codec);
            if b.track == 0 {
                b.track = a.track;
            }
            if b.disc == 0 {
                b.disc = a.disc;
            }
            if b.duration <= 0.0 {
                b.duration = a.duration;
            }
            if b.samplerate == 0 {
                b.samplerate = a.samplerate;
            }
            if b.bits == 0 {
                b.bits = a.bits;
            }
            if b.bitrate == 0 {
                b.bitrate = a.bitrate;
            }
            if b.cover.is_none() {
                b.cover = a.cover;
            }
            Some(b)
        }
        (Some(a), None) => Some(a),
        (None, b) => b,
    }
}

// ======================================================================= Cover-Cache
pub fn store_cover(cover_dir: &str, data: &[u8]) -> Option<String> {
    if data.is_empty() {
        return None;
    }
    let name = format!("{}{}", util::hash_hex(data), if util::is_png(data) { ".png" } else { ".jpg" });
    let p = Path::new(cover_dir).join(&name);
    if !p.exists() {
        let tmp = p.with_extension("part");
        std::fs::write(&tmp, data).ok()?;
        std::fs::rename(&tmp, &p).ok()?;
    }
    Some(name)
}

pub fn store_folder_cover(cover_dir: &str, folder: &str) -> Option<String> {
    let fc = find_folder_cover(folder)?;
    let data = std::fs::read(&fc).ok()?;
    store_cover(cover_dir, &data)
}

pub fn make_track(path: &str, mtime: f64, size: u64, cover_dir: &str) -> Option<Track> {
    let i = read_tags(path)?;
    let folder = Path::new(path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let cover = match i.cover.as_deref() {
        Some(d) => store_cover(cover_dir, d),
        None => store_folder_cover(cover_dir, &folder),
    };
    Some(Track {
        path: path.to_string(),
        mtime,
        size,
        title: i.title,
        artist: i.artist,
        albumartist: i.albumartist,
        album: i.album,
        track: i.track,
        disc: i.disc,
        year: i.date.chars().take(4).collect(),
        genre: i.genre,
        composer: i.composer,
        duration: i.duration,
        codec: i.codec,
        bitrate: i.bitrate,
        samplerate: i.samplerate,
        bits: i.bits,
        cover,
        added: util::now(),
        ..Default::default()
    })
}

fn stat(p: &Path) -> Option<(f64, u64)> {
    let m = std::fs::metadata(p).ok()?;
    let mt = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64();
    Some((mt, m.len()))
}

// ======================================================================= Scan (im Hintergrund)
pub struct ScanResult {
    pub updated: Vec<Track>,
    pub cover_updates: Vec<(String, String)>,
    pub seen: HashSet<String>,
    pub roots: Vec<String>,
}

/// known: Pfad → (mtime, Größe, hat Cover)
pub fn scan(
    folders: Vec<String>,
    known: HashMap<String, (f64, u64, bool)>,
    cover_dir: String,
    progress: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
) -> ScanResult {
    let mut res = ScanResult { updated: Vec::new(), cover_updates: Vec::new(), seen: HashSet::new(), roots: Vec::new() };
    let mut visited: HashSet<std::path::PathBuf> = HashSet::new();
    let mut folder_cover: HashMap<String, Option<String>> = HashMap::new();
    for f in folders {
        let root = Path::new(&f);
        if !root.is_dir() {
            continue;
        }
        res.roots.push(format!("{}/", f.trim_end_matches('/')));
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return res;
            }
            // Symlink-Schleifen und doppelte Orte überspringen
            let Ok(canon) = std::fs::canonicalize(&dir) else { continue };
            if !visited.insert(canon) {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
            entries.sort_by_key(|e| e.file_name());
            let dir_s = dir.to_string_lossy().to_string();
            for e in entries {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if !is_audio(&name) {
                    continue;
                }
                let ps = p.to_string_lossy().to_string();
                res.seen.insert(ps.clone());
                progress.fetch_add(1, Ordering::Relaxed);
                let Some((mt, size)) = stat(&p) else { continue };
                if let Some((omt, osize, has_cover)) = known.get(&ps) {
                    if (omt - mt).abs() < 1.0 && *osize == size {
                        if !has_cover {
                            // später abgelegtes cover.jpg übernehmen
                            let c = folder_cover
                                .entry(dir_s.clone())
                                .or_insert_with(|| store_folder_cover(&cover_dir, &dir_s))
                                .clone();
                            if let Some(c) = c {
                                res.cover_updates.push((ps, c));
                            }
                        }
                        continue;
                    }
                }
                if let Some(t) = make_track(&ps, mt, size, &cover_dir) {
                    res.updated.push(t);
                }
            }
        }
    }
    res
}

// ======================================================================= Mediathek
#[derive(Clone)]
pub struct Album {
    pub key: String,
    pub album: String,
    pub artist: String,
    pub year: String,
    pub genre: String,
    pub cover: Option<String>,
    pub added: f64,
    pub duration: f64,
    pub tracks: Vec<Track>,
}

pub struct Library {
    pub tracks: HashMap<String, Track>,
    pub db_path: String,
    pub cover_dir: String,
}

impl Library {
    pub fn open(db_path: String, cover_dir: String) -> Library {
        let _ = std::fs::create_dir_all(&cover_dir);
        if let Some(p) = Path::new(&db_path).parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let mut tracks = HashMap::new();
        if let Ok(data) = std::fs::read(&db_path) {
            if let Ok(list) = serde_json::from_slice::<Vec<Track>>(&data) {
                for t in list {
                    tracks.insert(t.path.clone(), t.finish());
                }
            }
        }
        Library { tracks, db_path, cover_dir }
    }

    pub fn save(&self) {
        let mut list: Vec<&Track> = self.tracks.values().collect();
        list.sort_by(|a, b| a.path.cmp(&b.path));
        if let Ok(data) = serde_json::to_vec(&list) {
            let tmp = format!("{}.tmp", self.db_path);
            if std::fs::write(&tmp, data).is_ok() {
                let _ = std::fs::rename(&tmp, &self.db_path);
            }
        }
    }

    pub fn known(&self) -> HashMap<String, (f64, u64, bool)> {
        self.tracks.iter().map(|(k, t)| (k.clone(), (t.mtime, t.size, t.cover.is_some()))).collect()
    }

    /// Ergebnis eines Scans übernehmen. Aufgeräumt wird nur innerhalb der gelesenen Orte –
    /// Titel auf nicht eingehängten Laufwerken (NAS, USB) behalten Zähler und Lieblings-Status.
    pub fn merge(&mut self, r: ScanResult) -> (usize, usize) {
        let new = r.updated.len();
        for mut t in r.updated {
            if let Some(old) = self.tracks.get(&t.path) {
                t.added = old.added;
                t.plays = old.plays;
                t.lastplayed = old.lastplayed;
                t.loved = old.loved;
            }
            self.tracks.insert(t.path.clone(), t.finish());
        }
        for (p, c) in r.cover_updates {
            if let Some(t) = self.tracks.get_mut(&p) {
                t.cover = Some(c);
            }
        }
        let gone: Vec<String> = self
            .tracks
            .keys()
            .filter(|p| r.roots.iter().any(|root| p.starts_with(root.as_str())) && !r.seen.contains(*p))
            .cloned()
            .collect();
        for p in &gone {
            self.tracks.remove(p);
        }
        self.save();
        (new, gone.len())
    }

    pub fn add_file(&mut self, path: &str) -> Option<Track> {
        let (mt, size) = stat(Path::new(path))?;
        let mut t = make_track(path, mt, size, &self.cover_dir)?;
        if let Some(old) = self.tracks.get(path) {
            t.added = old.added;
            t.plays = old.plays;
            t.loved = old.loved;
        }
        let t = t.finish();
        self.tracks.insert(path.to_string(), t.clone());
        Some(t)
    }

    pub fn remove(&mut self, paths: &[String]) {
        for p in paths {
            self.tracks.remove(p);
        }
        self.save();
    }

    pub fn get(&self, p: &str) -> Option<Track> {
        self.tracks.get(p).cloned()
    }

    pub fn all(&self) -> Vec<Track> {
        self.tracks.values().cloned().collect()
    }

    pub fn tracks_in(&self, folder: &str) -> Vec<Track> {
        let root = format!("{}/", folder.trim_end_matches('/'));
        let mut v: Vec<Track> = self.tracks.values().filter(|t| t.path.starts_with(&root)).cloned().collect();
        v.sort_by(|a, b| a.path.cmp(&b.path));
        v
    }

    pub fn count_in(&self, folder: &str) -> usize {
        let root = format!("{}/", folder.trim_end_matches('/'));
        self.tracks.keys().filter(|p| p.starts_with(&root)).count()
    }

    pub fn albums(&self) -> Vec<Album> {
        let mut groups: HashMap<(String, String), Album> = HashMap::new();
        for t in self.tracks.values() {
            let key = (t.albumartist.to_lowercase(), t.album.to_lowercase());
            let g = groups.entry(key.clone()).or_insert_with(|| Album {
                key: format!("{}\u{1f}{}", key.0, key.1),
                album: t.album.clone(),
                artist: t.albumartist.clone(),
                year: String::new(),
                genre: String::new(),
                cover: None,
                added: 0.0,
                duration: 0.0,
                tracks: Vec::new(),
            });
            g.tracks.push(t.clone());
            if g.year.is_empty() {
                g.year = t.year.clone();
            }
            if g.genre.is_empty() {
                g.genre = t.genre.clone();
            }
            if g.cover.is_none() {
                g.cover = t.cover.clone();
            }
            g.added = g.added.max(t.added);
        }
        let mut out: Vec<Album> = groups.into_values().collect();
        for g in out.iter_mut() {
            g.tracks.sort_by(|a, b| {
                (a.disc.max(1), a.track, util::natkey(&a.path)).cmp(&(b.disc.max(1), b.track, util::natkey(&b.path)))
            });
            g.duration = g.tracks.iter().map(|t| t.duration).sum();
        }
        out.sort_by(|a, b| (sortkey(&a.artist), sortkey(&a.album)).cmp(&(sortkey(&b.artist), sortkey(&b.album))));
        out
    }

    pub fn artists(&self) -> Vec<String> {
        let mut m: HashMap<String, String> = HashMap::new();
        for t in self.tracks.values() {
            m.entry(t.albumartist.to_lowercase()).or_insert_with(|| t.albumartist.clone());
        }
        let mut v: Vec<String> = m.into_values().collect();
        v.sort_by_key(|s| sortkey(s));
        v
    }

    pub fn genres(&self) -> Vec<String> {
        let mut m: HashMap<String, String> = HashMap::new();
        for t in self.tracks.values().filter(|t| !t.genre.is_empty()) {
            m.entry(t.genre.to_lowercase()).or_insert_with(|| t.genre.clone());
        }
        let mut v: Vec<String> = m.into_values().collect();
        v.sort_by_key(|s| sortkey(s));
        v
    }

    pub fn cover_path(&self, name: &str) -> Option<String> {
        let p = Path::new(&self.cover_dir).join(name);
        p.exists().then(|| p.to_string_lossy().to_string())
    }

    pub fn mark_played(&mut self, path: &str) {
        if let Some(t) = self.tracks.get_mut(path) {
            t.plays += 1;
            t.lastplayed = util::now();
        }
    }

    pub fn set_loved(&mut self, path: &str, loved: bool) {
        if let Some(t) = self.tracks.get_mut(path) {
            t.loved = loved;
        }
        self.save();
    }

    /// Cover für ein Album setzen: als cover.jpg in den Original-Ordner (nur wenn dort keins liegt
    /// und der Ordner beschreibbar ist) und in den Cache.
    pub fn set_album_cover(&mut self, paths: &[String], data: &[u8], write_folder: bool) -> (Option<String>, Vec<String>) {
        let mut written = Vec::new();
        if write_folder {
            let mut folders: Vec<String> =
                paths.iter().filter_map(|p| Path::new(p).parent().map(|x| x.to_string_lossy().to_string())).collect();
            folders.sort();
            folders.dedup();
            for f in folders {
                if find_folder_cover(&f).is_some() {
                    continue; // Original nie überschreiben
                }
                let p = Path::new(&f).join(if util::is_png(data) { "cover.png" } else { "cover.jpg" });
                let tmp = p.with_extension("part");
                if std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, &p).is_ok() {
                    written.push(p.to_string_lossy().to_string());
                } else {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
        let name = store_cover(&self.cover_dir, data);
        for p in paths {
            if let Some(t) = self.tracks.get_mut(p) {
                t.cover = name.clone();
            }
        }
        self.save();
        (name, written)
    }
}
