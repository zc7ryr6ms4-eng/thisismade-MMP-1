//! Audio-CD lesen und importieren: cdparanoia (fehlerkorrigiert) → Encoder → Datei; Tags und Cover mit lofty.

use crate::util::{parse_discid_full, rip_target};
use gst::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

/// id, Name, Endung, Encoder-Kette, benötigte Elemente
pub const FORMATS: &[(&str, &str, &str, &str, &[&str])] = &[
    ("flac", "FLAC (verlustfrei)", "flac", "flacenc quality=8", &["flacenc"]),
    ("alac", "Apple Lossless (ALAC, .m4a)", "m4a", "avenc_alac ! mp4mux faststart=true", &["avenc_alac", "mp4mux"]),
    ("mp3", "MP3 320 kbit/s", "mp3",
     "lamemp3enc target=bitrate bitrate=320 cbr=true encoding-engine-quality=high ! xingmux ! id3v2mux",
     &["lamemp3enc", "xingmux", "id3v2mux"]),
    ("mp3v0", "MP3 VBR (V0)", "mp3",
     "lamemp3enc target=quality quality=0 encoding-engine-quality=high ! xingmux ! id3v2mux",
     &["lamemp3enc", "xingmux", "id3v2mux"]),
    ("aac", "AAC 256 kbit/s (.m4a)", "m4a", "fdkaacenc bitrate=256000 ! mp4mux faststart=true", &["fdkaacenc", "mp4mux"]),
    // Opus kennt nur 48 kHz – hier (und nur hier) wird zwangsläufig umgerechnet
    ("opus", "Opus 192 kbit/s (48 kHz)", "opus", "audioresample quality=10 ! opusenc bitrate=192000 ! oggmux",
     &["audioresample", "opusenc", "oggmux"]),
    ("ogg", "Ogg Vorbis (Qualität 7)", "ogg", "vorbisenc quality=0.7 ! oggmux", &["vorbisenc", "oggmux"]),
    ("wavpack", "WavPack (verlustfrei)", "wv", "wavpackenc", &["wavpackenc"]),
    ("wav", "WAV (unkomprimiert)", "wav", "wavenc", &["wavenc"]),
    ("aiff", "AIFF (unkomprimiert)", "aiff", "aiffmux", &["aiffmux"]),
];
pub const DEFAULT_FORMAT: &str = "flac";

fn has(n: &str) -> bool {
    gst::ElementFactory::find(n).is_some()
}

pub fn available_formats() -> Vec<(String, String)> {
    let (maj, min, _, _) = gst::version();
    FORMATS
        .iter()
        .filter(|f| f.4.iter().all(|e| has(e)))
        // wavpackenc in GStreamer 1.24 erzeugt nicht abspielbare Dateien
        .filter(|f| f.0 != "wavpack" || (maj, min) >= (1, 26))
        .map(|f| (f.0.to_string(), f.1.to_string()))
        .collect()
}

fn format(id: &str) -> &'static (&'static str, &'static str, &'static str, &'static str, &'static [&'static str]) {
    FORMATS.iter().find(|f| f.0 == id).unwrap_or(&FORMATS[0])
}

pub fn cd_source_name() -> Option<&'static str> {
    ["cdparanoiasrc", "cdiocddasrc"].into_iter().find(|n| has(n))
}

pub fn list_drives() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir("/dev")
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.starts_with("sr") && n[2..].chars().all(|c| c.is_ascii_digit()) && n.len() > 2)
                .map(|n| format!("/dev/{n}"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    if v.is_empty() && Path::new("/dev/cdrom").exists() {
        v.push("/dev/cdrom".into());
    }
    v
}

// ======================================================================= CD lesen
#[derive(Clone, Debug, Default)]
pub struct DiscTrack {
    pub number: u32,
    pub length_s: f64,
    pub title: String,
    pub artist: String,
    pub mb_recording: String,
}

#[derive(Clone, Debug, Default)]
pub struct DiscInfo {
    pub device: String,
    pub tracks: Vec<DiscTrack>,
    pub discid: Option<String>,
    pub toc: Option<String>,
    pub cd_album: String,
    pub cd_artist: String,
}

/// Blockierend (im Hintergrund aufrufen): Titel, Längen, MusicBrainz-Disc-ID.
pub fn read_disc(device: &str) -> Result<DiscInfo, String> {
    let src = cd_source_name().ok_or("Kein CD-Plugin installiert (gstreamer1.0-plugins-base: cdparanoia)")?;
    let pipe = gst::parse::launch(&format!("{src} name=src ! fakesink sync=false")).map_err(|e| e.to_string())?;
    let bin = pipe.clone().downcast::<gst::Bin>().map_err(|_| "Pipeline".to_string())?;
    if let Some(s) = bin.by_name("src") {
        if s.find_property("device").is_some() {
            s.set_property("device", device);
        }
    }
    let mut info = DiscInfo { device: device.to_string(), ..Default::default() };
    let mut full: Option<String> = None;
    let bus = pipe.bus().ok_or("Bus")?;
    let _ = pipe.set_state(gst::State::Paused);
    let start = std::time::Instant::now();
    let mut prerolled = false;
    let mut err = None;
    while start.elapsed() < Duration::from_secs(40) {
        let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(200)) else {
            if prerolled {
                break;
            }
            continue;
        };
        use gst::MessageView as MV;
        match msg.view() {
            MV::Error(e) => {
                err = Some(e.error().message().to_string());
                break;
            }
            MV::Tag(t) => {
                let tl = t.tags();
                if let Some(v) = tl.generic("musicbrainz-discid").and_then(|v| v.get::<String>().ok()) {
                    info.discid = Some(v);
                }
                if let Some(v) = tl.generic("musicbrainz-discid-full").and_then(|v| v.get::<String>().ok()) {
                    full = Some(v);
                }
                if let Some(v) = tl.get::<gst::tags::Album>() {
                    info.cd_album = v.get().to_string();
                }
                if let Some(v) = tl.get::<gst::tags::AlbumArtist>() {
                    info.cd_artist = v.get().to_string();
                }
            }
            MV::Toc(t) => {
                let (toc, _) = t.toc();
                let mut tracks = Vec::new();
                for (i, e) in toc.entries().iter().enumerate() {
                    let len = e.start_stop_times().map(|(a, b)| if b > a { (b - a) as f64 / 1e9 } else { 0.0 }).unwrap_or(0.0);
                    let title = e
                        .tags()
                        .and_then(|tl| tl.get::<gst::tags::Title>().map(|v| v.get().to_string()))
                        .unwrap_or_default();
                    tracks.push(DiscTrack { number: i as u32 + 1, length_s: len, title, ..Default::default() });
                }
                if !tracks.is_empty() {
                    info.tracks = tracks;
                }
            }
            MV::AsyncDone(_) => prerolled = true,
            _ => {}
        }
    }
    if info.tracks.is_empty() && err.is_none() {
        let fmt: gst::Format = unsafe { glib::translate::from_glib(gst::ffi::gst_format_get_by_nick(c"track".as_ptr())) };
        if let Some(v) = pipe.query_duration_generic(fmt) {
            let n = v.value();
            if n > 0 {
                info.tracks = (1..=n as u32).map(|i| DiscTrack { number: i, ..Default::default() }).collect();
            }
        }
    }
    let _ = pipe.set_state(gst::State::Null);
    info.toc = full.as_deref().and_then(parse_discid_full);
    if let Some(e) = err {
        return Err(e);
    }
    if info.tracks.is_empty() {
        return Err("Keine Audio-CD im Laufwerk".into());
    }
    Ok(info)
}

// ======================================================================= Tags schreiben
#[derive(Clone, Debug, Default)]
pub struct RipMeta {
    pub album: String,
    pub artist: String,
    pub year: String,
    pub genre: String,
    pub disc: u32,
    pub discs: u32,
    pub track_count: u32,
    pub mb_release: String,
}

/// Tags und Cover mit lofty schreiben – zuverlässig für FLAC, Ogg, Opus, MP3, M4A, WavPack, WAV, AIFF.
pub fn write_tags(path: &str, meta: &RipMeta, t: &DiscTrack, cover: Option<&[u8]>) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::file::FileType;
    use lofty::picture::{Picture, PictureType};
    use lofty::prelude::*;
    use lofty::tag::{ItemKey, Tag, TagType};

    let mut tf = lofty::probe::Probe::open(path)
        .and_then(|p| p.guess_file_type().map_err(Into::into))
        .and_then(|p| p.read())
        .map_err(|e| e.to_string())?;
    let mut types = vec![tf.primary_tag_type()];
    // WAV/AIFF: zusätzlich ID3v2 – dort passen auch Cover hinein
    if matches!(tf.file_type(), FileType::Wav | FileType::Aiff) && tf.supports_tag_type(TagType::Id3v2) {
        types.push(TagType::Id3v2);
    }
    for tt in types {
        if tf.tag(tt).is_none() {
            tf.insert_tag(Tag::new(tt));
        }
        let Some(tag) = tf.tag_mut(tt) else { continue };
        let artist = if t.artist.is_empty() { meta.artist.clone() } else { t.artist.clone() };
        if !t.title.is_empty() {
            tag.set_title(t.title.clone());
        }
        if !artist.is_empty() {
            tag.set_artist(artist);
        }
        if !meta.album.is_empty() {
            tag.set_album(meta.album.clone());
        }
        if !meta.genre.is_empty() {
            tag.set_genre(meta.genre.clone());
        }
        tag.set_track(t.number);
        if meta.track_count > 0 {
            tag.set_track_total(meta.track_count);
        }
        if meta.discs > 1 {
            tag.set_disk(meta.disc.max(1));
            tag.set_disk_total(meta.discs);
        }
        if !meta.artist.is_empty() {
            tag.insert_text(ItemKey::AlbumArtist, meta.artist.clone());
        }
        if !meta.year.is_empty() {
            tag.insert_text(ItemKey::RecordingDate, meta.year.clone());
        }
        if !meta.mb_release.is_empty() {
            tag.insert_text(ItemKey::MusicBrainzReleaseId, meta.mb_release.clone());
        }
        if !t.mb_recording.is_empty() {
            tag.insert_text(ItemKey::MusicBrainzRecordingId, t.mb_recording.clone());
        }
        if let Some(c) = cover {
            if let Ok(mut pic) = Picture::from_reader(&mut &c[..]) {
                pic.set_pic_type(PictureType::CoverFront);
                tag.push_picture(pic);
            }
        }
    }
    tf.save_to_path(path, WriteOptions::default()).map_err(|e| e.to_string())
}

// ======================================================================= Rippen
pub type ProgressCb = Rc<dyn Fn(usize, f64, f64)>;
pub type TrackCb = Rc<dyn Fn(u32, String)>;
pub type FinishCb = Rc<dyn Fn(usize, String)>;

#[derive(Default)]
struct RipState {
    i: usize,
    ok: usize,
    pipe: Option<gst::Element>,
    guard: Option<gst::bus::BusWatchGuard>,
    timer: Option<glib::SourceId>,
    tmp: Option<String>,
    dest: Option<String>,
    cancelled: bool,
    running: bool,
}

pub struct Ripper {
    pub device: String,
    pub meta: RipMeta,
    pub tracks: Vec<DiscTrack>,
    pub fmt: String,
    pub base_dir: String,
    pub cover: Option<Vec<u8>>,
    pub paranoia: bool,
    /// anderes Quell-Element (nur für den Selbsttest ohne CD-Laufwerk)
    pub source: Option<String>,
    pub files: RefCell<Vec<String>>,
    pub tag_errors: RefCell<Vec<String>>,
    st: RefCell<RipState>,
    on_progress: RefCell<Option<ProgressCb>>,
    on_track: RefCell<Option<TrackCb>>,
    on_finish: RefCell<Option<FinishCb>>,
}

impl Ripper {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: String, meta: RipMeta, tracks: Vec<DiscTrack>, fmt: String, base_dir: String,
        cover: Option<Vec<u8>>, paranoia: bool, source: Option<String>,
    ) -> Rc<Ripper> {
        Rc::new(Ripper {
            device, meta, tracks, fmt, base_dir, cover, paranoia, source,
            files: RefCell::new(Vec::new()),
            tag_errors: RefCell::new(Vec::new()),
            st: RefCell::new(RipState::default()),
            on_progress: RefCell::new(None),
            on_track: RefCell::new(None),
            on_finish: RefCell::new(None),
        })
    }

    pub fn connect(&self, p: ProgressCb, t: TrackCb, f: FinishCb) {
        *self.on_progress.borrow_mut() = Some(p);
        *self.on_track.borrow_mut() = Some(t);
        *self.on_finish.borrow_mut() = Some(f);
    }

    pub fn running(&self) -> bool {
        self.st.borrow().running
    }

    fn finish(&self, msg: String) {
        self.st.borrow_mut().running = false;
        let ok = self.st.borrow().ok;
        let cb = self.on_finish.borrow().clone();
        if let Some(cb) = cb {
            cb(ok, msg);
        }
    }

    fn target(&self, t: &DiscTrack, ext: &str) -> String {
        rip_target(&self.base_dir, &self.meta.artist, &self.meta.album, self.meta.disc.max(1), self.meta.discs.max(1),
                   t.number, &t.title, ext)
    }

    pub fn start(self: &Rc<Self>) {
        if self.source.is_none() && cd_source_name().is_none() {
            self.finish("Kein CD-Plugin installiert".into());
            return;
        }
        {
            let mut st = self.st.borrow_mut();
            st.running = true;
            st.i = 0;
        }
        if let (Some(c), Some(t)) = (self.cover.as_ref(), self.tracks.first()) {
            let dest = self.target(t, "x");
            if let Some(folder) = Path::new(&dest).parent() {
                let _ = std::fs::create_dir_all(folder);
                let p = folder.join(if crate::util::is_png(c) { "cover.png" } else { "cover.jpg" });
                if !p.exists() {
                    let _ = std::fs::write(&p, c);
                }
            }
        }
        self.run_track();
    }

    pub fn cancel(self: &Rc<Self>) {
        self.st.borrow_mut().cancelled = true;
        self.cleanup(true);
        self.finish("Abgebrochen".into());
    }

    fn run_track(self: &Rc<Self>) {
        self.cleanup(false);
        let i = self.st.borrow().i;
        if self.st.borrow().cancelled {
            return;
        }
        if i >= self.tracks.len() {
            if let Some(cb) = self.on_progress.borrow().clone() {
                cb(self.tracks.len().saturating_sub(1), 1.0, 1.0);
            }
            self.finish(String::new());
            return;
        }
        let t = &self.tracks[i];
        let f = format(&self.fmt);
        let dest = self.target(t, f.2);
        if let Some(p) = Path::new(&dest).parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let tmp = format!("{dest}.part");
        let src = match &self.source {
            Some(s) => s.clone(),
            None => format!("{} name=src track={}", cd_source_name().unwrap_or("cdparanoiasrc"), t.number),
        };
        let desc = format!("{src} ! audioconvert ! {} ! filesink name=sink", f.3);
        let pipe = match gst::parse::launch(&desc) {
            Ok(p) => p,
            Err(e) => {
                self.finish(format!("Pipeline: {e}"));
                return;
            }
        };
        let bin = pipe.clone().downcast::<gst::Bin>().ok();
        if let Some(b) = &bin {
            if let Some(sink) = b.by_name("sink") {
                sink.set_property("location", tmp.as_str());
            }
            if let Some(s) = b.by_name("src") {
                if s.find_property("device").is_some() && !self.device.is_empty() {
                    s.set_property("device", self.device.as_str());
                }
                if s.find_property("paranoia-mode").is_some() {
                    s.set_property_from_str("paranoia-mode", if self.paranoia { "fragment+overlap+scratch+repair" } else { "disable" });
                }
                if self.paranoia && s.find_property("read-speed").is_some() {
                    s.set_property("read-speed", 8i32);
                }
            }
        }
        let weak = Rc::downgrade(self);
        let guard = pipe.bus().and_then(|bus| {
            bus.add_watch_local(move |_b, msg| {
                if let Some(r) = weak.upgrade() {
                    r.on_msg(msg);
                }
                glib::ControlFlow::Continue
            })
            .ok()
        });
        let _ = pipe.set_state(gst::State::Playing);
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local(Duration::from_millis(250), move || {
            let Some(r) = weak.upgrade() else { return glib::ControlFlow::Break };
            r.poll();
            glib::ControlFlow::Continue
        });
        let mut st = self.st.borrow_mut();
        st.pipe = Some(pipe);
        st.guard = guard;
        st.timer = Some(timer);
        st.tmp = Some(tmp);
        st.dest = Some(dest);
    }

    fn poll(&self) {
        let (i, pipe) = {
            let st = self.st.borrow();
            (st.i, st.pipe.clone())
        };
        let Some(pipe) = pipe else { return };
        let pos = pipe.query_position::<gst::ClockTime>().map(|t| t.nseconds() as f64).unwrap_or(0.0);
        let dur = pipe.query_duration::<gst::ClockTime>().map(|t| t.nseconds() as f64).unwrap_or(0.0);
        let frac = if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) } else { 0.0 };
        let total = (i as f64 + frac) / self.tracks.len().max(1) as f64;
        if let Some(cb) = self.on_progress.borrow().clone() {
            cb(i, frac, total);
        }
    }

    fn on_msg(self: &Rc<Self>, msg: &gst::Message) {
        use gst::MessageView as MV;
        match msg.view() {
            MV::Eos(_) => {
                let (i, tmp, dest) = {
                    let st = self.st.borrow();
                    (st.i, st.tmp.clone(), st.dest.clone())
                };
                if let Some(p) = self.st.borrow().pipe.as_ref() {
                    let _ = p.set_state(gst::State::Null);
                }
                let (Some(tmp), Some(dest)) = (tmp, dest) else { return };
                let t = self.tracks[i].clone();
                if let Err(e) = std::fs::rename(&tmp, &dest) {
                    self.cleanup(true);
                    self.finish(e.to_string());
                    return;
                }
                if let Err(e) = write_tags(&dest, &self.meta, &t, self.cover.as_deref()) {
                    eprintln!("thisismade MMP-1: Tags ({}): {e}", self.fmt);
                    self.tag_errors.borrow_mut().push(e);
                }
                {
                    let mut st = self.st.borrow_mut();
                    st.ok += 1;
                    st.tmp = None;
                    st.i += 1;
                }
                self.files.borrow_mut().push(dest.clone());
                if let Some(cb) = self.on_track.borrow().clone() {
                    cb(t.number, dest);
                }
                let r = self.clone();
                glib::idle_add_local_once(move || r.run_track());
            }
            MV::Error(e) => {
                let i = self.st.borrow().i;
                self.cleanup(true);
                self.finish(format!("Titel {}: {}", self.tracks.get(i).map(|t| t.number).unwrap_or(0), e.error().message()));
            }
            _ => {}
        }
    }

    fn cleanup(&self, remove_tmp: bool) {
        let mut st = self.st.borrow_mut();
        if let Some(t) = st.timer.take() {
            t.remove();
        }
        st.guard = None;
        if let Some(p) = st.pipe.take() {
            let _ = p.set_state(gst::State::Null);
        }
        if remove_tmp {
            if let Some(t) = st.tmp.take() {
                let _ = std::fs::remove_file(t);
            }
        }
    }
}

/// CD auswerfen (über GIO, sonst mit dem Programm eject).
pub fn eject(device: &str) {
    use gtk::gio;
    use gtk::gio::prelude::*;
    let mon = gio::VolumeMonitor::get();
    for d in mon.connected_drives() {
        if d.identifier("unix-device").as_deref() == Some(device) && d.can_eject() {
            d.eject_with_operation(gio::MountUnmountFlags::NONE, gio::MountOperation::NONE, gio::Cancellable::NONE, |_| {});
            return;
        }
    }
    let _ = gio::Subprocess::newv(&[std::ffi::OsStr::new("eject"), std::ffi::OsStr::new(device)], gio::SubprocessFlags::NONE);
}
