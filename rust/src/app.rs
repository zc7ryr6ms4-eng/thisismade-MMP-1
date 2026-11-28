//! thisismade MMP-1 (Rust) – Anwendung: Warteschlange, Einstellungen, Orte (max. 40), Cover-Automatik, CD, Selbsttest.

use crate::engine::{Engine, Event, PlayState};
use crate::library::{Album, Library, Track};
use crate::mpris::Mpris;
use crate::ripper::{self, DiscInfo, DiscTrack, RipMeta, Ripper};
use crate::ui::Ui;
use crate::util::{self, APP_SLUG, MAX_LOCATIONS};
use crate::{lcd, net};
use adw::prelude::*;
use gtk::{gio, glib};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const VS_MIN: i32 = 50;
pub const VS_MAX: i32 = 150;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Last {
    pub path: String,
    pub pos: i64,
    pub queue: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub locations: Vec<String>,
    pub volume: i32,
    pub repeat: i32,
    pub shuffle: bool,
    pub keylock: bool,
    pub remain: bool,
    pub import_format: String,
    pub import_dir: String,
    pub import_paranoia: bool,
    pub import_eject: bool,
    pub import_cover: bool,
    pub auto_covers: bool,
    pub covers_to_folder: bool,
    pub cover_tried: HashMap<String, f64>,
    pub playlists: BTreeMap<String, Vec<String>>,
    pub cues: HashMap<String, [Option<i64>; 3]>,
    pub last: Option<Last>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            locations: Vec::new(),
            volume: 100, // 100 % = bit-perfect
            repeat: 0,
            shuffle: false,
            keylock: false,
            remain: false,
            import_format: ripper::DEFAULT_FORMAT.into(),
            import_dir: String::new(),
            import_paranoia: true,
            import_eject: true,
            import_cover: true,
            auto_covers: true,
            covers_to_folder: true,
            cover_tried: HashMap::new(),
            playlists: BTreeMap::new(),
            cues: HashMap::new(),
            last: None,
        }
    }
}

/// Gelesene Audio-CD mit bearbeitbaren Album-Daten.
#[derive(Clone, Default)]
pub struct CdState {
    pub info: DiscInfo,
    pub meta: RipMeta,
    pub cover: Option<Vec<u8>>,
}

pub struct CurrentInfo {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub uri: String,
    pub track: u32,
    pub art_url: Option<String>,
}

pub fn config_dir() -> String {
    let d = glib::user_config_dir().join(APP_SLUG);
    let _ = std::fs::create_dir_all(&d);
    d.to_string_lossy().to_string()
}

pub fn data_dir() -> String {
    let d = glib::user_data_dir().join(APP_SLUG);
    let _ = std::fs::create_dir_all(&d);
    d.to_string_lossy().to_string()
}

pub fn cache_dir() -> String {
    let d = glib::user_cache_dir().join(APP_SLUG);
    let _ = std::fs::create_dir_all(&d);
    d.to_string_lossy().to_string()
}

pub fn music_dir() -> String {
    if let Some(d) = glib::user_special_dir(glib::UserDirectory::Music) {
        if d.is_dir() {
            return d.to_string_lossy().to_string();
        }
    }
    for n in ["Musik", "Music"] {
        let p = glib::home_dir().join(n);
        if p.is_dir() {
            return p.to_string_lossy().to_string();
        }
    }
    glib::home_dir().to_string_lossy().to_string()
}

fn mono() -> f64 {
    glib::monotonic_time() as f64 / 1e6
}

pub struct App {
    pub gapp: adw::Application,
    pub engine: Rc<Engine>,
    pub lib: RefCell<Library>,
    pub settings: RefCell<Settings>,
    pub queue: RefCell<Vec<Track>>,
    order: RefCell<Vec<usize>>,
    opos: Cell<usize>,
    index: Cell<i64>,
    next_round: RefCell<Option<Vec<usize>>>,
    prepared: Cell<Option<usize>>,
    tempo: Cell<i32>,
    vu: Cell<[f64; 2]>,
    vu_target: Cell<[f64; 2]>,
    peaks: Cell<[f64; 2]>,
    peak_t: Cell<[f64; 2]>,
    msg: RefCell<(String, f64)>,
    inhibit: Cell<u32>,
    errors: Cell<u32>,
    played_marked: RefCell<Option<String>>,
    pub cd: RefCell<Option<CdState>>,
    scan_progress: Arc<AtomicUsize>,
    scan_cancel: Arc<AtomicBool>,
    scanning: Cell<bool>,
    rescan_pending: Cell<bool>,
    covers_running: Cell<bool>,
    codec_asked: RefCell<HashSet<String>>,
    pub ui: OnceCell<Ui>,
    mpris: RefCell<Option<Rc<Mpris>>>,
    pub exit_code: Cell<i32>,
    pub selftest: Option<String>,
    st: RefCell<serde_json::Map<String, serde_json::Value>>,
    st_levels: Cell<u32>,
    scan_waiter: RefCell<Option<Box<dyn FnOnce()>>>,
    st_ripper: RefCell<Option<Rc<Ripper>>>,
}

impl App {
    pub fn new(gapp: adw::Application, engine: Rc<Engine>) -> Rc<App> {
        let lib = Library::open(format!("{}/library.json", data_dir()), format!("{}/covers", cache_dir()));
        Rc::new(App {
            gapp,
            engine,
            lib: RefCell::new(lib),
            settings: RefCell::new(Settings::default()),
            queue: RefCell::new(Vec::new()),
            order: RefCell::new(Vec::new()),
            opos: Cell::new(0),
            index: Cell::new(-1),
            next_round: RefCell::new(None),
            prepared: Cell::new(None),
            tempo: Cell::new(100),
            vu: Cell::new([0.0; 2]),
            vu_target: Cell::new([0.0; 2]),
            peaks: Cell::new([0.0; 2]),
            peak_t: Cell::new([0.0; 2]),
            msg: RefCell::new((String::new(), 0.0)),
            inhibit: Cell::new(0),
            errors: Cell::new(0),
            played_marked: RefCell::new(None),
            cd: RefCell::new(None),
            scan_progress: Arc::new(AtomicUsize::new(0)),
            scan_cancel: Arc::new(AtomicBool::new(false)),
            scanning: Cell::new(false),
            rescan_pending: Cell::new(false),
            covers_running: Cell::new(false),
            codec_asked: RefCell::new(HashSet::new()),
            ui: OnceCell::new(),
            mpris: RefCell::new(None),
            exit_code: Cell::new(0),
            selftest: std::env::var("MMP1_SELFTEST").ok(),
            st: RefCell::new(serde_json::Map::new()),
            st_levels: Cell::new(0),
            scan_waiter: RefCell::new(None),
            st_ripper: RefCell::new(None),
        })
    }

    pub fn ui(&self) -> Option<&Ui> {
        self.ui.get()
    }

    // ================================================================ Lebenszyklus
    pub fn startup(self: &Rc<Self>) {
        adw::StyleManager::default().set_color_scheme(adw::ColorScheme::PreferLight);
        self.load_settings();
        let weak = Rc::downgrade(self);
        self.engine.set_handler(Rc::new(move |ev| {
            if let Some(a) = weak.upgrade() {
                a.on_engine(ev);
            }
        }));
        let (vol, keylock) = {
            let s = self.settings.borrow();
            (s.volume, s.keylock)
        };
        self.engine.set_volume((vol as f64 / 100.0).powi(2));
        self.engine.set_stretch(keylock);

        type Cb = fn(&Rc<App>);
        let actions: [(&str, Cb, &[&str]); 13] = [
            ("next", |a| a.next_track(), &["<Ctrl>Right"]),
            ("prev", |a| a.prev_track(true), &["<Ctrl>Left"]),
            ("stop", |a| a.stop(), &["<Ctrl>period"]),
            ("rescan", |a| a.rescan(), &["<Ctrl>r"]),
            ("add-location", |a| a.add_location_dialog(), &["<Ctrl>o"]),
            ("open-files", |a| a.open_files_dialog(), &["<Ctrl><Shift>o"]),
            ("preferences", |a| a.show_preferences(), &["<Ctrl>comma"]),
            ("find-covers", |a| a.find_missing_covers(true), &[]),
            ("about", |a| a.show_about(), &[]),
            ("shortcuts", |a| a.show_shortcuts(), &["F1"]),
            ("quit", |a| a.gapp.quit(), &["<Ctrl>q"]),
            ("search", |a| a.focus_search(), &["<Ctrl>f"]),
            ("cd", |a| a.show_view("cd", None), &["<Ctrl>d"]),
        ];
        for (name, cb, accels) in actions {
            let act = gio::SimpleAction::new(name, None);
            let a = self.clone();
            act.connect_activate(move |_, _| cb(&a));
            self.gapp.add_action(&act);
            if !accels.is_empty() {
                self.gapp.set_accels_for_action(&format!("app.{name}"), accels);
            }
        }
        if self.selftest.is_none() {
            *self.mpris.borrow_mut() = Some(Mpris::new(self));
        }
    }

    pub fn activate(self: &Rc<Self>) {
        if self.ui.get().is_none() {
            let ui = Ui::build(self);
            let _ = self.ui.set(ui);
            self.after_ui_built();
            if self.selftest.is_some() {
                let a = self.clone();
                glib::idle_add_local_once(move || a.selftest_start());
            } else {
                let a = self.clone();
                glib::idle_add_local_once(move || a.first_start());
            }
        }
        if let Some(u) = self.ui() {
            u.win.present();
        }
    }

    fn first_start(self: &Rc<Self>) {
        if self.settings.borrow().locations.is_empty() {
            let d = music_dir();
            if d != glib::home_dir().to_string_lossy() {
                self.settings.borrow_mut().locations.push(d);
                self.save_settings();
            }
        }
        self.refresh_all();
        self.restore_last();
        self.rescan();
    }

    pub fn open(self: &Rc<Self>, files: &[gio::File]) {
        self.activate();
        if files.iter().any(|f| f.uri().starts_with("cdda://")) {
            self.show_view("cd", None);
            return;
        }
        let paths: Vec<String> = files.iter().filter_map(|f| f.path()).map(|p| p.to_string_lossy().to_string()).collect();
        self.open_paths(&paths);
    }

    pub fn shutdown(&self) {
        if self.selftest.is_none() {
            self.remember_last();
            self.save_settings();
            self.lib.borrow().save();
        }
        self.scan_cancel.store(true, Ordering::Relaxed);
        self.engine.unload();
        if let Some(m) = self.mpris.borrow().as_ref() {
            m.close();
        }
    }

    pub fn on_mpris_ready(&self) {}

    pub fn mpris_raise(&self) {
        if let Some(u) = self.ui() {
            u.win.present();
        }
    }

    pub fn quit_app(&self) {
        self.gapp.quit();
    }

    // ================================================================ Einstellungen
    fn settings_path() -> String {
        format!("{}/settings.json", config_dir())
    }

    fn load_settings(&self) {
        if self.selftest.is_some() {
            return;
        }
        if let Ok(d) = std::fs::read(Self::settings_path()) {
            if let Ok(s) = serde_json::from_slice::<Settings>(&d) {
                *self.settings.borrow_mut() = s;
            }
        }
        self.settings.borrow_mut().locations.truncate(MAX_LOCATIONS);
    }

    pub fn save_settings(&self) {
        if self.selftest.is_some() {
            return;
        }
        let p = Self::settings_path();
        if let Ok(d) = serde_json::to_vec_pretty(&*self.settings.borrow()) {
            let tmp = format!("{p}.tmp");
            if std::fs::write(&tmp, d).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }

    fn remember_last(&self) {
        if let Some(t) = self.current() {
            if t.uri_override.is_none() {
                let q: Vec<String> = self.queue.borrow().iter().filter(|t| t.uri_override.is_none()).map(|t| t.path.clone()).take(2000).collect();
                self.settings.borrow_mut().last = Some(Last { path: t.path, pos: self.engine.position(), queue: q });
            }
        }
    }

    fn restore_last(self: &Rc<Self>) {
        let Some(last) = self.settings.borrow().last.clone() else { return };
        let tracks: Vec<Track> = {
            let lib = self.lib.borrow();
            last.queue.iter().filter_map(|p| lib.get(p)).collect()
        };
        if tracks.is_empty() {
            return;
        }
        let idx = tracks.iter().position(|t| t.path == last.path).unwrap_or(0);
        self.set_queue(tracks, idx, false, last.pos);
    }

    // ================================================================ Orte (max. 40)
    pub fn locations(&self) -> Vec<String> {
        self.settings.borrow().locations.clone()
    }

    pub fn add_location(self: &Rc<Self>, path: &str) -> bool {
        let path = path.trim_end_matches('/').to_string();
        {
            let s = self.settings.borrow();
            if s.locations.contains(&path) {
                drop(s);
                self.toast("Ort ist schon in der Mediathek");
                return false;
            }
            if s.locations.len() >= MAX_LOCATIONS {
                drop(s);
                self.toast(&format!("Höchstens {MAX_LOCATIONS} Orte möglich"));
                return false;
            }
        }
        self.settings.borrow_mut().locations.push(path);
        self.save_settings();
        self.refresh_sidebar();
        self.rescan();
        true
    }

    pub fn remove_location(self: &Rc<Self>, path: &str) {
        self.settings.borrow_mut().locations.retain(|p| p != path);
        self.save_settings();
        let others: Vec<String> = self.locations().iter().map(|p| format!("{}/", p.trim_end_matches('/'))).collect();
        let gone: Vec<String> = self
            .lib
            .borrow()
            .tracks_in(path)
            .into_iter()
            .map(|t| t.path)
            .filter(|p| !others.iter().any(|o| p.starts_with(o.as_str())))
            .collect();
        self.lib.borrow_mut().remove(&gone);
        self.refresh_all();
    }

    pub fn rescan(self: &Rc<Self>) {
        let locs: Vec<String> = self.locations().into_iter().filter(|p| std::path::Path::new(p).is_dir()).collect();
        if locs.is_empty() {
            self.set_scan_status(None);
            if let Some(w) = self.scan_waiter.borrow_mut().take() {
                w();
            }
            return;
        }
        if self.scanning.get() {
            self.rescan_pending.set(true); // z. B. mehrere Orte auf einmal hinzugefügt
            return;
        }
        self.scanning.set(true);
        self.scan_progress.store(0, Ordering::Relaxed);
        self.scan_cancel.store(false, Ordering::Relaxed);
        self.set_scan_status(Some("Mediathek wird gelesen …".into()));
        let known = self.lib.borrow().known();
        let cover_dir = self.lib.borrow().cover_dir.clone();
        let (prog, cancel) = (self.scan_progress.clone(), self.scan_cancel.clone());
        let a = self.clone();
        let poll = glib::timeout_add_local(Duration::from_millis(300), move || {
            if !a.scanning.get() {
                return glib::ControlFlow::Break;
            }
            let n = a.scan_progress.load(Ordering::Relaxed);
            a.set_scan_status(Some(format!("Mediathek wird gelesen … {n} Titel")));
            glib::ControlFlow::Continue
        });
        let a = self.clone();
        glib::spawn_future_local(async move {
            let res = gio::spawn_blocking(move || crate::library::scan(locs, known, cover_dir, prog, cancel)).await;
            let _ = poll;
            a.scanning.set(false);
            if let Ok(r) = res {
                let (new, removed) = a.lib.borrow_mut().merge(r);
                a.scan_done(new, removed);
            }
        });
    }

    fn scan_done(self: &Rc<Self>, new: usize, removed: usize) {
        if self.rescan_pending.replace(false) {
            self.refresh_all();
            let a = self.clone();
            glib::idle_add_local_once(move || a.rescan());
            return;
        }
        self.set_scan_status(None);
        self.refresh_all();
        if new > 0 || removed > 0 {
            self.toast(&format!("Mediathek aktualisiert: {new} neu, {removed} entfernt"));
        }
        if self.settings.borrow().auto_covers {
            self.find_missing_covers(false);
        }
        if let Some(w) = self.scan_waiter.borrow_mut().take() {
            w();
        }
    }

    /// Dateien/Ordner/Playlists direkt abspielen (auch außerhalb der Orte).
    pub fn open_paths(self: &Rc<Self>, paths: &[String]) {
        let mut files = Vec::new();
        for p in paths {
            let pp = std::path::Path::new(p);
            if pp.is_dir() {
                let mut stack = vec![pp.to_path_buf()];
                while let Some(d) = stack.pop() {
                    if let Ok(rd) = std::fs::read_dir(&d) {
                        let mut v: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
                        v.sort();
                        for x in v.into_iter().rev() {
                            if x.is_dir() {
                                stack.push(x);
                            } else if util::is_audio(&x.to_string_lossy()) {
                                files.push(x.to_string_lossy().to_string());
                            }
                        }
                    }
                }
            } else if util::PLAYLIST_EXT.contains(&util::ext_of(p).as_str()) {
                files.extend(util::parse_m3u(p).into_iter().filter(|x| std::path::Path::new(x).is_file()));
            } else if pp.is_file() {
                files.push(p.clone());
            }
        }
        let mut tracks = Vec::new();
        for f in files {
            let t = self.lib.borrow().get(&f);
            let t = match t {
                Some(t) => Some(t),
                None => self.lib.borrow_mut().add_file(&f),
            };
            if let Some(t) = t {
                tracks.push(t);
            }
        }
        if !tracks.is_empty() {
            self.lib.borrow().save();
            self.set_queue(tracks, 0, true, 0);
            self.refresh_all();
        }
    }

    pub fn open_uris(self: &Rc<Self>, uris: &[String]) {
        if uris.iter().any(|u| u.starts_with("cdda://")) {
            self.show_view("cd", None);
        }
        let paths: Vec<String> = uris.iter().filter_map(|u| util::uri_to_path(u)).collect();
        self.open_paths(&paths);
    }

    // ================================================================ Cover aus dem Internet
    pub fn find_missing_covers(self: &Rc<Self>, force: bool) {
        if self.covers_running.get() {
            return;
        }
        let now = util::now();
        let todo: Vec<(String, String, String, Vec<String>)> = {
            let tried = self.settings.borrow().cover_tried.clone();
            self.lib
                .borrow()
                .albums()
                .into_iter()
                .filter(|a| a.cover.is_none() && !a.album.starts_with("Unbekannt"))
                .filter(|a| force || now - tried.get(&a.key).copied().unwrap_or(0.0) > 14.0 * 86400.0)
                .map(|a| (a.key, a.artist, a.album, a.tracks.into_iter().map(|t| t.path).collect()))
                .collect()
        };
        if todo.is_empty() {
            if force {
                self.toast("Alle Alben haben ein Cover");
            }
            return;
        }
        self.covers_running.set(true);
        let total = todo.len();
        let done = Arc::new(AtomicUsize::new(0));
        self.set_cover_status(Some(format!("Suche Cover … 0/{total}")));
        let d2 = done.clone();
        let a = self.clone();
        glib::timeout_add_local(Duration::from_millis(500), move || {
            if !a.covers_running.get() {
                return glib::ControlFlow::Break;
            }
            a.set_cover_status(Some(format!("Suche Cover … {}/{total}", d2.load(Ordering::Relaxed))));
            glib::ControlFlow::Continue
        });
        let a = self.clone();
        glib::spawn_future_local(async move {
            let res = gio::spawn_blocking(move || {
                let mut out = Vec::new();
                for (key, artist, album, paths) in todo {
                    let data = net::find_and_fetch(&artist, &album);
                    done.fetch_add(1, Ordering::Relaxed);
                    out.push((key, paths, data));
                }
                out
            })
            .await;
            a.covers_running.set(false);
            a.set_cover_status(None);
            let mut found = 0;
            if let Ok(list) = res {
                let to_folder = a.settings.borrow().covers_to_folder;
                for (key, paths, data) in list {
                    a.settings.borrow_mut().cover_tried.insert(key, util::now());
                    if let Some(d) = data {
                        a.lib.borrow_mut().set_album_cover(&paths, &d, to_folder);
                        found += 1;
                    }
                }
                a.save_settings();
                if found > 0 {
                    a.toast(&format!("{found} von {total} fehlenden Covern gefunden und eingesetzt"));
                    a.album_cover_changed();
                }
            }
        });
    }

    // ================================================================ Warteschlange
    pub fn has_tracks(&self) -> bool {
        !self.queue.borrow().is_empty()
    }

    pub fn index(&self) -> i64 {
        self.index.get()
    }

    pub fn current(&self) -> Option<Track> {
        let i = self.index.get();
        if i < 0 {
            return None;
        }
        self.queue.borrow().get(i as usize).cloned()
    }

    pub fn current_info(&self) -> Option<CurrentInfo> {
        let t = self.current()?;
        let art_url = t.cover.as_ref().and_then(|c| self.lib.borrow().cover_path(c)).map(|p| util::path_to_uri(&p));
        Some(CurrentInfo {
            title: t.title.clone(),
            artist: Some(t.artist.clone()),
            album: Some(t.album.clone()),
            uri: t.uri(),
            track: t.track,
            art_url,
        })
    }

    pub fn repeat_mode(&self) -> i32 {
        self.settings.borrow().repeat
    }
    pub fn shuffle_on(&self) -> bool {
        self.settings.borrow().shuffle
    }
    pub fn tempo(&self) -> i32 {
        self.tempo.get()
    }
    pub fn volume_pct(&self) -> i32 {
        self.settings.borrow().volume
    }

    pub fn set_queue(self: &Rc<Self>, tracks: Vec<Track>, start: usize, play: bool, start_ns: i64) {
        *self.queue.borrow_mut() = tracks;
        self.make_order(start);
        if self.has_tracks() {
            self.play_index(start, play, start_ns);
        }
        self.track_changed_ui();
    }

    fn make_order(&self, keep: usize) {
        *self.next_round.borrow_mut() = None;
        let n = self.queue.borrow().len();
        let mut order: Vec<usize> = (0..n).collect();
        if self.settings.borrow().shuffle && n > 1 {
            shuffle(&mut order);
            if let Some(p) = order.iter().position(|x| *x == keep) {
                order.remove(p);
                order.insert(0, keep);
            }
        }
        self.opos.set(order.iter().position(|x| *x == keep).unwrap_or(0));
        *self.order.borrow_mut() = order;
    }

    /// Nächster Index – ohne Seiteneffekt auf die laufende Reihenfolge.
    fn next_in_order(&self, wrap: bool) -> Option<usize> {
        let order = self.order.borrow();
        if order.is_empty() {
            return None;
        }
        if self.settings.borrow().repeat == 2 {
            return Some(self.index.get().max(0) as usize);
        }
        let p = self.opos.get() + 1;
        if p >= order.len() {
            if !wrap {
                return None;
            }
            if self.settings.borrow().shuffle && order.len() > 1 {
                let mut nr = self.next_round.borrow_mut();
                if nr.is_none() {
                    let mut v = order.clone();
                    shuffle(&mut v);
                    if v[0] as i64 == self.index.get() {
                        v.rotate_left(1);
                    }
                    *nr = Some(v);
                }
                return nr.as_ref().map(|v| v[0]);
            }
            return Some(order[0]);
        }
        Some(order[p])
    }

    fn advance_to(&self, nxt: usize) {
        let nr = self.next_round.borrow_mut().take();
        if let Some(v) = nr {
            if v[0] == nxt && self.opos.get() + 1 >= self.order.borrow().len() {
                *self.order.borrow_mut() = v;
            }
        }
        if let Some(p) = self.order.borrow().iter().position(|x| *x == nxt) {
            self.opos.set(p);
        }
    }

    fn prepare_next(&self) {
        let nxt = self.next_in_order(self.settings.borrow().repeat == 1);
        self.prepared.set(nxt);
        let uri = nxt.and_then(|i| self.queue.borrow().get(i).map(|t| t.uri()));
        self.engine.set_next_uri(uri.filter(|u| !u.starts_with("cdda://")));
    }

    pub fn play_index(self: &Rc<Self>, i: usize, play: bool, start_ns: i64) {
        let Some(t) = self.queue.borrow().get(i).cloned() else { return };
        self.index.set(i as i64);
        self.advance_to(i);
        *self.played_marked.borrow_mut() = None;
        self.engine.load(&t.uri(), play, start_ns);
        self.prepare_next();
        self.after_track_change();
    }

    fn after_track_change(self: &Rc<Self>) {
        self.track_changed_ui();
        self.mpris_changed(&["Metadata", "PlaybackStatus", "CanGoNext", "CanGoPrevious", "CanPlay"]);
    }

    pub fn play(self: &Rc<Self>) {
        if !self.has_tracks() {
            return;
        }
        if self.index.get() < 0 {
            let first = self.order.borrow().first().copied().unwrap_or(0);
            self.play_index(first, true, 0);
        } else {
            self.engine.play();
        }
    }

    pub fn pause(&self) {
        self.engine.pause();
    }

    pub fn play_pause(self: &Rc<Self>) {
        if self.engine.state() == PlayState::Playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn stop(&self) {
        self.engine.stop();
    }

    pub fn next_track(self: &Rc<Self>) {
        if let Some(n) = self.next_in_order(true) {
            self.play_index(n, self.engine.state() != PlayState::Paused, 0);
        }
    }

    pub fn prev_track(self: &Rc<Self>, force: bool) {
        if !force && self.engine.position() > 3_000_000_000 {
            self.seek_to(0);
            return;
        }
        let p = {
            let order = self.order.borrow();
            if order.is_empty() {
                return;
            }
            let p = if self.opos.get() > 0 { self.opos.get() - 1 } else { order.len() - 1 };
            order[p]
        };
        self.play_index(p, self.engine.state() != PlayState::Paused, 0);
    }

    pub fn seek_to(&self, ns: i64) {
        self.engine.seek(ns);
        if let Some(m) = self.mpris.borrow().as_ref() {
            m.seeked(self.engine.position());
        }
    }

    pub fn seek_relative(&self, delta_ns: f64) {
        self.seek_to((self.engine.position() as f64 + delta_ns).max(0.0) as i64);
    }

    pub fn set_repeat(&self, r: i32) {
        self.settings.borrow_mut().repeat = r.rem_euclid(3);
        self.prepare_next();
        self.mpris_changed(&["LoopStatus"]);
        self.modes_changed();
    }

    pub fn cycle_repeat(&self) {
        self.set_repeat(self.repeat_mode() + 1);
    }

    pub fn set_shuffle(&self, on: bool) {
        self.settings.borrow_mut().shuffle = on;
        self.make_order(self.index.get().max(0) as usize);
        self.prepare_next();
        self.mpris_changed(&["Shuffle"]);
        self.modes_changed();
    }

    pub fn set_keylock(&self, on: bool) {
        self.settings.borrow_mut().keylock = on;
        self.engine.set_stretch(on);
        self.modes_changed();
    }

    pub fn set_varispeed(&self, v: i32) {
        let v = v.clamp(VS_MIN, VS_MAX);
        if v == self.tempo.get() {
            return;
        }
        self.tempo.set(v);
        self.engine.set_rate(v as f64 / 100.0);
        self.prepare_next();
        self.mpris_changed(&["Rate"]);
        self.modes_changed();
    }

    pub fn set_level(&self, v: i32) {
        let v = v.clamp(0, 100);
        self.settings.borrow_mut().volume = v;
        self.engine.set_volume((v as f64 / 100.0).powi(2)); // 100 % = 1.0 = bit-perfect
        self.mpris_changed(&["Volume"]);
        if let Some(u) = self.ui() {
            if (u.vol.value() - v as f64).abs() > 0.5 {
                u.vol.set_value(v as f64);
            }
        }
        self.modes_changed();
    }

    // Memory-Cues A/B/C wie beim CDP-2 (pro Titel gespeichert)
    pub fn cues(&self) -> [Option<i64>; 3] {
        let Some(t) = self.current() else { return [None; 3] };
        self.settings.borrow().cues.get(&t.uri()).copied().unwrap_or([None; 3])
    }

    fn store_cues(&self, c: [Option<i64>; 3]) {
        if let Some(t) = self.current() {
            let mut s = self.settings.borrow_mut();
            if c.iter().any(|x| x.is_some()) {
                s.cues.insert(t.uri(), c);
            } else {
                s.cues.remove(&t.uri());
            }
        }
    }

    pub fn cue_press(&self, i: usize) {
        if self.current().is_none() {
            return;
        }
        let mut c = self.cues();
        match c[i] {
            None => {
                c[i] = Some(self.engine.position());
                self.store_cues(c);
                self.flash(&format!("SEt {}", ['A', 'b', 'C'][i]), 0.8);
            }
            Some(ns) => {
                self.seek_to(ns);
                if self.engine.state() != PlayState::Playing {
                    self.engine.play();
                }
            }
        }
        self.modes_changed();
    }

    pub fn cue_clear(&self, i: usize) {
        if self.current().is_some() {
            let mut c = self.cues();
            c[i] = None;
            self.store_cues(c);
            self.flash(&format!("CLr {}", ['A', 'b', 'C'][i]), 0.8);
            self.modes_changed();
        }
    }

    // ================================================================ Engine-Ereignisse
    fn on_engine(self: &Rc<Self>, ev: Event) {
        match ev {
            Event::StateChanged => {
                let playing = self.engine.state() == PlayState::Playing;
                if playing && self.inhibit.get() == 0 {
                    if let Some(u) = self.ui() {
                        let c = self.gapp.inhibit(Some(&u.win), gtk::ApplicationInhibitFlags::SUSPEND, Some("Musik läuft"));
                        self.inhibit.set(c);
                    }
                } else if !playing && self.inhibit.get() != 0 {
                    self.gapp.uninhibit(self.inhibit.get());
                    self.inhibit.set(0);
                }
                if playing {
                    self.errors.set(0);
                }
                self.mpris_changed(&["PlaybackStatus", "Metadata"]);
                self.state_changed_ui();
            }
            Event::TagsChanged => self.display_changed(),
            Event::DurationChanged => self.mpris_changed(&["Metadata"]),
            Event::Eos => {
                let nxt = self.next_in_order(self.repeat_mode() == 1);
                match nxt {
                    Some(n) => self.play_index(n, true, 0),
                    None => {
                        self.engine.stop();
                        if let Some(f) = self.order.borrow().first().copied() {
                            self.index.set(f as i64);
                            self.opos.set(0);
                        }
                        self.after_track_change();
                    }
                }
            }
            Event::GaplessAdvance => {
                if let Some(n) = self.prepared.get() {
                    self.index.set(n as i64);
                    self.advance_to(n);
                }
                *self.played_marked.borrow_mut() = None;
                self.prepare_next();
                self.after_track_change();
            }
            Event::Error(text) => {
                self.errors.set(self.errors.get() + 1);
                if self.selftest.is_some() {
                    let mut m = self.st.borrow_mut();
                    let e = m.entry("errors").or_insert_with(|| serde_json::json!([]));
                    if let Some(arr) = e.as_array_mut() {
                        arr.push(serde_json::Value::String(text.clone()));
                    }
                }
                self.toast(&format!("Kann nicht abspielen: {text}"));
                self.flash("Err", 1.2);
                let n = self.queue.borrow().len() as u32;
                if n > 1 && self.errors.get() < n.min(5) {
                    let a = self.clone();
                    glib::timeout_add_local_once(Duration::from_millis(400), move || a.next_track());
                }
            }
            Event::MissingCodec(desc) => {
                if self.codec_asked.borrow_mut().insert(desc.clone()) {
                    self.toast(&format!("Codec fehlt: {desc} – bitte über „Software“ nachinstallieren"));
                }
            }
            Event::Level(l, r) => {
                self.vu_target.set([l, r]);
                self.st_levels.set(self.st_levels.get() + 1);
            }
            Event::Seeked(_) => {}
        }
    }

    /// Pegel-Ballistik wie beim CDP-2; liefert true, solange sich etwas bewegt.
    pub fn animate(&self, dt: f64) -> bool {
        let now = mono();
        let playing = self.engine.state() == PlayState::Playing;
        let (mut vu, tgt, mut pk, mut pt) = (self.vu.get(), self.vu_target.get(), self.peaks.get(), self.peak_t.get());
        let mut busy = false;
        for i in 0..2 {
            let t = if playing { tgt[i] } else { 0.0 };
            vu[i] = if t > vu[i] { t } else { t.max(vu[i] - dt * 1.6) };
            if vu[i] >= pk[i] {
                pk[i] = vu[i];
                pt[i] = now;
            } else if now - pt[i] > 1.2 {
                pk[i] = (pk[i] - dt * 0.8).max(0.0);
            }
            busy |= vu[i] > 0.001 || pk[i] > 0.001;
        }
        self.vu.set(vu);
        self.peaks.set(pk);
        self.peak_t.set(pt);
        if let Some(t) = self.current() {
            if t.uri_override.is_none() && playing && self.played_marked.borrow().as_deref() != Some(t.path.as_str()) {
                let pos = self.engine.position() as f64 / 1e9;
                if pos > 30f64.min(if t.duration > 0.0 { t.duration / 2.0 } else { 30.0 }) {
                    *self.played_marked.borrow_mut() = Some(t.path.clone());
                    self.lib.borrow_mut().mark_played(&t.path);
                }
            }
        }
        busy || playing
    }

    pub fn flash(&self, text: &str, secs: f64) {
        *self.msg.borrow_mut() = (text.to_string(), mono() + secs);
    }

    pub fn display_state(&self) -> lcd::DisplayState {
        let t = self.current();
        let has = self.has_tracks();
        let pos = self.engine.position();
        let mut dur = self.engine.duration();
        if dur <= 0 {
            dur = t.as_ref().map(|t| (t.duration * 1e9) as i64).unwrap_or(0);
        }
        let remain = self.settings.borrow().remain;
        let secs = (if remain && dur > 0 { dur - pos } else { pos } as f64 / 1e9).max(0.0) as i64;
        let (m, s) = ((secs / 60).min(999), secs % 60);
        let tags = self.engine.tags();
        let title = t.as_ref().map(|t| t.title.clone()).filter(|s| !s.is_empty()).or(tags.title).unwrap_or_default();
        let artist = t.as_ref().map(|t| t.artist.clone()).filter(|s| !s.is_empty()).or(tags.artist).unwrap_or_default();
        let line = if !artist.is_empty() && !title.is_empty() { format!("{artist} – {title}") } else { format!("{artist}{title}") };
        let mut res = if self.engine.state() != PlayState::Stopped { self.engine.resolution() } else { String::new() };
        if res.is_empty() || !res.contains("kHz") {
            if let Some(t) = &t {
                res = t.resolution();
            }
        }
        let (msg, until) = self.msg.borrow().clone();
        let s_ = self.settings.borrow();
        lcd::DisplayState {
            track: if has && self.index.get() >= 0 { format!("{:>3}", self.index.get() + 1) } else { "  -".into() },
            total: if has { format!("{:>3}", self.queue.borrow().len()) } else { "  0".into() },
            time: if has { format!("{m:>3}:{s:02}") } else { "  -:--".into() },
            title: line.to_uppercase(),
            res,
            tempo: format!("{:>3}", self.tempo.get()),
            vol: format!("{:>3}", s_.volume),
            vu: self.vu.get(),
            peaks: self.peaks.get(),
            repeat: s_.repeat,
            shuffle: s_.shuffle,
            keylock: s_.keylock,
            paused: self.engine.state() == PlayState::Paused,
            remain,
            bitperfect: self.engine.bitperfect() && self.engine.state() != PlayState::Stopped,
            msg: if mono() < until { msg } else { String::new() },
        }
    }

    fn mpris_changed(&self, names: &[&str]) {
        if let Some(m) = self.mpris.borrow().as_ref() {
            m.changed(names);
        }
    }

    // ================================================================ Audio-CD
    pub fn play_cd(self: &Rc<Self>, start: usize) {
        let Some(cd) = self.cd.borrow().clone() else { return };
        if let Ok(mut g) = self.engine.cd_device.lock() {
            *g = Some(cd.info.device.clone());
        }
        let cover_name = cd.cover.as_ref().and_then(|c| crate::library::store_cover(&self.lib.borrow().cover_dir, c));
        let tracks: Vec<Track> = cd
            .info
            .tracks
            .iter()
            .map(|t| Track {
                path: format!("cdda://{}", t.number),
                uri_override: Some(format!("cdda://{}", t.number)),
                title: if t.title.is_empty() { format!("Titel {}", t.number) } else { t.title.clone() },
                artist: if !t.artist.is_empty() { t.artist.clone() } else if !cd.meta.artist.is_empty() { cd.meta.artist.clone() } else { "Audio-CD".into() },
                albumartist: cd.meta.artist.clone(),
                album: if cd.meta.album.is_empty() { "Audio-CD".into() } else { cd.meta.album.clone() },
                track: t.number,
                duration: t.length_s,
                samplerate: 44100,
                bits: 16,
                cover: cover_name.clone(),
                ..Default::default()
            })
            .collect();
        self.set_queue(tracks, start, true, 0);
    }

    pub fn import_dir(&self) -> String {
        let d = self.settings.borrow().import_dir.clone();
        if !d.is_empty() && std::path::Path::new(&d).is_dir() {
            return d;
        }
        for p in self.locations() {
            let pp = std::path::Path::new(&p);
            if pp.is_dir() && std::fs::metadata(pp).map(|m| !m.permissions().readonly()).unwrap_or(false) {
                return p;
            }
        }
        music_dir()
    }

    // ================================================================ Selbsttest (CI)
    fn st_set(&self, k: &str, v: serde_json::Value) {
        self.st.borrow_mut().insert(k.to_string(), v);
    }

    fn shot_after(self: &Rc<Self>, name: &'static str, ms: u64) {
        let a = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            if let (Ok(out), Some(u)) = (std::env::var("MMP1_SCREENSHOTS"), a.ui()) {
                let _ = std::fs::create_dir_all(&out);
                u.screenshot(&format!("{out}/{name}.png"));
            }
        });
    }

    fn selftest_fail(&self, why: &str) {
        println!("SELFTEST FAILED {why} {}", serde_json::Value::Object(self.st.borrow().clone()));
        self.exit_code.set(1);
        self.gapp.quit();
    }

    fn selftest_start(self: &Rc<Self>) {
        println!("STEP start");
        if let Ok(sink) = gst::ElementFactory::make("fakesink").property("sync", true).build() {
            self.engine.pb.set_property("audio-sink", &sink);
        }
        let dir = self.selftest.clone().unwrap_or_default();
        {
            let mut s = self.settings.borrow_mut();
            s.locations = vec![dir];
            s.auto_covers = false;
        }
        self.refresh_sidebar();
        let a = self.clone();
        *self.scan_waiter.borrow_mut() = Some(Box::new(move || a.selftest_scanned()));
        self.rescan();
        let a = self.clone();
        glib::timeout_add_seconds_local_once(170, move || a.selftest_fail("timeout"));
    }

    fn selftest_scanned(self: &Rc<Self>) {
        println!("STEP scanned");
        let (n, albums, with_cover) = {
            let lib = self.lib.borrow();
            let al = lib.albums();
            (lib.tracks.len(), al.len(), al.iter().filter(|a| a.cover.is_some()).count())
        };
        self.st_set("tracks", n.into());
        self.st_set("albums", albums.into());
        self.st_set("with_cover", with_cover.into());
        self.show_view("albums", None);
        self.shot_after("01-alben", 500);
        let a = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(900), move || a.selftest_play());
    }

    fn selftest_play(self: &Rc<Self>) {
        println!("STEP play");
        let mut tracks = self.lib.borrow().all();
        if tracks.is_empty() {
            self.selftest_fail("keine Titel gefunden");
            return;
        }
        tracks.sort_by(|a, b| a.path.cmp(&b.path));
        let first = tracks.iter().position(|t| t.samplerate >= 96000).unwrap_or(0);
        self.set_queue(tracks, first, true, 0);
        let a = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(1800), move || a.selftest_check_play());
    }

    fn selftest_check_play(self: &Rc<Self>) {
        println!("STEP check_play");
        self.st_set("state", self.engine.state().as_str().into());
        self.st_set("pos1_s", (self.engine.position() as f64 / 1e9).into());
        self.st_set("resolution", self.engine.resolution().into());
        self.st_set("bitperfect", self.engine.bitperfect().into());
        self.st_set("display_title", self.display_state().title.into());
        self.show_view("songs", None);
        self.shot_after("02-titel", 500);
        self.set_varispeed(120);
        let a = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(1500), move || a.selftest_tempo());
    }

    fn selftest_tempo(self: &Rc<Self>) {
        println!("STEP tempo");
        self.st_set("tempo_state", self.engine.state().as_str().into());
        self.st_set("tempo_dsp", (!self.engine.bitperfect()).into());
        self.show_view("deck", None);
        self.shot_after("03-deck", 500);
        self.set_varispeed(100);
        let a = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(800), move || a.selftest_formats(0, Vec::new()));
    }

    fn selftest_formats(self: &Rc<Self>, i: usize, mut ok: Vec<String>) {
        println!("STEP formats {i}");
        let n = self.queue.borrow().len();
        if i > 0 {
            let t = self.queue.borrow()[i - 1].clone();
            if self.engine.state() == PlayState::Playing && self.engine.position() > 200_000_000 {
                ok.push(t.ext());
            } else {
                let mut m = self.st.borrow_mut();
                let e = m.entry("errors").or_insert_with(|| serde_json::json!([]));
                if let Some(arr) = e.as_array_mut() {
                    arr.push(format!("spielt nicht: {}", t.path).into());
                }
            }
        }
        if i == 3 {
            let al: Option<Album> = self.lib.borrow().albums().into_iter().find(|a| a.cover.is_some() && a.tracks.len() > 1);
            if let Some(al) = al {
                self.show_album(al);
                self.shot_after("04-album", 500);
            }
        }
        if i == 6 {
            self.show_view("artists", None);
            self.shot_after("05-kuenstler", 500);
        }
        if i < n {
            self.play_index(i, true, 0);
            let a = self.clone();
            glib::timeout_add_local_once(Duration::from_millis(900), move || a.selftest_formats(i + 1, ok));
            return;
        }
        let all = ok.len() == n;
        let mut fm: Vec<String> = ok.clone();
        fm.sort();
        fm.dedup();
        self.st_set("played_formats", fm.into());
        self.st_set("all_formats_play", all.into());
        self.engine.stop();
        self.show_view("cd", None);
        self.shot_after("06-cd", 300);
        let fmts: Vec<String> = ripper::available_formats().into_iter().map(|f| f.0).collect();
        self.st_set("rip_formats_available", fmts.clone().into());
        let todo: Vec<String> =
            ["flac", "alac", "mp3", "opus", "ogg", "wavpack", "wav", "aiff"].iter().map(|s| s.to_string()).filter(|f| fmts.contains(f)).collect();
        self.selftest_rip(todo, serde_json::Map::new());
    }

    fn selftest_rip(self: &Rc<Self>, mut todo: Vec<String>, mut results: serde_json::Map<String, serde_json::Value>) {
        if todo.is_empty() {
            self.st_set("rip", serde_json::Value::Object(results));
            self.selftest_finish();
            return;
        }
        let fmt = todo.remove(0);
        println!("STEP rip {fmt}");
        let dir = self.selftest.clone().unwrap_or_default();
        let cover = std::fs::read(format!("{dir}/cover-test.jpg")).ok();
        let meta = RipMeta { album: "Test-CD".into(), artist: "Testinterpret".into(), year: "2026".into(), genre: "Test".into(),
                             disc: 1, discs: 1, track_count: 2, mb_release: String::new() };
        let tracks = vec![
            DiscTrack { number: 1, title: "Erster Titel".into(), length_s: 2.0, ..Default::default() },
            DiscTrack { number: 2, title: "Zweiter Titel".into(), length_s: 2.0, ..Default::default() },
        ];
        let out = format!("{}/mmp1r-rip-test/{fmt}", glib::tmp_dir().to_string_lossy());
        let src = "audiotestsrc num-buffers=86 samplesperbuffer=1024 ! audio/x-raw,format=S16LE,rate=44100,channels=2".to_string();
        let r = Ripper::new(String::new(), meta, tracks, fmt.clone(), out, cover, false, Some(src));
        let a = self.clone();
        let r2 = Rc::downgrade(&r);
        let state = Rc::new(RefCell::new(Some((todo, results))));
        r.connect(
            Rc::new(|_, _, _| {}),
            Rc::new(|_, _| {}),
            Rc::new(move |ok, err| {
                let Some((todo, mut results)) = state.borrow_mut().take() else { return };
                let Some(r2) = r2.upgrade() else { return };
                let files = r2.files.borrow().clone();
                let tags: Vec<Option<Track>> = files.iter().map(|p| a.lib.borrow_mut().add_file(p)).collect();
                let titles: Vec<serde_json::Value> =
                    tags.iter().map(|t| t.as_ref().map(|t| t.title.clone().into()).unwrap_or(serde_json::Value::Null)).collect();
                let v = serde_json::json!({
                    "ok": ok, "err": err, "titles": titles,
                    "album": tags.first().and_then(|t| t.as_ref()).map(|t| t.album.clone()),
                    "track2": tags.get(1).and_then(|t| t.as_ref()).map(|t| t.track),
                    "cover": tags.first().and_then(|t| t.as_ref()).map(|t| t.cover.is_some()).unwrap_or(false),
                    "tag_errors": r2.tag_errors.borrow().clone(),
                });
                results.insert(fmt.clone(), v);
                let a2 = a.clone();
                glib::idle_add_local_once(move || a2.selftest_rip(todo, results));
            }),
        );
        r.start();
        *self.st_ripper.borrow_mut() = Some(r);
    }

    fn selftest_finish(self: &Rc<Self>) {
        println!("STEP finish");
        let expected: usize = std::env::var("MMP1_SELFTEST_COUNT").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
        self.st_set("levels", self.st_levels.get().into());
        let m = self.st.borrow().clone();
        let g = |k: &str| m.get(k).cloned().unwrap_or(serde_json::Value::Null);
        let rip_ok = g("rip")
            .as_object()
            .map(|o| {
                !o.is_empty()
                    && o.values().all(|v| {
                        v["ok"] == 2
                            && v["titles"] == serde_json::json!(["Erster Titel", "Zweiter Titel"])
                            && v["album"] == "Test-CD"
                            && v["track2"] == 2
                            && v["cover"] == true
                    })
            })
            .unwrap_or(false);
        let res = g("resolution").as_str().unwrap_or("").to_string();
        let checks = serde_json::json!({
            "scan": g("tracks").as_u64().unwrap_or(0) as usize >= expected.max(1),
            "cover_folder": g("with_cover").as_u64().unwrap_or(0) >= 1,
            "playing": g("state") == "playing" && g("pos1_s").as_f64().unwrap_or(0.0) > 0.5,
            "bitperfect": g("bitperfect") == true && res.contains("96 kHz") && res.contains("24 bit"),
            "tempo": g("tempo_state") == "playing" && g("tempo_dsp") == true,
            "all_formats_play": g("all_formats_play") == true,
            "levels": self.st_levels.get() > 5,
            "rip": rip_ok,
        });
        let ok = checks.as_object().map(|o| o.values().all(|v| v == true)).unwrap_or(false);
        self.st_set("checks", checks);
        println!(
            "SELFTEST {} {}",
            if ok { "OK" } else { "FAILED" },
            serde_json::to_string_pretty(&serde_json::Value::Object(self.st.borrow().clone())).unwrap_or_default()
        );
        self.exit_code.set(if ok { 0 } else { 1 });
        self.gapp.quit();
    }
}

/// Fisher-Yates mit einfachem xorshift (keine zusätzliche Abhängigkeit).
pub fn shuffle(v: &mut [usize]) {
    let mut x = (glib::real_time() as u64) ^ 0x9E37_79B9_7F4A_7C15;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let j = (x % (i as u64 + 1)) as usize;
        v.swap(i, j);
    }
}

pub fn check_environment() -> i32 {
    let need = [
        "playbin", "decodebin", "audioconvert", "level", "flacdec", "mpg123audiodec", "vorbisdec", "opusdec", "wavparse",
        "avdec_aac", "avdec_alac", "avdec_wmav2", "avdec_ape", "wavpackdec", "flacenc", "lamemp3enc", "id3v2mux",
    ];
    let missing: Vec<&str> = need.iter().copied().filter(|n| gst::ElementFactory::find(n).is_none()).collect();
    let cd = ripper::cd_source_name();
    // GTK/libadwaita lassen sich nur mit Display abfragen (in CI/Snap-Tests gibt es keins)
    let ui = if gtk::is_initialized() {
        format!("GTK {}.{} · libadwaita {}.{}", gtk::major_version(), gtk::minor_version(), adw::major_version(), adw::minor_version())
    } else {
        format!("GTK {}.{} (ohne Display)", gtk::major_version(), gtk::minor_version())
    };
    println!("{} {} · {ui} · {}", util::APP_NAME, util::VERSION, gst::version_string());
    println!("CD-Quelle: {}", cd.unwrap_or("FEHLT"));
    println!("Import-Formate: {}", ripper::available_formats().iter().map(|f| f.0.as_str()).collect::<Vec<_>>().join(", "));
    println!("Fehlende Elemente: {}", if missing.is_empty() { "keine".to_string() } else { missing.join(", ") });
    if missing.is_empty() && cd.is_some() {
        0
    } else {
        1
    }
}
