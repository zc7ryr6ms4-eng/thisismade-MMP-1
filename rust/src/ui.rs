//! thisismade MMP-1 (Rust) – Oberfläche: Mediathek (Seitenleiste, Album-Raster, Albumansicht, Titelliste) kombiniert mit der
//! Gerätefront des thisismade CDP-2 (rotes 7-Segment-Display mit Pegel, Tasten, drehende Disc).

use crate::app::{music_dir, App, CdState, VS_MAX, VS_MIN};
use crate::engine::PlayState;
use crate::library::{Album, Track};
use crate::ripper::{self, DiscTrack, RipMeta, Ripper};
use crate::util::{self, fmt_ns, fmt_secs, fmt_total, sortkey, APP_ID, APP_NAME, HOMEPAGE, MAX_LOCATIONS, VERSION};
use crate::{lcd, net};
use adw::prelude::*;
use gtk::{gdk, gdk_pixbuf, gio, glib, gsk, pango};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

const CSS: &str = r#"
@define-color accent_bg_color #ff6600;
@define-color accent_color #d95400;
@define-color accent_fg_color #ffffff;
window.mmp1 { background-color: #f4f4f2; color: #1f1f21; }
.mmp-sidebar { background-color: #eeeeec;
  background-image: radial-gradient(circle, #cfcfd1 1px, transparent 1.6px);
  background-size: 14px 14px; border-right: 1px solid #c4c4c6; }
.mmp-sidebar list { background: transparent; }
.mmp-sidebar row { border-radius: 8px; margin: 1px 8px; padding: 5px 8px; }
.mmp-sidebar row:selected { background-color: #ff6600; color: #ffffff; }
.mmp-sidebar row:selected image { color: #ffffff; }
.mmp-sidebar row image { color: #ff6600; }
.side-head { font-family: monospace; font-size: 8.5pt; color: #7d7d82; margin: 14px 16px 4px 16px; }
.brand { font-size: 17pt; font-weight: 400; letter-spacing: -0.5px; }
.brand-sub { font-family: monospace; font-size: 8pt; color: #7d7d82; }
.deck { background-color: #f4f4f2; border-bottom: 1px solid #c4c4c6; padding: 8px 16px 10px 16px; }
.sec { font-family: monospace; font-size: 8pt; color: #7d7d82; }
button.key { background: #fbfbfa; border: 1px solid #bdbdbf; border-radius: 10px;
  min-width: 46px; min-height: 36px; box-shadow: none; color: #1f1f21; padding: 0 6px; }
button.key:hover { background: #f0f0ee; }
button.key:active { background: #ff6600; border-color: #ff6600; color: #ffffff; }
button.key.play { background: #ff6600; border-color: #ff6600; color: #ffffff; min-width: 70px; }
button.key.play:hover { background: #ff7a1f; }
button.pill { background: #fbfbfa; border: 1px solid #bdbdbf; border-radius: 999px;
  min-height: 24px; padding: 0 10px; font-size: 9pt; box-shadow: none; color: #1f1f21; }
.led { min-width: 7px; min-height: 7px; background-color: #e0d2c6; border-radius: 1px; }
.led.on { background-color: #ff6600; }
scale.seek trough { min-height: 4px; background-color: #d9d9d7; border-radius: 2px; }
scale.seek highlight { background-color: #ff6600; border-radius: 2px; }
scale.seek slider { min-width: 16px; min-height: 16px; margin: -6px; background: #ff6600; border: none; box-shadow: none; }
.cover { border-radius: 8px; background-color: #e2e2e0; }
.cover-small { border-radius: 5px; background-color: #e2e2e0; }
.album-tile { padding: 8px; border-radius: 12px; }
.album-tile:hover { background-color: rgba(0,0,0,0.04); }
.tile-title { font-weight: 600; font-size: 10.5pt; }
.tile-sub { color: #7d7d82; font-size: 9.5pt; }
.hero-title { font-size: 24pt; font-weight: 700; }
.hero-artist { font-size: 17pt; color: #ff6600; font-weight: 500; }
.hero-meta { font-family: monospace; font-size: 9pt; color: #7d7d82; }
.page-title { font-size: 22pt; font-weight: 700; margin: 18px 24px 6px 24px; }
.track-row { padding: 6px 10px; }
.track-num { font-family: monospace; color: #7d7d82; min-width: 28px; }
.track-playing { color: #ff6600; font-weight: 600; }
.dim { color: #7d7d82; }
.mono { font-family: monospace; }
"#;

fn label(text: &str, css: &str, xalign: f32) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(xalign);
    l.set_ellipsize(pango::EllipsizeMode::End);
    for c in css.split_whitespace() {
        l.add_css_class(c);
    }
    l
}

fn wrap_label(text: &str, css: &str) -> gtk::Label {
    let l = label(text, css, 0.0);
    l.set_ellipsize(pango::EllipsizeMode::None);
    l.set_wrap(true);
    l
}

fn cover_picture(size: i32, css: &str) -> gtk::Picture {
    let p = gtk::Picture::new();
    p.set_size_request(size, size);
    p.set_can_shrink(true);
    p.set_content_fit(gtk::ContentFit::Cover);
    p.add_css_class(css);
    p.set_overflow(gtk::Overflow::Hidden);
    p
}

fn sec(t: &str) -> gtk::Label {
    label(t, "sec", 0.0)
}

fn key_btn(icon: Option<&str>, text: Option<&str>, css: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::new();
    if let Some(i) = icon {
        b.set_child(Some(&gtk::Image::from_icon_name(i)));
    } else if let Some(t) = text {
        b.set_label(t);
    }
    for c in css.split_whitespace() {
        b.add_css_class(c);
    }
    if !tip.is_empty() {
        b.set_tooltip_text(Some(tip));
    }
    b
}

fn pill(text: &str) -> (gtk::Button, gtk::Box, gtk::Label) {
    let b = gtk::Button::new();
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let l = gtk::Label::new(Some(text));
    bx.append(&l);
    let led = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    led.add_css_class("led");
    led.set_valign(gtk::Align::Center);
    bx.append(&led);
    b.set_child(Some(&bx));
    b.add_css_class("pill");
    (b, led, l)
}

fn set_led(led: &gtk::Box, on: bool) {
    if on {
        led.add_css_class("on");
    } else {
        led.remove_css_class("on");
    }
}

fn texture_from_bytes(data: &[u8]) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from(data)).ok()
}

fn surface_from_pixbuf(pb: &gdk_pixbuf::Pixbuf, size: i32) -> Option<cairo::ImageSurface> {
    let (w, h) = (pb.width(), pb.height());
    let s = w.min(h);
    let sub = pb.new_subpixbuf((w - s) / 2, (h - s) / 2, s, s);
    let sc = sub.scale_simple(size, size, gdk_pixbuf::InterpType::Bilinear)?;
    let buf = sc.save_to_bufferv("png", &[]).ok()?;
    cairo::ImageSurface::create_from_png(&mut std::io::Cursor::new(buf)).ok()
}

fn placeholder_texture() -> Option<gdk::Texture> {
    let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 256, 256).ok()?;
    {
        let cr = cairo::Context::new(&surf).ok()?;
        cr.set_source_rgb(0.89, 0.89, 0.885);
        let _ = cr.paint();
        lcd::draw_disc(&cr, 128.0, 128.0, 256.0 * 0.36, 0.6, None, &[]);
    }
    let mut buf = Vec::new();
    surf.write_to_png(&mut buf).ok()?;
    texture_from_bytes(&buf)
}

fn boxed<T: 'static>(v: T) -> glib::BoxedAnyObject {
    glib::BoxedAnyObject::new(v)
}

fn track_of(o: &glib::Object) -> Track {
    o.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<Track>().clone()).unwrap_or_default()
}

/// Alle Widgets, auf die später zugegriffen wird, und der Zustand der Oberfläche.
pub struct Ui {
    pub win: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    split: adw::OverlaySplitView,
    side: gtk::ListBox,
    search: gtk::SearchEntry,
    status_box: gtk::Box,
    status_spin: gtk::Spinner,
    status_label: gtk::Label,
    title: adw::WindowTitle,
    back_btn: gtk::Button,
    stack: gtk::Stack,
    pub lcd: gtk::DrawingArea,
    play_btn: gtk::Button,
    shuffle_led: gtk::Box,
    repeat_led: gtk::Box,
    repeat_label: gtk::Label,
    keylock_led: gtk::Box,
    seek: gtk::Scale,
    pos_label: gtk::Label,
    dur_label: gtk::Label,
    now_cover: gtk::Picture,
    pub vol: gtk::Scale,
    grid_title: gtk::Label,
    album_store: gio::ListStore,
    al_cover: gtk::Picture,
    al_title: gtk::Label,
    al_artist: gtk::Label,
    al_meta: gtk::Label,
    al_list: gtk::ListBox,
    al_foot: gtk::Label,
    songs_title: gtk::Label,
    song_store: gio::ListStore,
    song_filter: gtk::CustomFilter,
    song_sort: gtk::SortListModel,
    song_sel: gtk::SingleSelection,
    song_view: gtk::ColumnView,
    song_info: gtk::Label,
    pl_btn: gtk::MenuButton,
    pl_remove: gtk::Button,
    browse_list: gtk::ListBox,
    browse_title: gtk::Label,
    browse_store: gio::ListStore,
    disc_area: gtk::DrawingArea,
    cue_leds: Vec<gtk::Box>,
    tempo: gtk::Scale,
    deck_info: gtk::Label,
    cd_drive: gtk::DropDown,
    cd_status: adw::StatusPage,
    cd_body: gtk::Box,
    cd_cover: gtk::Picture,
    cd_release: adw::ComboRow,
    cd_album: adw::EntryRow,
    cd_artist: adw::EntryRow,
    cd_year: adw::EntryRow,
    cd_genre: adw::EntryRow,
    cd_list: gtk::ListBox,
    cd_fmt: gtk::DropDown,
    fmt_ids: Vec<String>,
    cd_import_btn: gtk::Button,
    cd_target: gtk::Label,
    cd_progress: gtk::ProgressBar,
    placeholder: Option<gdk::Texture>,
    // Zustand
    view: RefCell<(String, Option<String>)>,
    prev_view: RefCell<(String, Option<String>)>,
    search_text: Rc<RefCell<String>>,
    cur_album: RefCell<Option<Album>>,
    cd_rows: RefCell<Vec<(DiscTrack, gtk::CheckButton, gtk::Entry, gtk::Image)>>,
    cd_releases: RefCell<Vec<net::Release>>,
    cd_reading: Cell<bool>,
    ripper: RefCell<Option<Rc<Ripper>>>,
    disc_angle: Cell<f64>,
    disc_drag: Cell<Option<(f64, f64, Option<f64>, f64)>>,
    disc_surface: RefCell<(Option<String>, Option<cairo::ImageSurface>)>,
    tex_cache: RefCell<HashMap<(String, i32), gdk::Texture>>,
    last_frame: Cell<Option<i64>>,
    idle_acc: Cell<f64>,
    seek_drag: Cell<bool>,
    seek_timer: RefCell<Option<glib::SourceId>>,
    browse_kind: RefCell<String>,
    browse_sel: RefCell<HashMap<String, String>>,
    browse_lock: Cell<bool>,
    scan_msg: RefCell<Option<String>>,
    cover_msg: RefCell<Option<String>>,
}

impl Ui {
    pub fn build(app: &Rc<App>) -> Ui {
        let prov = gtk::CssProvider::new();
        prov.load_from_string(CSS);
        if let Some(d) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&d, &prov, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
        let win = adw::ApplicationWindow::builder()
            .application(&app.gapp)
            .title(APP_NAME)
            .default_width(1320)
            .default_height(860)
            .icon_name(APP_ID)
            .build();
        win.set_size_request(760, 560);
        win.add_css_class("mmp1");
        let toasts = adw::ToastOverlay::new();
        let split = adw::OverlaySplitView::new();
        split.set_min_sidebar_width(220.0);
        split.set_max_sidebar_width(270.0);
        toasts.set_child(Some(&split));
        win.set_content(Some(&toasts));

        // ------------------------------------------------ Seitenleiste
        let stv = adw::ToolbarView::new();
        stv.add_css_class("mmp-sidebar");
        let shb = adw::HeaderBar::new();
        shb.set_show_end_title_buttons(false);
        shb.add_css_class("flat");
        let brand = gtk::Box::new(gtk::Orientation::Vertical, 0);
        brand.append(&label("thisismade", "brand", 0.0));
        brand.append(&label(&format!("MMP-1 {VERSION} RUST / MUSIK MEDIATHEK PLAYER"), "brand-sub", 0.0));
        shb.set_title_widget(Some(&brand));
        stv.add_top_bar(&shb);
        let sbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some("Suchen"));
        search.set_margin_start(12);
        search.set_margin_end(12);
        search.set_margin_bottom(4);
        sbox.append(&search);
        let side = gtk::ListBox::new();
        side.set_selection_mode(gtk::SelectionMode::Single);
        side.add_css_class("navigation-sidebar");
        side.set_header_func(|row, before| {
            let sec_of = |r: &gtk::ListBoxRow| r.widget_name().split('\u{1f}').nth(2).unwrap_or("").to_string();
            let s = sec_of(row);
            if before.map(|b| sec_of(b) != s).unwrap_or(true) {
                row.set_header(Some(&label(&s.to_uppercase(), "side-head", 0.0)));
            } else {
                row.set_header(None::<&gtk::Widget>);
            }
        });
        let ssc = gtk::ScrolledWindow::new();
        ssc.set_vexpand(true);
        ssc.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        ssc.set_child(Some(&side));
        sbox.append(&ssc);
        let status_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        status_box.set_margin_start(16);
        status_box.set_margin_end(16);
        status_box.set_margin_bottom(10);
        let status_spin = gtk::Spinner::new();
        let status_label = label("", "sec", 0.0);
        status_box.append(&status_spin);
        status_box.append(&status_label);
        status_box.set_visible(false);
        sbox.append(&status_box);
        stv.set_content(Some(&sbox));
        split.set_sidebar(Some(&stv));

        // ------------------------------------------------ Inhalt + Kopfleiste
        let ctv = adw::ToolbarView::new();
        ctv.set_top_bar_style(adw::ToolbarStyle::Flat);
        let hb = adw::HeaderBar::new();
        let side_btn = gtk::ToggleButton::new();
        side_btn.set_icon_name("sidebar-show-symbolic");
        side_btn.set_tooltip_text(Some("Seitenleiste"));
        split.bind_property("show-sidebar", &side_btn, "active").bidirectional().sync_create().build();
        split.bind_property("collapsed", &side_btn, "visible").sync_create().build();
        hb.pack_start(&side_btn);
        let back_btn = gtk::Button::from_icon_name("go-previous-symbolic");
        back_btn.set_tooltip_text(Some("Zurück"));
        back_btn.set_visible(false);
        hb.pack_start(&back_btn);
        let title = adw::WindowTitle::new("Alben", "");
        hb.set_title_widget(Some(&title));
        let menu = gio::Menu::new();
        let s1 = gio::Menu::new();
        s1.append(Some("Ort hinzufügen …"), Some("app.add-location"));
        s1.append(Some("Dateien öffnen …"), Some("app.open-files"));
        s1.append(Some("Mediathek neu einlesen"), Some("app.rescan"));
        s1.append(Some("Fehlende Cover im Internet suchen"), Some("app.find-covers"));
        menu.append_section(None, &s1);
        let s2 = gio::Menu::new();
        s2.append(Some("Einstellungen"), Some("app.preferences"));
        s2.append(Some("Tastenkürzel"), Some("app.shortcuts"));
        s2.append(Some("Über thisismade MMP-1 RUST"), Some("app.about"));
        menu.append_section(None, &s2);
        let mb = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).tooltip_text("Menü").build();
        hb.pack_end(&mb);
        ctv.add_top_bar(&hb);

        // ------------------------------------------------ CDP-2-Leiste
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        bar.add_css_class("deck");
        let left = gtk::Box::new(gtk::Orientation::Vertical, 4);
        left.set_valign(gtk::Align::Center);
        left.append(&sec("05 TRANSPORT"));
        let tr = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let prev_b = key_btn(Some("media-skip-backward-symbolic"), None, "key", "Zurück");
        let next_b = key_btn(Some("media-skip-forward-symbolic"), None, "key", "Weiter");
        let stop_b = key_btn(Some("media-playback-stop-symbolic"), None, "key", "Stopp");
        let play_btn = key_btn(Some("media-playback-start-symbolic"), None, "key play", "Abspielen/Pause (Leertaste)");
        for b in [&prev_b, &next_b, &stop_b, &play_btn] {
            tr.append(b);
        }
        left.append(&tr);
        left.append(&sec("07 MODE"));
        let md = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let (shuffle_b, shuffle_led, _) = pill("shuffle");
        let (repeat_b, repeat_led, repeat_label) = pill("repeat");
        let (keylock_b, keylock_led, _) = pill("key lock");
        md.append(&shuffle_b);
        md.append(&repeat_b);
        md.append(&keylock_b);
        left.append(&md);
        bar.append(&left);

        let mid = gtk::Box::new(gtk::Orientation::Vertical, 4);
        mid.set_hexpand(true);
        let lcd_area = gtk::DrawingArea::new();
        lcd_area.set_content_height(124);
        lcd_area.set_content_width(480);
        lcd_area.set_hexpand(true);
        lcd_area.set_tooltip_text(Some("Klick: vergangene Zeit ↔ Restzeit"));
        mid.append(&lcd_area);
        let posb = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let pos_label = label("0:00", "sec mono", 0.0);
        let dur_label = label("0:00", "sec mono", 1.0);
        let seek = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        seek.set_draw_value(false);
        seek.set_hexpand(true);
        seek.add_css_class("seek");
        posb.append(&pos_label);
        posb.append(&seek);
        posb.append(&dur_label);
        mid.append(&posb);
        bar.append(&mid);

        let right = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        right.set_valign(gtk::Align::Center);
        let now_cover = cover_picture(76, "cover-small");
        now_cover.set_tooltip_text(Some("Deck öffnen"));
        right.append(&now_cover);
        let vbox = gtk::Box::new(gtk::Orientation::Vertical, 2);
        vbox.set_valign(gtk::Align::Center);
        vbox.append(&sec("02 VOLUME"));
        let vol = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
        vol.set_draw_value(false);
        vol.set_size_request(130, -1);
        vol.add_css_class("seek");
        vol.set_value(app.volume_pct() as f64);
        vbox.append(&vol);
        let out_b = gtk::Button::with_label("output");
        out_b.add_css_class("pill");
        out_b.set_halign(gtk::Align::Start);
        out_b.set_tooltip_text(Some("GNOME-Klangeinstellungen (Ausgabegerät)"));
        vbox.append(&out_b);
        right.append(&vbox);
        bar.append(&right);
        ctv.add_top_bar(&bar);

        // ------------------------------------------------ Album-Raster
        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        stack.set_transition_duration(120);
        let gbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let grid_title = label("Alben", "page-title", 0.0);
        gbox.append(&grid_title);
        let album_store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let grid = Self::album_grid(app, &album_store);
        let gsc = gtk::ScrolledWindow::new();
        gsc.set_vexpand(true);
        gsc.set_child(Some(&grid));
        gbox.append(&gsc);
        stack.add_named(&gbox, Some("grid"));

        // ------------------------------------------------ Albumansicht
        let asc = gtk::ScrolledWindow::new();
        asc.set_vexpand(true);
        let abox = gtk::Box::new(gtk::Orientation::Vertical, 18);
        for m in [24] {
            abox.set_margin_top(m);
            abox.set_margin_bottom(m);
            abox.set_margin_start(m);
            abox.set_margin_end(m);
        }
        let hero = gtk::Box::new(gtk::Orientation::Horizontal, 26);
        let al_cover = cover_picture(250, "cover");
        al_cover.set_valign(gtk::Align::Start);
        hero.append(&al_cover);
        let info = gtk::Box::new(gtk::Orientation::Vertical, 6);
        info.set_valign(gtk::Align::End);
        info.set_hexpand(true);
        let al_title = wrap_label("", "hero-title");
        let al_artist = label("", "hero-artist", 0.0);
        let al_meta = label("", "hero-meta", 0.0);
        info.append(&al_title);
        info.append(&al_artist);
        info.append(&al_meta);
        let btns = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        btns.set_margin_top(12);
        let al_play = gtk::Button::with_label("▶  Abspielen");
        al_play.add_css_class("suggested-action");
        al_play.add_css_class("pill");
        let al_shuf = gtk::Button::with_label("Zufällig");
        al_shuf.add_css_class("pill");
        let al_cov = gtk::Button::with_label("Cover suchen …");
        al_cov.add_css_class("flat");
        let al_folder = gtk::Button::from_icon_name("folder-open-symbolic");
        al_folder.add_css_class("flat");
        al_folder.set_tooltip_text(Some("Ordner öffnen"));
        for w in [&al_play, &al_shuf, &al_cov, &al_folder] {
            btns.append(w);
        }
        info.append(&btns);
        hero.append(&info);
        abox.append(&hero);
        let al_list = gtk::ListBox::new();
        al_list.add_css_class("boxed-list");
        al_list.set_selection_mode(gtk::SelectionMode::None);
        abox.append(&al_list);
        let al_foot = label("", "dim", 0.0);
        abox.append(&al_foot);
        let clamp = adw::Clamp::builder().maximum_size(1100).child(&abox).build();
        asc.set_child(Some(&clamp));
        stack.add_named(&asc, Some("album"));

        // ------------------------------------------------ Titelliste
        let sbx = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let songs_title = label("Titel", "page-title", 0.0);
        sbx.append(&songs_title);
        let song_store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let search_text: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
        let st2 = search_text.clone();
        let song_filter = gtk::CustomFilter::new(move |o| {
            let q = st2.borrow();
            if q.is_empty() {
                return true;
            }
            let t = track_of(o);
            let hay = format!("{} {} {} {} {}", t.title, t.artist, t.album, t.genre, t.composer).to_lowercase();
            q.split_whitespace().all(|w| hay.contains(w))
        });
        let filtered = gtk::FilterListModel::new(Some(song_store.clone()), Some(song_filter.clone()));
        let song_view = gtk::ColumnView::new(None::<gtk::SingleSelection>);
        let song_sort = gtk::SortListModel::new(Some(filtered), song_view.sorter());
        let song_sel = gtk::SingleSelection::new(Some(song_sort.clone()));
        song_sel.set_autoselect(false);
        song_view.set_model(Some(&song_sel));
        song_view.add_css_class("data-table");
        Self::song_columns(app, &song_view);
        let ssc2 = gtk::ScrolledWindow::new();
        ssc2.set_vexpand(true);
        ssc2.set_child(Some(&song_view));
        sbx.append(&ssc2);
        let ab = gtk::ActionBar::new();
        let song_info = label("", "dim", 0.0);
        ab.pack_start(&song_info);
        let love_btn = gtk::Button::from_icon_name("starred-symbolic");
        love_btn.set_tooltip_text(Some("Lieblingstitel an/aus"));
        let pl_btn = gtk::MenuButton::builder().icon_name("list-add-symbolic").tooltip_text("Zu Playlist hinzufügen").build();
        let pl_remove = gtk::Button::from_icon_name("list-remove-symbolic");
        pl_remove.set_tooltip_text(Some("Aus Playlist entfernen"));
        let folder_btn = gtk::Button::from_icon_name("folder-open-symbolic");
        folder_btn.set_tooltip_text(Some("Im Ordner zeigen"));
        ab.pack_end(&love_btn);
        ab.pack_end(&pl_btn);
        ab.pack_end(&pl_remove);
        ab.pack_end(&folder_btn);
        sbx.append(&ab);
        stack.add_named(&sbx, Some("songs"));

        // ------------------------------------------------ Künstler/Genres
        let pane = gtk::Paned::new(gtk::Orientation::Horizontal);
        pane.set_position(250);
        let browse_list = gtk::ListBox::new();
        browse_list.add_css_class("navigation-sidebar");
        let bsc = gtk::ScrolledWindow::new();
        bsc.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        bsc.set_child(Some(&browse_list));
        pane.set_start_child(Some(&bsc));
        pane.set_shrink_start_child(false);
        let bbx = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let browse_title = label("", "page-title", 0.0);
        bbx.append(&browse_title);
        let browse_store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let bgrid = Self::album_grid(app, &browse_store);
        let bsc2 = gtk::ScrolledWindow::new();
        bsc2.set_vexpand(true);
        bsc2.set_hexpand(true);
        bsc2.set_child(Some(&bgrid));
        bbx.append(&bsc2);
        pane.set_end_child(Some(&bbx));
        stack.add_named(&pane, Some("browse"));

        // ------------------------------------------------ Deck (CDP-2)
        let dbox = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        dbox.set_margin_top(18);
        dbox.set_margin_bottom(18);
        dbox.set_margin_start(24);
        dbox.set_margin_end(24);
        let disc_area = gtk::DrawingArea::new();
        disc_area.set_hexpand(true);
        disc_area.set_vexpand(true);
        dbox.append(&disc_area);
        let dside = gtk::Box::new(gtk::Orientation::Vertical, 10);
        dside.set_size_request(260, -1);
        dside.append(&sec("03 MEMORY"));
        let mem = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        mem.set_homogeneous(true);
        let mut cue_leds = Vec::new();
        for i in 0..3usize {
            let b = gtk::Button::new();
            let bb = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            bb.set_halign(gtk::Align::Center);
            bb.append(&gtk::Label::new(Some(["a", "b", "c"][i])));
            let led = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            led.add_css_class("led");
            led.set_valign(gtk::Align::Center);
            bb.append(&led);
            b.set_child(Some(&bb));
            b.add_css_class("key");
            b.set_tooltip_text(Some("Leer: Merkpunkt setzen · belegt: anspringen · Rechtsklick: löschen"));
            let a = app.clone();
            b.connect_clicked(move |_| a.cue_press(i));
            let rc = gtk::GestureClick::new();
            rc.set_button(3);
            let a = app.clone();
            rc.connect_released(move |_, _, _, _| a.cue_clear(i));
            b.add_controller(rc);
            mem.append(&b);
            cue_leds.push(led);
        }
        dside.append(&mem);
        dside.append(&sec("04 SHUTTLE"));
        let sh = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        sh.set_homogeneous(true);
        for (t, d) in [("−30 s", -30.0), ("−5 s", -5.0), ("+5 s", 5.0), ("+30 s", 30.0)] {
            let b = key_btn(None, Some(t), "key", "");
            let a = app.clone();
            b.connect_clicked(move |_| a.seek_relative(d * 1e9));
            sh.append(&b);
        }
        dside.append(&sh);
        dside.append(&sec("06 TEMPO"));
        let tbox = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let tempo = gtk::Scale::with_range(gtk::Orientation::Vertical, VS_MIN as f64, VS_MAX as f64, 1.0);
        tempo.set_inverted(true);
        tempo.set_value(100.0);
        for v in [50, 75, 100, 125, 150] {
            tempo.add_mark(v as f64, gtk::PositionType::Right, Some(&v.to_string()));
        }
        tempo.set_size_request(-1, 260);
        tempo.set_vexpand(true);
        tempo.set_draw_value(false);
        tempo.add_css_class("seek");
        tbox.append(&tempo);
        let tinfo = gtk::Box::new(gtk::Orientation::Vertical, 8);
        tinfo.set_valign(gtk::Align::Center);
        let reset = key_btn(None, Some("100 %"), "key", "");
        tinfo.append(&reset);
        tinfo.append(&wrap_label("Tempo ≠ 100 % schaltet die Bit-perfect-Wiedergabe vorübergehend aus.", "dim"));
        tinfo.append(&wrap_label("KEY LOCK an: nur Tempo (Tonhöhe bleibt).", "dim"));
        tbox.append(&tinfo);
        dside.append(&tbox);
        let deck_info = wrap_label("", "hero-meta");
        dside.append(&deck_info);
        dbox.append(&dside);
        stack.add_named(&dbox, Some("deck"));

        // ------------------------------------------------ Audio-CD
        let csc = gtk::ScrolledWindow::new();
        csc.set_vexpand(true);
        let cbox = gtk::Box::new(gtk::Orientation::Vertical, 16);
        cbox.set_margin_top(22);
        cbox.set_margin_bottom(22);
        cbox.set_margin_start(22);
        cbox.set_margin_end(22);
        let ctop = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        ctop.append(&sec("03 GERÄTE  ·  AUDIO-CD"));
        let sp = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        sp.set_hexpand(true);
        ctop.append(&sp);
        let drives = ripper::list_drives();
        let dl: Vec<&str> = if drives.is_empty() { vec!["/dev/sr0"] } else { drives.iter().map(|s| s.as_str()).collect() };
        let cd_drive = gtk::DropDown::from_strings(&dl);
        cd_drive.set_tooltip_text(Some("CD-Laufwerk"));
        ctop.append(&cd_drive);
        let read_b = key_btn(None, Some("CD lesen"), "key", "");
        let eject_b = key_btn(None, Some("eject"), "key", "");
        ctop.append(&read_b);
        ctop.append(&eject_b);
        cbox.append(&ctop);
        let cd_status = adw::StatusPage::builder()
            .icon_name("media-optical-cd-audio-symbolic")
            .title("Audio-CD")
            .description("Lege eine Audio-CD ein und klicke auf „CD lesen“.")
            .vexpand(true)
            .build();
        cbox.append(&cd_status);
        let cd_body = gtk::Box::new(gtk::Orientation::Vertical, 16);
        cd_body.set_visible(false);
        let chero = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        let cd_cover = cover_picture(220, "cover");
        cd_cover.set_valign(gtk::Align::Start);
        chero.append(&cd_cover);
        let grp = adw::PreferencesGroup::new();
        grp.set_hexpand(true);
        let cd_release = adw::ComboRow::builder().title("Veröffentlichung (MusicBrainz)").build();
        grp.add(&cd_release);
        let cd_album = adw::EntryRow::builder().title("Album").build();
        let cd_artist = adw::EntryRow::builder().title("Interpret").build();
        let cd_year = adw::EntryRow::builder().title("Jahr").build();
        let cd_genre = adw::EntryRow::builder().title("Genre").build();
        for r in [&cd_album, &cd_artist, &cd_year, &cd_genre] {
            grp.add(r);
        }
        chero.append(&grp);
        cd_body.append(&chero);
        let cd_list = gtk::ListBox::new();
        cd_list.add_css_class("boxed-list");
        cd_list.set_selection_mode(gtk::SelectionMode::None);
        cd_body.append(&cd_list);
        let act = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let cd_play = gtk::Button::with_label("▶  CD abspielen");
        cd_play.add_css_class("pill");
        act.append(&cd_play);
        let sp2 = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        sp2.set_hexpand(true);
        act.append(&sp2);
        let fmts = ripper::available_formats();
        let fmt_ids: Vec<String> = fmts.iter().map(|f| f.0.clone()).collect();
        let fmt_names: Vec<&str> = fmts.iter().map(|f| f.1.as_str()).collect();
        let cd_fmt = gtk::DropDown::from_strings(&fmt_names);
        if let Some(i) = fmt_ids.iter().position(|f| *f == app.settings.borrow().import_format) {
            cd_fmt.set_selected(i as u32);
        }
        act.append(&cd_fmt);
        let cd_import_btn = gtk::Button::with_label("Importieren");
        cd_import_btn.add_css_class("suggested-action");
        cd_import_btn.add_css_class("pill");
        act.append(&cd_import_btn);
        cd_body.append(&act);
        let cd_target = label("", "dim", 0.0);
        cd_body.append(&cd_target);
        let cd_progress = gtk::ProgressBar::new();
        cd_progress.set_show_text(true);
        cd_progress.set_visible(false);
        cd_body.append(&cd_progress);
        cbox.append(&cd_body);
        let cclamp = adw::Clamp::builder().maximum_size(1000).child(&cbox).build();
        csc.set_child(Some(&cclamp));
        stack.add_named(&csc, Some("cd"));

        // ------------------------------------------------ Leer
        let empty = adw::StatusPage::builder()
            .icon_name("folder-music-symbolic")
            .title("Noch keine Musik")
            .description("Füge einen Ordner mit Musik hinzu – bis zu 40 Orte sind möglich.")
            .build();
        let add = gtk::Button::with_label("Ort hinzufügen …");
        add.add_css_class("suggested-action");
        add.add_css_class("pill");
        add.set_halign(gtk::Align::Center);
        add.set_action_name(Some("app.add-location"));
        empty.set_child(Some(&add));
        stack.add_named(&empty, Some("empty"));
        ctv.set_content(Some(&stack));
        split.set_content(Some(&ctv));

        let bp = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 900sp").expect("Bedingung"));
        bp.add_setter(&split, "collapsed", Some(&true.to_value()));
        win.add_breakpoint(bp);

        let ui = Ui {
            win: win.clone(),
            toasts,
            split: split.clone(),
            side: side.clone(),
            search: search.clone(),
            status_box,
            status_spin,
            status_label,
            title,
            back_btn: back_btn.clone(),
            stack,
            lcd: lcd_area.clone(),
            play_btn: play_btn.clone(),
            shuffle_led,
            repeat_led,
            repeat_label,
            keylock_led,
            seek: seek.clone(),
            pos_label,
            dur_label,
            now_cover: now_cover.clone(),
            vol: vol.clone(),
            grid_title,
            album_store,
            al_cover,
            al_title,
            al_artist,
            al_meta,
            al_list: al_list.clone(),
            al_foot,
            songs_title,
            song_store,
            song_filter,
            song_sort,
            song_sel: song_sel.clone(),
            song_view: song_view.clone(),
            song_info,
            pl_btn,
            pl_remove: pl_remove.clone(),
            browse_list: browse_list.clone(),
            browse_title,
            browse_store,
            disc_area: disc_area.clone(),
            cue_leds,
            tempo: tempo.clone(),
            deck_info,
            cd_drive,
            cd_status,
            cd_body,
            cd_cover,
            cd_release: cd_release.clone(),
            cd_album,
            cd_artist,
            cd_year,
            cd_genre,
            cd_list,
            cd_fmt: cd_fmt.clone(),
            fmt_ids,
            cd_import_btn: cd_import_btn.clone(),
            cd_target,
            cd_progress,
            placeholder: placeholder_texture(),
            view: RefCell::new(("albums".into(), None)),
            prev_view: RefCell::new(("albums".into(), None)),
            search_text,
            cur_album: RefCell::new(None),
            cd_rows: RefCell::new(Vec::new()),
            cd_releases: RefCell::new(Vec::new()),
            cd_reading: Cell::new(false),
            ripper: RefCell::new(None),
            disc_angle: Cell::new(0.0),
            disc_drag: Cell::new(None),
            disc_surface: RefCell::new((None, None)),
            tex_cache: RefCell::new(HashMap::new()),
            last_frame: Cell::new(None),
            idle_acc: Cell::new(0.0),
            seek_drag: Cell::new(false),
            seek_timer: RefCell::new(None),
            browse_kind: RefCell::new("artists".into()),
            browse_sel: RefCell::new(HashMap::new()),
            browse_lock: Cell::new(false),
            scan_msg: RefCell::new(None),
            cover_msg: RefCell::new(None),
        };
        now_cover.set_paintable(ui.placeholder.as_ref());

        // ------------------------------------------------ Signale
        macro_rules! on {
            ($a:ident; $w:expr, $sig:ident, |$($p:pat_param),*| $body:expr) => {{
                let $a = app.clone();
                $w.$sig(move |$($p),*| { let $a = &$a; $body });
            }};
        }
        on!(a; prev_b, connect_clicked, |_| a.prev_track(false));
        on!(a; next_b, connect_clicked, |_| a.next_track());
        on!(a; stop_b, connect_clicked, |_| a.stop());
        on!(a; play_btn, connect_clicked, |_| a.play_pause());
        on!(a; shuffle_b, connect_clicked, |_| a.set_shuffle(!a.shuffle_on()));
        on!(a; repeat_b, connect_clicked, |_| a.cycle_repeat());
        on!(a; keylock_b, connect_clicked, |_| a.set_keylock(!a.settings.borrow().keylock));
        on!(a; out_b, connect_clicked, |_| a.launch(&["gnome-control-center", "sound"]));
        on!(a; back_btn, connect_clicked, |_| {
            let (v, arg) = a.ui().map(|u| u.prev_view.borrow().clone()).unwrap_or(("albums".into(), None));
            a.show_view(&v, arg.as_deref());
        });
        on!(a; side, connect_row_activated, |_, row| a.side_activated(&row.widget_name()));
        on!(a; search, connect_search_changed, |e| a.on_search(&e.text()));
        on!(a; vol, connect_value_changed, |s| a.set_level(s.value().round() as i32));
        on!(a; tempo, connect_value_changed, |s| a.set_varispeed(s.value().round() as i32));
        {
            let t = tempo.clone();
            reset.connect_clicked(move |_| t.set_value(100.0));
        }
        on!(a; al_play, connect_clicked, |_| a.play_album(false));
        on!(a; al_shuf, connect_clicked, |_| a.play_album(true));
        on!(a; al_cov, connect_clicked, |_| a.cover_search_dialog());
        on!(a; al_folder, connect_clicked, |_| {
            let p = a.ui().and_then(|u| u.cur_album.borrow().as_ref().and_then(|al| al.tracks.first().map(|t| t.path.clone())));
            if let Some(p) = p {
                a.open_folder(&p);
            }
        });
        on!(a; al_list, connect_row_activated, |_, row| a.album_track_activated(row.index()));
        on!(a; song_view, connect_activate, |_, pos| a.song_activated(pos));
        on!(a; song_sel, connect_selected_notify, |_| a.update_song_actions());
        on!(a; love_btn, connect_clicked, |_| a.love_selected());
        on!(a; pl_remove, connect_clicked, |_| a.remove_from_playlist());
        on!(a; folder_btn, connect_clicked, |_| {
            if let Some(t) = a.selected_song() {
                a.open_folder(&t.path);
            }
        });
        on!(a; browse_list, connect_row_selected, |_, row| {
            if let Some(r) = row {
                a.browse_selected(&r.widget_name());
            }
        });
        on!(a; read_b, connect_clicked, |_| a.read_cd());
        on!(a; eject_b, connect_clicked, |_| a.eject_cd());
        on!(a; cd_play, connect_clicked, |_| {
            a.cd_collect();
            a.play_cd(0);
        });
        on!(a; cd_import_btn, connect_clicked, |_| a.start_import());
        on!(a; cd_release, connect_selected_notify, |_| a.cd_release_changed());
        {
            let a = app.clone();
            cd_fmt.connect_selected_notify(move |d| {
                let id = a.ui().and_then(|u| u.fmt_ids.get(d.selected() as usize).cloned());
                if let Some(id) = id {
                    a.settings.borrow_mut().import_format = id;
                    a.save_settings();
                }
            });
        }
        // Display: Zeitmodus
        let click = gtk::GestureClick::new();
        on!(a; click, connect_released, |_, _, _, _| {
            let r = !a.settings.borrow().remain;
            a.settings.borrow_mut().remain = r;
            a.save_settings();
        });
        lcd_area.add_controller(click);
        let click = gtk::GestureClick::new();
        on!(a; click, connect_released, |_, _, _, _| a.show_view("deck", None));
        now_cover.add_controller(click);
        {
            let a = app.clone();
            lcd_area.set_draw_func(move |_, cr, w, h| lcd::draw_display(cr, w as f64, h as f64, &a.display_state()));
        }
        {
            let a = app.clone();
            disc_area.set_draw_func(move |_, cr, w, h| a.draw_disc(cr, w, h));
        }
        let click = gtk::GestureClick::new();
        on!(a; click, connect_released, |_, _, _, _| a.play_pause());
        disc_area.add_controller(click);
        let drag = gtk::GestureDrag::new();
        on!(a; drag, connect_drag_begin, |_, _, _| a.disc_drag_begin());
        on!(a; drag, connect_drag_update, |g, dx, dy| a.disc_drag_update(g, dx, dy));
        on!(a; drag, connect_drag_end, |_, dx, dy| a.disc_drag_end(dx, dy));
        disc_area.add_controller(drag);
        {
            let a = app.clone();
            seek.connect_change_value(move |_, _, v| {
                a.on_seek(v);
                glib::Propagation::Proceed
            });
        }
        {
            let a = app.clone();
            lcd_area.add_tick_callback(move |w, clock| {
                a.tick(w, clock.frame_time());
                glib::ControlFlow::Continue
            });
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        {
            let a = app.clone();
            keys.connect_key_pressed(move |_, kv, _, st| if a.on_key(kv, st) { glib::Propagation::Stop } else { glib::Propagation::Proceed });
        }
        win.add_controller(keys);
        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        {
            let a = app.clone();
            drop.connect_drop(move |_, value, _, _| match value.get::<gdk::FileList>() {
                Ok(fl) => {
                    let paths: Vec<String> = fl.files().iter().filter_map(|f| f.path()).map(|p| p.to_string_lossy().to_string()).collect();
                    let dirs: Vec<&String> = paths.iter().filter(|p| std::path::Path::new(p).is_dir()).collect();
                    if !dirs.is_empty() && dirs.len() == paths.len() {
                        for d in dirs {
                            a.add_location(d);
                        }
                    } else {
                        a.open_paths(&paths);
                    }
                    true
                }
                Err(_) => false,
            });
        }
        win.add_controller(drop);
        let pl_act = gio::SimpleAction::new("add-to-pl", Some(glib::VariantTy::STRING));
        {
            let a = app.clone();
            pl_act.connect_activate(move |_, p| {
                let name = p.and_then(|v| v.str().map(|s| s.to_string())).unwrap_or_default();
                a.add_selected_to_playlist(&name);
            });
        }
        win.add_action(&pl_act);
        ui
    }

    fn album_grid(app: &Rc<App>, store: &gio::ListStore) -> gtk::GridView {
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(|_, item| {
            let Some(li) = item.downcast_ref::<gtk::ListItem>() else { return };
            let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
            b.add_css_class("album-tile");
            let pic = cover_picture(180, "cover");
            let t = label("", "tile-title", 0.0);
            let s = label("", "tile-sub", 0.0);
            t.set_max_width_chars(20);
            s.set_max_width_chars(20);
            b.append(&pic);
            b.append(&t);
            b.append(&s);
            li.set_child(Some(&b));
        });
        let a = app.clone();
        f.connect_bind(move |_, item| {
            let Some(li) = item.downcast_ref::<gtk::ListItem>() else { return };
            let (Some(obj), Some(b)) = (li.item(), li.child().and_downcast::<gtk::Box>()) else { return };
            let Some(bo) = obj.downcast_ref::<glib::BoxedAnyObject>() else { return };
            let al = bo.borrow::<Album>();
            let pic = b.first_child().and_downcast::<gtk::Picture>();
            let t = pic.as_ref().and_then(|p| p.next_sibling()).and_downcast::<gtk::Label>();
            let s = t.as_ref().and_then(|p| p.next_sibling()).and_downcast::<gtk::Label>();
            if let Some(t) = t {
                t.set_label(&al.album);
            }
            if let Some(s) = s {
                let y = if al.year.is_empty() { String::new() } else { format!("  ·  {}", al.year) };
                s.set_label(&format!("{}{y}", al.artist));
            }
            b.set_tooltip_text(Some(&format!("{} – {}", al.artist, al.album)));
            if let Some(p) = pic {
                a.set_cover(&p, al.cover.as_deref(), 360);
            }
        });
        let gv = gtk::GridView::new(Some(gtk::NoSelection::new(Some(store.clone()))), Some(f));
        gv.set_max_columns(12);
        gv.set_min_columns(2);
        gv.set_single_click_activate(true);
        gv.set_margin_start(16);
        gv.set_margin_end(16);
        let a = app.clone();
        gv.connect_activate(move |gv, pos| {
            let al = gv
                .model()
                .and_then(|m| m.item(pos))
                .and_then(|o| o.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<Album>().clone()));
            if let Some(al) = al {
                a.show_album(al);
            }
        });
        gv
    }

    fn song_columns(app: &Rc<App>, cv: &gtk::ColumnView) {
        type TextFn = fn(&Track) -> String;
        type KeyFn = fn(&Track, &Track) -> std::cmp::Ordering;
        let cols: [(&str, TextFn, KeyFn, bool, i32, f32, &str); 9] = [
            ("Titel", |t| t.title.clone(), |a, b| sortkey(&a.title).cmp(&sortkey(&b.title)), true, -1, 0.0, ""),
            ("Interpret", |t| t.artist.clone(), |a, b| sortkey(&a.artist).cmp(&sortkey(&b.artist)), true, -1, 0.0, ""),
            ("Album", |t| t.album.clone(),
             |a, b| (sortkey(&a.album), a.disc, a.track).cmp(&(sortkey(&b.album), b.disc, b.track)), true, -1, 0.0, ""),
            ("Dauer", |t| fmt_secs(t.duration), |a, b| a.duration.total_cmp(&b.duration), false, 70, 1.0, "mono"),
            ("Genre", |t| t.genre.clone(), |a, b| sortkey(&a.genre).cmp(&sortkey(&b.genre)), false, 120, 0.0, ""),
            ("Jahr", |t| t.year.clone(), |a, b| a.year.cmp(&b.year), false, 60, 0.0, ""),
            ("Format", |t| t.resolution(), |a, b| (a.ext(), a.samplerate).cmp(&(b.ext(), b.samplerate)), false, 190, 0.0, "mono dim"),
            ("♥", |t| if t.loved { "♥".into() } else { String::new() }, |a, b| a.loved.cmp(&b.loved), false, 36, 0.0, ""),
            ("Wdh.", |t| if t.plays > 0 { t.plays.to_string() } else { String::new() }, |a, b| a.plays.cmp(&b.plays), false, 56, 1.0, ""),
        ];
        for (title, text_fn, key_fn, expand, width, xalign, css) in cols {
            let f = gtk::SignalListItemFactory::new();
            let css = css.to_string();
            f.connect_setup(move |_, item| {
                if let Some(li) = item.downcast_ref::<gtk::ListItem>() {
                    li.set_child(Some(&label("", &css, xalign)));
                }
            });
            let a = app.clone();
            f.connect_bind(move |_, item| {
                let Some(li) = item.downcast_ref::<gtk::ListItem>() else { return };
                let (Some(o), Some(l)) = (li.item(), li.child().and_downcast::<gtk::Label>()) else { return };
                let t = track_of(&o);
                l.set_label(&text_fn(&t));
                let playing = a.current().map(|c| c.path == t.path).unwrap_or(false);
                if playing {
                    l.add_css_class("track-playing");
                } else {
                    l.remove_css_class("track-playing");
                }
            });
            let c = gtk::ColumnViewColumn::new(Some(title), Some(f));
            c.set_resizable(true);
            c.set_expand(expand);
            if width > 0 {
                c.set_fixed_width(width);
            }
            c.set_sorter(Some(&gtk::CustomSorter::new(move |x, y| key_fn(&track_of(x), &track_of(y)).into())));
            cv.append_column(&c);
        }
    }

    pub fn screenshot(&self, path: &str) {
        let (w, h) = (self.win.width(), self.win.height());
        let paintable = gtk::WidgetPaintable::new(Some(&self.win));
        let snap = gtk::Snapshot::new();
        paintable.snapshot(&snap, w as f64, h as f64);
        let Some(node) = snap.to_node() else { return };
        let Some(renderer) = self.win.renderer() else { return };
        let tex = renderer.render_texture(&node, None::<&gtk::graphene::Rect>);
        if tex.save_to_png(path).is_ok() {
            println!("Screenshot {path} {w} {h}");
        }
    }
}

const TITLES: &[(&str, &str)] = &[
    ("recent", "Zuletzt hinzugefügt"), ("artists", "Künstler"), ("albums", "Alben"), ("songs", "Titel"),
    ("genres", "Genres"), ("loved", "Lieblingstitel"), ("top", "Meistgespielt"), ("deck", "Deck"),
    ("cd", "Audio-CD"), ("search", "Suche"),
];

fn title_of(v: &str) -> String {
    TITLES.iter().find(|t| t.0 == v).map(|t| t.1.to_string()).unwrap_or_default()
}

// =========================================================================== App: Oberfläche
impl App {
    pub fn after_ui_built(self: &Rc<Self>) {
        self.refresh_all();
        self.modes_changed();
    }

    pub fn toast(&self, text: &str) {
        if let Some(u) = self.ui() {
            let t = adw::Toast::new(text);
            t.set_timeout(4);
            u.toasts.add_toast(t);
        } else {
            eprintln!("{text}");
        }
    }

    pub fn launch(&self, argv: &[&str]) {
        let os: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
        if let Err(e) = gio::Subprocess::newv(&os, gio::SubprocessFlags::NONE) {
            self.toast(&format!("Konnte nicht starten: {e}"));
        }
    }

    pub fn open_folder(&self, path: &str) {
        let f = gio::File::for_path(path);
        let win = self.ui().map(|u| u.win.clone());
        gtk::FileLauncher::new(Some(&f)).open_containing_folder(win.as_ref(), gio::Cancellable::NONE, |_| {});
    }

    // ---------------------------------------------------------------- Cover laden
    pub fn set_cover(self: &Rc<Self>, pic: &gtk::Picture, name: Option<&str>, size: i32) {
        let Some(u) = self.ui() else { return };
        let Some(name) = name else {
            pic.set_widget_name("");
            pic.set_paintable(u.placeholder.as_ref());
            return;
        };
        pic.set_widget_name(name);
        if let Some(t) = u.tex_cache.borrow().get(&(name.to_string(), size)) {
            pic.set_paintable(Some(t));
            return;
        }
        pic.set_paintable(u.placeholder.as_ref());
        let Some(path) = self.lib.borrow().cover_path(name) else { return };
        let (pic, name) = (pic.clone(), name.to_string());
        let a = self.clone();
        glib::spawn_future_local(async move {
            let res = gio::spawn_blocking(move || {
                let pb = gdk_pixbuf::Pixbuf::from_file_at_scale(&path, size, size, true).ok()?;
                Some((pb.read_pixel_bytes(), pb.width(), pb.height(), pb.rowstride() as usize, pb.has_alpha()))
            })
            .await;
            if let Ok(Some((bytes, w, h, stride, alpha))) = res {
                let fmt = if alpha { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 };
                let tex: gdk::Texture = gdk::MemoryTexture::new(w, h, fmt, &bytes, stride).upcast();
                if let Some(u) = a.ui() {
                    u.tex_cache.borrow_mut().insert((name.clone(), size), tex.clone());
                }
                if pic.widget_name() == name.as_str() {
                    pic.set_paintable(Some(&tex));
                }
            }
        });
    }

    // ---------------------------------------------------------------- Seitenleiste
    fn side_row(&self, icon: &str, text: &str, kind: &str, arg: &str, section: &str, suffix: Option<String>) -> gtk::ListBoxRow {
        let row = gtk::ListBoxRow::new();
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        b.append(&gtk::Image::from_icon_name(icon));
        let l = label(text, "", 0.0);
        l.set_hexpand(true);
        b.append(&l);
        if let Some(s) = suffix {
            b.append(&label(&s, "dim", 1.0));
        }
        row.set_child(Some(&b));
        row.set_widget_name(&format!("{kind}\u{1f}{arg}\u{1f}{section}"));
        row.set_tooltip_text(Some(if kind == "loc" { arg } else { text }));
        row
    }

    pub fn refresh_sidebar(&self) {
        let Some(u) = self.ui() else { return };
        while let Some(r) = u.side.first_child() {
            u.side.remove(&r);
        }
        let s = "01 Mediathek";
        for (icon, text, v) in [
            ("document-open-recent-symbolic", "Zuletzt hinzugefügt", "recent"),
            ("avatar-default-symbolic", "Künstler", "artists"),
            ("media-optical-symbolic", "Alben", "albums"),
            ("audio-x-generic-symbolic", "Titel", "songs"),
            ("view-grid-symbolic", "Genres", "genres"),
            ("starred-symbolic", "Lieblingstitel", "loved"),
            ("go-top-symbolic", "Meistgespielt", "top"),
        ] {
            u.side.append(&self.side_row(icon, text, v, "", s, None));
        }
        u.side.append(&self.side_row("media-playback-start-symbolic", "Deck (Wiedergabe)", "deck", "", "02 Player", None));
        let cd_text = self.cd.borrow().as_ref().map(|c| c.meta.album.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Audio-CD".into());
        u.side.append(&self.side_row("media-optical-cd-audio-symbolic", &cd_text, "cd", "", "03 Geräte", None));
        let locs = self.locations();
        let s = format!("04 Orte ({}/{MAX_LOCATIONS})", locs.len());
        for p in &locs {
            let name = std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.clone());
            let icon = if std::path::Path::new(p).is_dir() { "folder-music-symbolic" } else { "folder-remote-symbolic" };
            let n = self.lib.borrow().count_in(p);
            u.side.append(&self.side_row(icon, &name, "loc", p, &s, Some(n.to_string())));
        }
        u.side.append(&self.side_row("list-add-symbolic", "Ort hinzufügen …", "add-loc", "", &s, None));
        let s = "05 Playlists";
        let mut names: Vec<String> = self.settings.borrow().playlists.keys().cloned().collect();
        names.sort_by_key(|n| sortkey(n));
        for n in names {
            u.side.append(&self.side_row("view-list-symbolic", &n, "pl", &n, s, None));
        }
        u.side.append(&self.side_row("list-add-symbolic", "Neue Playlist …", "add-pl", "", s, None));
        let (v, a) = u.view.borrow().clone();
        self.select_side(&v, a.as_deref());
    }

    fn select_side(&self, view: &str, arg: Option<&str>) {
        let Some(u) = self.ui() else { return };
        let want_arg = if view == "loc" || view == "pl" { arg.unwrap_or("") } else { "" };
        let mut r = u.side.first_child();
        while let Some(w) = r {
            if let Some(row) = w.downcast_ref::<gtk::ListBoxRow>() {
                let name = row.widget_name();
                let mut it = name.split('\u{1f}');
                if it.next() == Some(view) && it.next() == Some(want_arg) {
                    u.side.select_row(Some(row));
                    return;
                }
            }
            r = w.next_sibling();
        }
        u.side.unselect_all();
    }

    fn side_activated(self: &Rc<Self>, key: &str) {
        let mut it = key.split('\u{1f}');
        let kind = it.next().unwrap_or("").to_string();
        let arg = it.next().unwrap_or("").to_string();
        let Some(u) = self.ui() else { return };
        match kind.as_str() {
            "add-loc" => {
                self.add_location_dialog();
                let (v, a) = u.view.borrow().clone();
                self.select_side(&v, a.as_deref());
            }
            "add-pl" => {
                self.new_playlist_dialog(Vec::new());
                let (v, a) = u.view.borrow().clone();
                self.select_side(&v, a.as_deref());
            }
            _ => self.show_view(&kind, if arg.is_empty() { None } else { Some(&arg) }),
        }
        if u.split.is_collapsed() {
            u.split.set_show_sidebar(false);
        }
    }

    // ---------------------------------------------------------------- Ansichten
    pub fn show_view(self: &Rc<Self>, view: &str, arg: Option<&str>) {
        let Some(u) = self.ui() else { return };
        *u.view.borrow_mut() = (view.to_string(), arg.map(str::to_string));
        u.back_btn.set_visible(false);
        self.fill_view();
        if view != "search" {
            self.select_side(view, arg);
        }
    }

    pub fn show_album(self: &Rc<Self>, al: Album) {
        let Some(u) = self.ui() else { return };
        let cur = u.view.borrow().clone();
        if cur.0 != "album" {
            *u.prev_view.borrow_mut() = cur;
        }
        *u.view.borrow_mut() = ("album".into(), Some(al.key.clone()));
        u.title.set_title(&al.album);
        u.title.set_subtitle(&al.artist);
        *u.cur_album.borrow_mut() = Some(al);
        self.fill_album();
        u.stack.set_visible_child_name("album");
        u.back_btn.set_visible(true);
        let (v, a) = u.prev_view.borrow().clone();
        self.select_side(&v, a.as_deref());
    }

    fn fill_album(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        let Some(al) = u.cur_album.borrow().clone() else { return };
        self.set_cover(&u.al_cover, al.cover.as_deref(), 500);
        u.al_title.set_label(&al.album);
        u.al_artist.set_label(&al.artist);
        let res = al.tracks.first().map(|t| t.resolution()).unwrap_or_default();
        let meta: Vec<String> = [al.genre.to_uppercase(), al.year.clone(), res].into_iter().filter(|s| !s.is_empty()).collect();
        u.al_meta.set_label(&meta.join("  ·  "));
        while let Some(r) = u.al_list.first_child() {
            u.al_list.remove(&r);
        }
        let cur = self.current().map(|t| t.path);
        let discs = {
            let mut d: Vec<u32> = al.tracks.iter().map(|t| t.disc.max(1)).collect();
            d.sort();
            d.dedup();
            d.len()
        };
        for t in &al.tracks {
            let row = gtk::ListBoxRow::new();
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            b.add_css_class("track-row");
            let num = match (t.track, discs > 1) {
                (0, _) => String::new(),
                (n, true) => format!("{}-{n}", t.disc.max(1)),
                (n, false) => n.to_string(),
            };
            b.append(&label(&num, "track-num", 1.0));
            let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
            col.set_hexpand(true);
            let tl = label(&t.title, "", 0.0);
            if cur.as_deref() == Some(t.path.as_str()) {
                tl.add_css_class("track-playing");
            }
            col.append(&tl);
            if t.artist != al.artist {
                col.append(&label(&t.artist, "dim", 0.0));
            }
            b.append(&col);
            if t.loved {
                b.append(&gtk::Image::from_icon_name("starred-symbolic"));
            }
            b.append(&label(&fmt_secs(t.duration), "dim mono", 1.0));
            row.set_child(Some(&b));
            u.al_list.append(&row);
        }
        u.al_foot.set_label(&format!("{} Titel, {}", al.tracks.len(), fmt_total(al.duration)));
    }

    fn album_track_activated(self: &Rc<Self>, idx: i32) {
        let Some(u) = self.ui() else { return };
        let Some(al) = u.cur_album.borrow().clone() else { return };
        if idx >= 0 && (idx as usize) < al.tracks.len() {
            self.set_queue(al.tracks, idx as usize, true, 0);
        }
    }

    fn play_album(self: &Rc<Self>, shuffle: bool) {
        let Some(u) = self.ui() else { return };
        let Some(al) = u.cur_album.borrow().clone() else { return };
        if shuffle != self.shuffle_on() {
            self.set_shuffle(shuffle);
        }
        self.set_queue(al.tracks, 0, true, 0);
    }

    pub fn fill_view(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        let (mut v, arg) = u.view.borrow().clone();
        let has_music = !self.lib.borrow().tracks.is_empty();
        if v == "album" {
            let al = self.lib.borrow().albums().into_iter().find(|a| Some(&a.key) == arg.as_ref());
            if let Some(al) = al {
                *u.cur_album.borrow_mut() = Some(al);
                self.fill_album();
                return;
            }
            v = "albums".into();
            *u.view.borrow_mut() = (v.clone(), None);
        }
        let mut title = title_of(&v);
        let mut sub = String::new();
        let page: &str;
        match v.as_str() {
            "albums" | "recent" => {
                let mut als = self.lib.borrow().albums();
                if v == "recent" {
                    als.sort_by(|a, b| b.added.total_cmp(&a.added));
                    als.truncate(120);
                }
                sub = format!("{} Alben", als.len());
                let items: Vec<glib::BoxedAnyObject> = als.into_iter().map(boxed).collect();
                u.album_store.splice(0, u.album_store.n_items(), &items);
                u.grid_title.set_label(&title);
                page = if has_music { "grid" } else { "empty" };
            }
            "songs" | "loved" | "top" | "loc" | "pl" | "search" => {
                let mut tracks = self.lib.borrow().all();
                match v.as_str() {
                    "loved" => tracks.retain(|t| t.loved),
                    "top" => {
                        tracks.retain(|t| t.plays > 0);
                        tracks.sort_by(|a, b| b.plays.cmp(&a.plays));
                        tracks.truncate(200);
                    }
                    "loc" => {
                        let p = arg.clone().unwrap_or_default();
                        tracks = self.lib.borrow().tracks_in(&p);
                        title = std::path::Path::new(&p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(p.clone());
                        sub = p;
                    }
                    "pl" => {
                        let name = arg.clone().unwrap_or_default();
                        let paths = self.settings.borrow().playlists.get(&name).cloned().unwrap_or_default();
                        let lib = self.lib.borrow();
                        tracks = paths.iter().filter_map(|p| lib.get(p)).collect();
                        title = name;
                    }
                    _ => tracks.sort_by(|a, b| {
                        (sortkey(&a.artist), sortkey(&a.album), a.disc, a.track).cmp(&(sortkey(&b.artist), sortkey(&b.album), b.disc, b.track))
                    }),
                }
                if v != "songs" && v != "search" {
                    u.song_view.sort_by_column(None, gtk::SortType::Ascending);
                }
                let dur: f64 = tracks.iter().map(|t| t.duration).sum();
                let info = format!("{} Titel · {}", tracks.len(), fmt_total(dur));
                let items: Vec<glib::BoxedAnyObject> = tracks.into_iter().map(boxed).collect();
                u.song_store.splice(0, u.song_store.n_items(), &items);
                u.song_filter.changed(gtk::FilterChange::Different);
                u.songs_title.set_label(&title);
                if sub.is_empty() {
                    sub = info.clone();
                }
                u.song_info.set_label(&info);
                self.update_song_actions();
                page = if has_music || v == "pl" { "songs" } else { "empty" };
            }
            "artists" | "genres" => {
                self.fill_browse(&v);
                page = if has_music { "browse" } else { "empty" };
            }
            "deck" => {
                page = "deck";
                self.modes_changed();
            }
            "cd" => {
                page = "cd";
                self.update_cd_target();
                if self.cd.borrow().is_none() && !u.cd_reading.get() && !ripper::list_drives().is_empty() {
                    self.read_cd();
                }
            }
            _ => page = "grid",
        }
        u.title.set_title(&title);
        u.title.set_subtitle(&sub);
        u.stack.set_visible_child_name(page);
    }

    pub fn refresh_all(self: &Rc<Self>) {
        if let Some(u) = self.ui() {
            u.tex_cache.borrow_mut().clear();
        }
        self.refresh_sidebar();
        self.fill_view();
    }

    pub fn album_cover_changed(self: &Rc<Self>) {
        if let Some(u) = self.ui() {
            u.tex_cache.borrow_mut().clear();
            let v = u.view.borrow().0.clone();
            if v == "artists" || v == "genres" {
                if let Some(r) = u.browse_list.selected_row() {
                    self.browse_selected(&r.widget_name());
                }
            } else {
                self.fill_view();
            }
        }
        self.track_changed_ui();
    }

    fn on_search(self: &Rc<Self>, text: &str) {
        let Some(u) = self.ui() else { return };
        *u.search_text.borrow_mut() = text.trim().to_lowercase();
        let v = u.view.borrow().0.clone();
        if !text.trim().is_empty() {
            if !["songs", "loc", "pl", "loved", "top", "search"].contains(&v.as_str()) {
                *u.view.borrow_mut() = ("search".into(), None);
                self.fill_view();
                u.side.unselect_all();
            }
            u.song_filter.changed(gtk::FilterChange::Different);
            u.title.set_subtitle(&format!("{} Treffer", u.song_sort.n_items()));
        } else {
            u.song_filter.changed(gtk::FilterChange::LessStrict);
            if v == "search" {
                self.show_view("songs", None);
            }
        }
    }

    pub fn focus_search(&self) {
        if let Some(u) = self.ui() {
            u.split.set_show_sidebar(true);
            u.search.grab_focus();
        }
    }

    // ---------------------------------------------------------------- Titelliste
    fn visible_songs(&self) -> Vec<Track> {
        let Some(u) = self.ui() else { return Vec::new() };
        (0..u.song_sort.n_items()).filter_map(|i| u.song_sort.item(i)).map(|o| track_of(&o)).collect()
    }

    fn song_activated(self: &Rc<Self>, pos: u32) {
        let tracks = self.visible_songs();
        if (pos as usize) < tracks.len() {
            self.set_queue(tracks, pos as usize, true, 0);
        }
    }

    fn selected_song(&self) -> Option<Track> {
        self.ui()?.song_sel.selected_item().map(|o| track_of(&o))
    }

    fn update_song_actions(&self) {
        let Some(u) = self.ui() else { return };
        let menu = gio::Menu::new();
        let mut names: Vec<String> = self.settings.borrow().playlists.keys().cloned().collect();
        names.sort_by_key(|n| sortkey(n));
        for n in names {
            menu.append(Some(&n), Some(&format!("win.add-to-pl::{n}")));
        }
        menu.append(Some("Neue Playlist …"), Some("win.add-to-pl::__new__"));
        u.pl_btn.set_menu_model(Some(&menu));
        u.pl_remove.set_visible(u.view.borrow().0 == "pl");
    }

    fn refresh_song_rows(&self) {
        if let Some(u) = self.ui() {
            let n = u.song_store.n_items();
            u.song_store.items_changed(0, n, n);
        }
    }

    fn love_selected(self: &Rc<Self>) {
        if let Some(t) = self.selected_song() {
            self.lib.borrow_mut().set_loved(&t.path, !t.loved);
            self.fill_view();
        }
    }

    fn add_selected_to_playlist(self: &Rc<Self>, name: &str) {
        let Some(t) = self.selected_song() else { return };
        if name.is_empty() || name == "__new__" {
            self.new_playlist_dialog(vec![t.path]);
            return;
        }
        self.settings.borrow_mut().playlists.entry(name.to_string()).or_default().push(t.path);
        self.save_settings();
        self.toast(&format!("„{}“ zu {name} hinzugefügt", t.title));
    }

    fn remove_from_playlist(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        let (v, arg) = u.view.borrow().clone();
        if v != "pl" {
            return;
        }
        if let (Some(t), Some(name)) = (self.selected_song(), arg) {
            if let Some(l) = self.settings.borrow_mut().playlists.get_mut(&name) {
                if let Some(i) = l.iter().position(|p| *p == t.path) {
                    l.remove(i);
                }
            }
            self.save_settings();
            self.fill_view();
        }
    }

    // ---------------------------------------------------------------- Künstler/Genres
    fn fill_browse(self: &Rc<Self>, kind: &str) {
        let Some(u) = self.ui() else { return };
        *u.browse_kind.borrow_mut() = kind.to_string();
        u.browse_lock.set(true);
        while let Some(r) = u.browse_list.first_child() {
            u.browse_list.remove(&r);
        }
        let names = if kind == "artists" { self.lib.borrow().artists() } else { self.lib.borrow().genres() };
        let want = u.browse_sel.borrow().get(kind).cloned();
        let mut sel = None;
        for n in names {
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&label(&n, "", 0.0)));
            row.set_widget_name(&n);
            u.browse_list.append(&row);
            if Some(&n) == want.as_ref() {
                sel = Some(row);
            }
        }
        u.browse_lock.set(false);
        let first = sel.or_else(|| u.browse_list.row_at_index(0));
        match first {
            Some(r) => {
                u.browse_list.select_row(Some(&r));
                self.browse_selected(&r.widget_name());
            }
            None => {
                u.browse_store.remove_all();
                u.browse_title.set_label("");
            }
        }
    }

    fn browse_selected(self: &Rc<Self>, name: &str) {
        let Some(u) = self.ui() else { return };
        if u.browse_lock.get() {
            return;
        }
        let kind = u.browse_kind.borrow().clone();
        u.browse_sel.borrow_mut().insert(kind.clone(), name.to_string());
        u.browse_title.set_label(name);
        let key = name.to_lowercase();
        let mut als: Vec<Album> = self
            .lib
            .borrow()
            .albums()
            .into_iter()
            .filter(|a| {
                if kind == "artists" {
                    a.artist.to_lowercase() == key || a.tracks.iter().any(|t| t.artist.to_lowercase() == key)
                } else {
                    a.tracks.iter().any(|t| t.genre.to_lowercase() == key)
                }
            })
            .collect();
        als.sort_by(|a, b| {
            let ya = if a.year.is_empty() { "9999".to_string() } else { a.year.clone() };
            let yb = if b.year.is_empty() { "9999".to_string() } else { b.year.clone() };
            (ya, sortkey(&a.album)).cmp(&(yb, sortkey(&b.album)))
        });
        let items: Vec<glib::BoxedAnyObject> = als.into_iter().map(boxed).collect();
        u.browse_store.splice(0, u.browse_store.n_items(), &items);
    }

    // ---------------------------------------------------------------- Rückmeldungen
    pub fn set_scan_status(&self, text: Option<String>) {
        if let Some(u) = self.ui() {
            *u.scan_msg.borrow_mut() = text;
            self.update_status();
        }
    }

    pub fn set_cover_status(&self, text: Option<String>) {
        if let Some(u) = self.ui() {
            *u.cover_msg.borrow_mut() = text;
            self.update_status();
        }
    }

    fn update_status(&self) {
        let Some(u) = self.ui() else { return };
        let text = u.scan_msg.borrow().clone().or_else(|| u.cover_msg.borrow().clone());
        u.status_box.set_visible(text.is_some());
        u.status_label.set_label(text.as_deref().unwrap_or(""));
        if text.is_some() {
            u.status_spin.start();
        } else {
            u.status_spin.stop();
        }
    }

    pub fn track_changed_ui(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        let t = self.current();
        self.set_cover(&u.now_cover, t.as_ref().and_then(|t| t.cover.as_deref()), 160);
        if u.view.borrow().0 == "album" {
            self.fill_album();
        } else if u.stack.visible_child_name().as_deref() == Some("songs") {
            self.refresh_song_rows();
        }
        u.disc_area.queue_draw();
        self.modes_changed();
    }

    pub fn state_changed_ui(&self) {
        let Some(u) = self.ui() else { return };
        let playing = self.engine.state() == PlayState::Playing;
        u.play_btn.set_child(Some(&gtk::Image::from_icon_name(if playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        })));
        u.lcd.queue_draw();
    }

    pub fn display_changed(&self) {
        if let Some(u) = self.ui() {
            u.lcd.queue_draw();
        }
    }

    pub fn modes_changed(&self) {
        let Some(u) = self.ui() else { return };
        let (shuffle, repeat, keylock) = {
            let s = self.settings.borrow();
            (s.shuffle, s.repeat, s.keylock)
        };
        set_led(&u.shuffle_led, shuffle);
        set_led(&u.repeat_led, repeat > 0);
        set_led(&u.keylock_led, keylock);
        u.repeat_label.set_label(if repeat == 2 { "repeat 1" } else { "repeat" });
        for (led, c) in u.cue_leds.iter().zip(self.cues()) {
            set_led(led, c.is_some());
        }
        if (u.tempo.value() - self.tempo() as f64).abs() > 0.5 {
            u.tempo.set_value(self.tempo() as f64);
        }
        let res = self.current().map(|t| t.resolution()).unwrap_or_else(|| "—".into());
        let line2 = if self.engine.bitperfect() {
            "BIT-PERFECT: Samples werden unverändert ausgegeben".to_string()
        } else if self.tempo() != 100 {
            format!("TEMPO {} % · {}", self.tempo(), if keylock { "TIME STRETCH" } else { "VARISPEED" })
        } else {
            "Lautstärke unter 100 % – PipeWire regelt digital".to_string()
        };
        u.deck_info.set_label(&format!("{res}\n{line2}\nBit-perfect bei Tempo 100 % und Lautstärke 100 % (leiser stellen am Verstärker/Gerät)"));
        u.lcd.queue_draw();
    }

    // ---------------------------------------------------------------- Takt
    fn tick(&self, w: &gtk::DrawingArea, frame_time: i64) {
        let Some(u) = self.ui() else { return };
        let dt = u.last_frame.get().map(|l| ((frame_time - l) as f64 / 1e6).min(0.1)).unwrap_or(0.0);
        u.last_frame.set(Some(frame_time));
        let busy = self.animate(dt);
        let playing = self.engine.state() == PlayState::Playing;
        if playing && u.disc_drag.get().is_none() {
            u.disc_angle.set(u.disc_angle.get() + dt * 2.0 * std::f64::consts::PI * 0.55 * self.tempo() as f64 / 100.0);
        }
        u.idle_acc.set(u.idle_acc.get() + dt);
        let slow = u.idle_acc.get() > 0.25;
        if busy || slow {
            w.queue_draw();
            if u.stack.visible_child_name().as_deref() == Some("deck") && (playing || u.disc_drag.get().is_some()) {
                u.disc_area.queue_draw();
            }
        }
        if slow {
            u.idle_acc.set(0.0);
            let mut dur = self.engine.duration();
            if dur <= 0 {
                dur = self.current().map(|t| (t.duration * 1e9) as i64).unwrap_or(0);
            }
            let pos = self.engine.position();
            if !u.seek_drag.get() {
                u.seek.set_range(0.0, (dur as f64 / 1e9).max(1.0));
                u.seek.set_value(pos as f64 / 1e9);
            }
            u.pos_label.set_label(&fmt_ns(pos));
            u.dur_label.set_label(&if dur > 0 { format!("-{}", fmt_ns((dur - pos).max(0))) } else { "0:00".into() });
        }
    }

    fn on_seek(self: &Rc<Self>, v: f64) {
        let Some(u) = self.ui() else { return };
        // beim Ziehen nicht bei jeder Mausbewegung springen: kurz warten, dann einmal spulen
        u.seek_drag.set(true);
        if let Some(t) = u.seek_timer.borrow_mut().take() {
            t.remove();
        }
        let a = self.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(180), move || {
            if let Some(u) = a.ui() {
                u.seek_timer.borrow_mut().take();
                u.seek_drag.set(false);
            }
            a.seek_to((v * 1e9) as i64);
        });
        *u.seek_timer.borrow_mut() = Some(id);
    }

    fn on_key(self: &Rc<Self>, kv: gdk::Key, st: gdk::ModifierType) -> bool {
        let Some(u) = self.ui() else { return false };
        if let Some(f) = gtk::prelude::GtkWindowExt::focus(&u.win) {
            if f.is::<gtk::Text>() || f.is::<gtk::Editable>() || f.ancestor(gtk::Entry::static_type()).is_some() {
                return false;
            }
        }
        let ctrl = st.contains(gdk::ModifierType::CONTROL_MASK);
        match kv {
            gdk::Key::space if !ctrl => {
                self.play_pause();
                true
            }
            gdk::Key::Right | gdk::Key::Left if st.contains(gdk::ModifierType::SHIFT_MASK) => {
                self.seek_relative(if kv == gdk::Key::Right { 10e9 } else { -10e9 });
                true
            }
            gdk::Key::AudioPlay | gdk::Key::AudioPause => {
                self.play_pause();
                true
            }
            gdk::Key::AudioNext => {
                self.next_track();
                true
            }
            gdk::Key::AudioPrev => {
                self.prev_track(true);
                true
            }
            _ => false,
        }
    }

    // ---------------------------------------------------------------- Deck
    fn draw_disc(&self, cr: &cairo::Context, w: i32, h: i32) {
        let Some(u) = self.ui() else { return };
        lcd::dots(cr, w, h);
        let r = (w.min(h) as f64) / 2.0 / 1.12;
        let t = self.current();
        let key = t.as_ref().and_then(|t| t.cover.clone());
        {
            let mut ds = u.disc_surface.borrow_mut();
            if ds.0 != key {
                let surf = key
                    .as_ref()
                    .and_then(|k| self.lib.borrow().cover_path(k))
                    .and_then(|p| gdk_pixbuf::Pixbuf::from_file(&p).ok())
                    .and_then(|pb| surface_from_pixbuf(&pb, 600));
                *ds = (key, surf);
            }
        }
        let lines: Vec<String> = match &t {
            Some(t) => vec![t.title.clone(), t.artist.clone(), t.album.clone(),
                            format!("track {:02} / {:02}", self.index() + 1, self.queue.borrow().len())],
            None => vec!["mmp-1".into()],
        };
        let ds = u.disc_surface.borrow();
        lcd::draw_disc(cr, w as f64 / 2.0, h as f64 / 2.0, r, u.disc_angle.get(), ds.1.as_ref(), &lines);
    }

    fn disc_drag_begin(&self) {
        if let Some(u) = self.ui() {
            let (w, h) = (u.disc_area.width() as f64, u.disc_area.height() as f64);
            u.disc_drag.set(Some((w / 2.0, h / 2.0, None, self.engine.position() as f64)));
        }
    }

    fn disc_drag_update(&self, g: &gtk::GestureDrag, dx: f64, dy: f64) {
        let Some(u) = self.ui() else { return };
        let Some((cx, cy, last, pos)) = u.disc_drag.get() else { return };
        let Some((sx, sy)) = g.start_point() else { return };
        let ang = (sy + dy - cy).atan2(sx + dx - cx);
        let Some(last) = last else {
            u.disc_drag.set(Some((cx, cy, Some(ang), pos)));
            return;
        };
        let pi = std::f64::consts::PI;
        let d = (ang - last + pi).rem_euclid(2.0 * pi) - pi;
        u.disc_angle.set(u.disc_angle.get() + d);
        let pos = (pos + d / (2.0 * pi) * 1.8e9).max(0.0); // eine Umdrehung = 1,8 s, wie CDP-2
        u.disc_drag.set(Some((cx, cy, Some(ang), pos)));
    }

    fn disc_drag_end(&self, dx: f64, dy: f64) {
        let Some(u) = self.ui() else { return };
        if let Some((_, _, Some(_), pos)) = u.disc_drag.get() {
            if dx.abs() + dy.abs() > 6.0 {
                self.seek_to(pos as i64);
            }
        }
        u.disc_drag.set(None);
    }

    // ---------------------------------------------------------------- Audio-CD
    fn drive(&self) -> String {
        self.ui()
            .and_then(|u| u.cd_drive.selected_item())
            .and_downcast::<gtk::StringObject>()
            .map(|s| s.string().to_string())
            .unwrap_or_else(|| "/dev/sr0".into())
    }

    pub fn read_cd(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        if u.cd_reading.get() || u.ripper.borrow().as_ref().map(|r| r.running()).unwrap_or(false) {
            return;
        }
        let drives = ripper::list_drives();
        if drives.is_empty() {
            u.cd_status.set_title("Kein CD-Laufwerk gefunden");
            u.cd_status.set_description(Some("Schließe ein CD/DVD-Laufwerk an (auch USB) und versuche es erneut."));
            u.cd_status.set_visible(true);
            u.cd_body.set_visible(false);
            return;
        }
        let dl: Vec<&str> = drives.iter().map(|s| s.as_str()).collect();
        u.cd_drive.set_model(Some(&gtk::StringList::new(&dl)));
        let dev = self.drive();
        u.cd_reading.set(true);
        if self.engine.uri().map(|x| x.starts_with("cdda://")).unwrap_or(false) {
            self.stop();
        }
        u.cd_status.set_title("CD wird gelesen …");
        u.cd_status.set_description(Some(&dev));
        u.cd_status.set_visible(true);
        u.cd_body.set_visible(false);
        let a = self.clone();
        glib::spawn_future_local(async move {
            let res = gio::spawn_blocking(move || ripper::read_disc(&dev)).await;
            if let Some(u) = a.ui() {
                u.cd_reading.set(false);
            }
            match res {
                Ok(Ok(info)) => a.cd_read_done(info),
                Ok(Err(e)) => a.cd_read_failed(&e),
                Err(_) => a.cd_read_failed("Lesen abgebrochen"),
            }
        });
    }

    fn cd_read_failed(self: &Rc<Self>, e: &str) {
        if let Some(u) = self.ui() {
            u.cd_status.set_title("Keine Audio-CD");
            u.cd_status.set_description(Some(e));
        }
        *self.cd.borrow_mut() = None;
        self.refresh_sidebar();
    }

    fn cd_read_done(self: &Rc<Self>, info: ripper::DiscInfo) {
        let Some(u) = self.ui() else { return };
        let meta = RipMeta {
            album: if info.cd_album.is_empty() { "Audio-CD".into() } else { info.cd_album.clone() },
            artist: if info.cd_artist.is_empty() { "Unbekannter Interpret".into() } else { info.cd_artist.clone() },
            disc: 1,
            discs: 1,
            track_count: info.tracks.len() as u32,
            ..Default::default()
        };
        let (discid, toc, n) = (info.discid.clone(), info.toc.clone(), info.tracks.len());
        *self.cd.borrow_mut() = Some(CdState { info, meta, cover: None });
        u.cd_releases.borrow_mut().clear();
        self.fill_cd();
        u.cd_status.set_visible(false);
        u.cd_body.set_visible(true);
        self.refresh_sidebar();
        self.toast(&format!("CD mit {n} Titeln gelesen – suche bei MusicBrainz …"));
        let a = self.clone();
        glib::spawn_future_local(async move {
            let res = gio::spawn_blocking(move || net::lookup(discid.as_deref(), toc.as_deref())).await;
            if let Ok((rels, err)) = res {
                a.cd_mb_done(rels, err);
            }
        });
    }

    fn cd_mb_done(self: &Rc<Self>, rels: Vec<net::Release>, err: Option<String>) {
        let Some(u) = self.ui() else { return };
        if self.cd.borrow().is_none() {
            return;
        }
        if let Some(e) = err {
            self.toast(&format!("{e} – du kannst Album und Titel selbst eintragen"));
        }
        let labels: Vec<String> = rels
            .iter()
            .map(|r| {
                let y = if r.year.is_empty() { String::new() } else { format!(" ({})", r.year) };
                let c = if r.country.is_empty() { String::new() } else { format!(" [{}]", r.country) };
                format!("{} – {}{y}{c}", r.artist, r.title)
            })
            .collect();
        let has = !rels.is_empty();
        *u.cd_releases.borrow_mut() = rels;
        let l: Vec<&str> = if labels.is_empty() { vec!["Keine Daten gefunden"] } else { labels.iter().map(|s| s.as_str()).collect() };
        u.cd_release.set_model(Some(&gtk::StringList::new(&l)));
        u.cd_release.set_sensitive(has);
        if has {
            u.cd_release.set_selected(0);
            self.cd_release_changed();
        }
    }

    fn cd_release_changed(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        let i = u.cd_release.selected() as usize;
        let Some(rel) = u.cd_releases.borrow().get(i).cloned() else { return };
        {
            let mut cd = self.cd.borrow_mut();
            let Some(cd) = cd.as_mut() else { return };
            cd.meta = RipMeta {
                album: rel.title.clone(),
                artist: rel.artist.clone(),
                year: rel.year.clone(),
                genre: rel.genre.clone(),
                disc: rel.disc,
                discs: rel.discs,
                track_count: cd.info.tracks.len() as u32,
                mb_release: rel.mb_release.clone(),
            };
            for t in cd.info.tracks.iter_mut() {
                if let Some(m) = rel.tracks.iter().find(|m| m.number == t.number) {
                    t.title = m.title.clone();
                    t.artist = m.artist.clone();
                    t.mb_recording = m.mb_recording.clone();
                }
            }
            cd.cover = None;
        }
        self.fill_cd();
        if self.settings.borrow().import_cover {
            let a = self.clone();
            let mbid = rel.mb_release.clone();
            glib::spawn_future_local(async move {
                let m2 = mbid.clone();
                let res = gio::spawn_blocking(move || net::fetch_release_cover(&m2).or_else(|| net::find_and_fetch(&rel.artist, &rel.title))).await;
                if let Ok(Some(data)) = res {
                    let ok = a.cd.borrow().as_ref().map(|c| c.meta.mb_release == mbid).unwrap_or(false);
                    if ok {
                        if let Some(c) = a.cd.borrow_mut().as_mut() {
                            c.cover = Some(data.clone());
                        }
                        if let (Some(u), Some(t)) = (a.ui(), texture_from_bytes(&data)) {
                            u.cd_cover.set_paintable(Some(&t));
                        }
                    }
                }
            });
        }
    }

    fn fill_cd(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        let Some(cd) = self.cd.borrow().clone() else { return };
        u.cd_album.set_text(&cd.meta.album);
        u.cd_artist.set_text(&cd.meta.artist);
        u.cd_year.set_text(&cd.meta.year);
        u.cd_genre.set_text(&cd.meta.genre);
        let tex = cd.cover.as_deref().and_then(texture_from_bytes).or_else(|| u.placeholder.clone());
        u.cd_cover.set_paintable(tex.as_ref());
        while let Some(r) = u.cd_list.first_child() {
            u.cd_list.remove(&r);
        }
        let mut rows = Vec::new();
        for t in &cd.info.tracks {
            let row = gtk::ListBoxRow::new();
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let chk = gtk::CheckButton::new();
            chk.set_active(true);
            chk.set_tooltip_text(Some("Importieren"));
            b.append(&chk);
            b.append(&label(&format!("{:02}", t.number), "track-num", 0.0));
            let ent = gtk::Entry::new();
            ent.set_text(if t.title.is_empty() { "" } else { &t.title });
            if t.title.is_empty() {
                ent.set_text(&format!("Titel {}", t.number));
            }
            ent.set_hexpand(true);
            ent.add_css_class("flat");
            b.append(&ent);
            let st = gtk::Image::new();
            b.append(&st);
            b.append(&label(&fmt_secs(t.length_s), "dim mono", 1.0));
            let pb = gtk::Button::from_icon_name("media-playback-start-symbolic");
            pb.add_css_class("flat");
            let a = self.clone();
            let n = t.number;
            pb.connect_clicked(move |_| {
                a.cd_collect();
                a.play_cd(n as usize - 1);
            });
            b.append(&pb);
            row.set_child(Some(&b));
            u.cd_list.append(&row);
            rows.push((t.clone(), chk, ent, st));
        }
        *u.cd_rows.borrow_mut() = rows;
        self.update_cd_target();
    }

    /// Eingaben übernehmen; liefert die zum Import ausgewählten Titel.
    fn cd_collect(&self) -> Vec<DiscTrack> {
        let Some(u) = self.ui() else { return Vec::new() };
        let mut sel = Vec::new();
        let mut cd = self.cd.borrow_mut();
        let Some(cd) = cd.as_mut() else { return sel };
        let txt = |e: &adw::EntryRow| e.text().trim().to_string();
        cd.meta.album = Some(txt(&u.cd_album)).filter(|s| !s.is_empty()).unwrap_or_else(|| "Audio-CD".into());
        cd.meta.artist = Some(txt(&u.cd_artist)).filter(|s| !s.is_empty()).unwrap_or_else(|| "Unbekannter Interpret".into());
        cd.meta.year = txt(&u.cd_year).chars().take(4).collect();
        cd.meta.genre = txt(&u.cd_genre);
        for (t, chk, ent, _) in u.cd_rows.borrow().iter() {
            let title = ent.text().trim().to_string();
            let title = if title.is_empty() { format!("Titel {}", t.number) } else { title };
            if let Some(ct) = cd.info.tracks.iter_mut().find(|x| x.number == t.number) {
                ct.title = title.clone();
            }
            if chk.is_active() {
                let mut tt = t.clone();
                tt.title = title;
                sel.push(tt);
            }
        }
        sel
    }

    fn update_cd_target(&self) {
        if let Some(u) = self.ui() {
            u.cd_target.set_label(&format!(
                "Ziel: {}   ·   Fehlerkorrektur: {}",
                self.import_dir(),
                if self.settings.borrow().import_paranoia { "an (cdparanoia)" } else { "aus" }
            ));
        }
    }

    fn start_import(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        if self.cd.borrow().is_none() {
            return;
        }
        let running = u.ripper.borrow().clone();
        if let Some(r) = running {
            if r.running() {
                r.cancel();
                return;
            }
        }
        let sel = self.cd_collect();
        if sel.is_empty() {
            self.toast("Keine Titel ausgewählt");
            return;
        }
        if self.engine.uri().map(|x| x.starts_with("cdda://")).unwrap_or(false) {
            self.stop();
        }
        let fmt = u.fmt_ids.get(u.cd_fmt.selected() as usize).cloned().unwrap_or_else(|| ripper::DEFAULT_FORMAT.into());
        let cd = self.cd.borrow().clone().unwrap_or_default();
        let base = self.import_dir();
        let r = Ripper::new(cd.info.device.clone(), cd.meta.clone(), sel, fmt, base, cd.cover.clone(),
                            self.settings.borrow().import_paranoia, None);
        let a1 = self.clone();
        let a2 = self.clone();
        let a3 = self.clone();
        let rw = Rc::downgrade(&r);
        r.connect(
            Rc::new(move |i, frac, total| a1.rip_progress(i, frac, total)),
            Rc::new(move |n, p| a2.rip_track_done(n, &p)),
            Rc::new(move |ok, err| {
                if let Some(r) = rw.upgrade() {
                    a3.rip_finished(&r, ok, &err);
                }
            }),
        );
        u.cd_import_btn.set_label("Abbrechen");
        u.cd_import_btn.remove_css_class("suggested-action");
        u.cd_import_btn.add_css_class("destructive-action");
        u.cd_progress.set_visible(true);
        u.cd_progress.set_fraction(0.0);
        for (_, _, _, st) in u.cd_rows.borrow().iter() {
            st.set_icon_name(None);
        }
        *u.ripper.borrow_mut() = Some(r.clone());
        r.start();
    }

    fn rip_progress(&self, i: usize, frac: f64, total: f64) {
        let Some(u) = self.ui() else { return };
        u.cd_progress.set_fraction(total);
        let r = u.ripper.borrow().clone();
        let Some(r) = r else { return };
        let Some(t) = r.tracks.get(i.min(r.tracks.len().saturating_sub(1))) else { return };
        u.cd_progress.set_text(Some(&format!("Titel {} von {}: {}  ·  {} %", i + 1, r.tracks.len(), t.title, (total * 100.0).round())));
        for (tt, _, _, st) in u.cd_rows.borrow().iter() {
            if tt.number == t.number && frac < 1.0 {
                st.set_icon_name(Some("media-record-symbolic"));
            }
        }
    }

    fn rip_track_done(&self, number: u32, path: &str) {
        if let Some(u) = self.ui() {
            for (tt, _, _, st) in u.cd_rows.borrow().iter() {
                if tt.number == number {
                    st.set_icon_name(Some("object-select-symbolic"));
                }
            }
        }
        self.lib.borrow_mut().add_file(path);
    }

    fn rip_finished(self: &Rc<Self>, r: &Rc<Ripper>, ok: usize, err: &str) {
        let Some(u) = self.ui() else { return };
        u.cd_import_btn.set_label("Importieren");
        u.cd_import_btn.remove_css_class("destructive-action");
        u.cd_import_btn.add_css_class("suggested-action");
        if !err.is_empty() {
            u.cd_progress.set_text(Some(&format!("{ok} Titel importiert – {err}")));
            self.toast(&format!("CD-Import: {err}"));
        } else {
            u.cd_progress.set_text(Some(&format!("Fertig: {ok} Titel importiert")));
            self.toast(&format!("CD importiert: {ok} Titel in der Mediathek"));
            if self.settings.borrow().import_eject {
                ripper::eject(&r.device);
            }
        }
        self.lib.borrow().save();
        let base = r.base_dir.clone();
        let inside = self.locations().iter().any(|p| base == *p || base.starts_with(&format!("{}/", p.trim_end_matches('/'))));
        if !inside && base != glib::home_dir().to_string_lossy() && self.locations().len() < MAX_LOCATIONS {
            self.settings.borrow_mut().locations.push(base);
            self.save_settings();
        }
        self.refresh_all();
    }

    fn eject_cd(self: &Rc<Self>) {
        if self.engine.uri().map(|x| x.starts_with("cdda://")).unwrap_or(false) {
            self.stop();
        }
        ripper::eject(&self.drive());
        *self.cd.borrow_mut() = None;
        if let Some(u) = self.ui() {
            u.cd_status.set_title("Audio-CD");
            u.cd_status.set_description(Some("Lege eine Audio-CD ein und klicke auf „CD lesen“."));
            u.cd_status.set_visible(true);
            u.cd_body.set_visible(false);
        }
        self.refresh_sidebar();
    }

    // ================================================================ Dialoge
    fn alert(&self, heading: &str, body: &str, extra: Option<&gtk::Widget>, responses: &[(&str, &str)], default: Option<&str>) -> adw::AlertDialog {
        let d = adw::AlertDialog::new(Some(heading), if body.is_empty() { None } else { Some(body) });
        for (id, l) in responses {
            d.add_response(id, l);
        }
        if let Some(def) = default {
            d.set_default_response(Some(def));
            d.set_response_appearance(def, adw::ResponseAppearance::Suggested);
        }
        if let Some(e) = extra {
            d.set_extra_child(Some(e));
        }
        if let Some(u) = self.ui() {
            d.present(Some(&u.win));
        }
        d
    }

    pub fn add_location_dialog(self: &Rc<Self>) {
        if self.locations().len() >= MAX_LOCATIONS {
            self.toast("Höchstens 40 Orte möglich – entferne zuerst einen Ort in den Einstellungen");
            return;
        }
        let d = gtk::FileDialog::builder().title("Musikordner hinzufügen").modal(true).build();
        let win = self.ui().map(|u| u.win.clone());
        let a = self.clone();
        d.select_multiple_folders(win.as_ref(), gio::Cancellable::NONE, move |res| {
            if let Ok(model) = res {
                for i in 0..model.n_items() {
                    if let Some(p) = model.item(i).and_downcast::<gio::File>().and_then(|f| f.path()) {
                        a.add_location(&p.to_string_lossy());
                    }
                }
            }
        });
    }

    pub fn open_files_dialog(self: &Rc<Self>) {
        let d = gtk::FileDialog::builder().title("Dateien öffnen").modal(true).build();
        let flt = gtk::FileFilter::new();
        flt.set_name(Some("Audio und Playlists"));
        flt.add_mime_type("audio/*");
        for e in util::AUDIO_EXT.iter().chain(util::PLAYLIST_EXT.iter()) {
            flt.add_suffix(e);
        }
        let store = gio::ListStore::new::<gtk::FileFilter>();
        store.append(&flt);
        d.set_filters(Some(&store));
        let win = self.ui().map(|u| u.win.clone());
        let a = self.clone();
        d.open_multiple(win.as_ref(), gio::Cancellable::NONE, move |res| {
            if let Ok(model) = res {
                let paths: Vec<String> = (0..model.n_items())
                    .filter_map(|i| model.item(i).and_downcast::<gio::File>().and_then(|f| f.path()))
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                a.open_paths(&paths);
            }
        });
    }

    fn new_playlist_dialog(self: &Rc<Self>, initial: Vec<String>) {
        let ent = gtk::Entry::new();
        ent.set_placeholder_text(Some("Name der Playlist"));
        ent.set_activates_default(true);
        let d = self.alert("Neue Playlist", "", Some(ent.upcast_ref()), &[("cancel", "Abbrechen"), ("ok", "Anlegen")], Some("ok"));
        let a = self.clone();
        d.connect_response(None, move |_, r| {
            let name = ent.text().trim().to_string();
            if r == "ok" && !name.is_empty() {
                a.settings.borrow_mut().playlists.entry(name).or_default().extend(initial.clone());
                a.save_settings();
                a.refresh_sidebar();
                a.update_song_actions();
            }
        });
    }

    fn cover_search_dialog(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        let Some(album) = u.cur_album.borrow().clone() else { return };
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let q = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let e_artist = gtk::Entry::new();
        e_artist.set_text(&album.artist);
        e_artist.set_hexpand(true);
        let e_album = gtk::Entry::new();
        e_album.set_text(&album.album);
        e_album.set_hexpand(true);
        let go = gtk::Button::from_icon_name("system-search-symbolic");
        q.append(&e_artist);
        q.append(&e_album);
        q.append(&go);
        bx.append(&q);
        let flow = gtk::FlowBox::new();
        flow.set_max_children_per_line(4);
        flow.set_min_children_per_line(2);
        flow.set_selection_mode(gtk::SelectionMode::None);
        flow.set_homogeneous(true);
        flow.set_row_spacing(8);
        flow.set_column_spacing(8);
        let sc = gtk::ScrolledWindow::new();
        sc.set_min_content_height(380);
        sc.set_min_content_width(600);
        sc.set_child(Some(&flow));
        bx.append(&sc);
        let status = label("Suche …", "dim", 0.0);
        bx.append(&status);
        let d = self.alert("Cover suchen", &format!("{} – {}", album.artist, album.album), Some(bx.upcast_ref()), &[("cancel", "Schließen")], None);
        let paths: Vec<String> = album.tracks.iter().map(|t| t.path.clone()).collect();

        let search: Rc<dyn Fn()> = {
            let (a, flow, status, ea, eb, d, paths) = (self.clone(), flow.clone(), status.clone(), e_artist.clone(), e_album.clone(), d.clone(), paths.clone());
            Rc::new(move || {
                status.set_label("Suche …");
                let (artist, alb) = (ea.text().to_string(), eb.text().to_string());
                let (a, flow, status, d, paths) = (a.clone(), flow.clone(), status.clone(), d.clone(), paths.clone());
                glib::spawn_future_local(async move {
                    let cands = gio::spawn_blocking(move || net::search(&artist, &alb, 8)).await.unwrap_or_default();
                    flow.remove_all();
                    status.set_label(&if cands.is_empty() {
                        "Nichts gefunden – Suchbegriffe ändern".to_string()
                    } else {
                        format!("{} Treffer – zum Übernehmen anklicken", cands.len())
                    });
                    for c in cands {
                        let b = gtk::Button::new();
                        b.add_css_class("flat");
                        let v = gtk::Box::new(gtk::Orientation::Vertical, 4);
                        let pic = cover_picture(140, "cover");
                        if let Some(u) = a.ui() {
                            pic.set_paintable(u.placeholder.as_ref());
                        }
                        v.append(&pic);
                        v.append(&label(&c.title, "tile-title", 0.0));
                        v.append(&label(&format!("{} · {} · {}", c.artist, if c.year.is_empty() { "–" } else { c.year.as_str() }, c.source), "tile-sub", 0.0));
                        b.set_child(Some(&v));
                        flow.append(&b);
                        let thumb = c.thumb.clone();
                        let p2 = pic.clone();
                        glib::spawn_future_local(async move {
                            if let Ok(Some(data)) = gio::spawn_blocking(move || net::download_thumb(&thumb)).await {
                                if let Some(t) = texture_from_bytes(&data) {
                                    p2.set_paintable(Some(&t));
                                }
                            }
                        });
                        let (a, status, d, paths) = (a.clone(), status.clone(), d.clone(), paths.clone());
                        b.connect_clicked(move |_| {
                            status.set_label("Lade Cover …");
                            let c = c.clone();
                            let (a, status, d, paths) = (a.clone(), status.clone(), d.clone(), paths.clone());
                            glib::spawn_future_local(async move {
                                match gio::spawn_blocking(move || net::download(&c)).await {
                                    Ok(Some(data)) => {
                                        let to_folder = a.settings.borrow().covers_to_folder;
                                        let (_, written) = a.lib.borrow_mut().set_album_cover(&paths, &data, to_folder);
                                        a.toast(&match written.first() {
                                            Some(w) => format!("Cover gesetzt und als {} gespeichert",
                                                               std::path::Path::new(w).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
                                            None => "Cover gesetzt".to_string(),
                                        });
                                        d.close();
                                        a.album_cover_changed();
                                    }
                                    _ => status.set_label("Download fehlgeschlagen"),
                                }
                            });
                        });
                    }
                });
            })
        };
        let s1 = search.clone();
        go.connect_clicked(move |_| s1());
        let s2 = search.clone();
        e_album.connect_activate(move |_| s2());
        let s3 = search.clone();
        e_artist.connect_activate(move |_| s3());
        search();
    }

    pub fn show_preferences(self: &Rc<Self>) {
        let Some(u) = self.ui() else { return };
        let win = adw::PreferencesDialog::new();
        let s = self.settings.borrow().clone();

        let page = adw::PreferencesPage::builder().title("Mediathek").icon_name("folder-music-symbolic").build();
        let grp = adw::PreferencesGroup::builder()
            .title(format!("Orte ({} von {MAX_LOCATIONS})", s.locations.len()))
            .description("Ordner, die thisismade MMP-1 nach Musik durchsucht – auch externe Laufwerke und Netzwerkfreigaben.")
            .build();
        let add = gtk::Button::from_icon_name("list-add-symbolic");
        add.set_valign(gtk::Align::Center);
        add.add_css_class("flat");
        add.set_tooltip_text(Some("Ort hinzufügen"));
        {
            let (a, w) = (self.clone(), win.clone());
            add.connect_clicked(move |_| {
                w.close();
                a.add_location_dialog();
            });
        }
        grp.set_header_suffix(Some(&add));
        for p in &s.locations {
            let name = std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.clone());
            let row = adw::ActionRow::builder().title(name).subtitle(p.as_str()).build();
            row.add_suffix(&label(&format!("{} Titel", self.lib.borrow().count_in(p)), "dim", 1.0));
            let rm = gtk::Button::from_icon_name("user-trash-symbolic");
            rm.set_valign(gtk::Align::Center);
            rm.add_css_class("flat");
            rm.set_tooltip_text(Some("Ort entfernen (Dateien bleiben erhalten)"));
            let (a, g, r, path) = (self.clone(), grp.clone(), row.clone(), p.clone());
            rm.connect_clicked(move |_| {
                a.remove_location(&path);
                g.remove(&r);
            });
            row.add_suffix(&rm);
            grp.add(&row);
        }
        page.add(&grp);
        let g2 = adw::PreferencesGroup::builder().title("Album-Artwork").build();
        let r1 = adw::SwitchRow::builder()
            .title("Fehlende Cover automatisch im Internet suchen")
            .subtitle("MusicBrainz / Cover Art Archive, ersatzweise iTunes und Deezer")
            .active(s.auto_covers)
            .build();
        {
            let a = self.clone();
            r1.connect_active_notify(move |r| {
                a.settings.borrow_mut().auto_covers = r.is_active();
                a.save_settings();
            });
        }
        let r2 = adw::SwitchRow::builder()
            .title("Gefundene Cover in den Album-Ordner speichern")
            .subtitle("als cover.jpg – nur wenn dort noch keine Grafik liegt")
            .active(s.covers_to_folder)
            .build();
        {
            let a = self.clone();
            r2.connect_active_notify(move |r| {
                a.settings.borrow_mut().covers_to_folder = r.is_active();
                a.save_settings();
            });
        }
        g2.add(&r1);
        g2.add(&r2);
        page.add(&g2);
        win.add(&page);

        let page2 = adw::PreferencesPage::builder().title("CD-Import").icon_name("media-optical-cd-audio-symbolic").build();
        let g3 = adw::PreferencesGroup::builder().title("Import").build();
        let fmts = ripper::available_formats();
        let names: Vec<&str> = fmts.iter().map(|f| f.1.as_str()).collect();
        let fr = adw::ComboRow::builder().title("Format").model(&gtk::StringList::new(&names)).build();
        if let Some(i) = fmts.iter().position(|f| f.0 == s.import_format) {
            fr.set_selected(i as u32);
        }
        {
            let a = self.clone();
            let ids: Vec<String> = fmts.iter().map(|f| f.0.clone()).collect();
            fr.connect_selected_notify(move |r| {
                if let Some(id) = ids.get(r.selected() as usize) {
                    a.settings.borrow_mut().import_format = id.clone();
                    a.save_settings();
                    if let Some(u) = a.ui() {
                        if let Some(i) = u.fmt_ids.iter().position(|x| x == id) {
                            u.cd_fmt.set_selected(i as u32);
                        }
                    }
                }
            });
        }
        g3.add(&fr);
        let dr = adw::ActionRow::builder().title("Zielordner").subtitle(self.import_dir()).build();
        let ch = gtk::Button::with_label("Ändern …");
        ch.set_valign(gtk::Align::Center);
        {
            let (a, dr2) = (self.clone(), dr.clone());
            ch.connect_clicked(move |_| {
                let d = gtk::FileDialog::builder().title("Zielordner für CD-Importe").build();
                let (a, dr3) = (a.clone(), dr2.clone());
                let win = a.ui().map(|u| u.win.clone());
                d.select_folder(win.as_ref(), gio::Cancellable::NONE, move |res| {
                    if let Ok(Some(p)) = res.map(|f| f.path()) {
                        let ps = p.to_string_lossy().to_string();
                        a.settings.borrow_mut().import_dir = ps.clone();
                        a.save_settings();
                        dr3.set_subtitle(&ps);
                        a.update_cd_target();
                    }
                });
            });
        }
        dr.add_suffix(&ch);
        g3.add(&dr);
        type Get = fn(&crate::app::Settings) -> bool;
        type Set = fn(&mut crate::app::Settings, bool);
        let sw: [(&str, &str, Get, Set); 3] = [
            ("Fehlerkorrektur (cdparanoia)", "Langsamer, aber exakte Kopie auch bei Kratzern", |s| s.import_paranoia, |s, v| s.import_paranoia = v),
            ("Cover laden", "Albumcover aus dem Internet einbetten", |s| s.import_cover, |s, v| s.import_cover = v),
            ("Nach dem Import auswerfen", "", |s| s.import_eject, |s, v| s.import_eject = v),
        ];
        for (t, sub, get, set) in sw {
            let r = adw::SwitchRow::builder().title(t).subtitle(sub).active(get(&s)).build();
            let a = self.clone();
            r.connect_active_notify(move |r| {
                set(&mut a.settings.borrow_mut(), r.is_active());
                a.save_settings();
                a.update_cd_target();
            });
            g3.add(&r);
        }
        page2.add(&g3);
        page2.add(
            &adw::PreferencesGroup::builder()
                .title("Hinweis")
                .description(
                    "Beim Import wird nichts umgerechnet: CD-Audio bleibt 44,1 kHz / 16 bit (Ausnahme Opus: das Format kennt \
                     nur 48 kHz). Die Titel landen in <Ziel>/<Interpret>/<Album>/.",
                )
                .build(),
        );
        win.add(&page2);

        let page3 = adw::PreferencesPage::builder().title("Wiedergabe").icon_name("audio-speakers-symbolic").build();
        page3.add(
            &adw::PreferencesGroup::builder()
                .title("Bit-perfect")
                .description(
                    "thisismade MMP-1 verändert die Auflösung nicht: kein Resampling, keine Software-Lautstärke, keine Umrechnung – bei \
                     Tempo 100 % und Lautstärke 100 % (dann leuchtet BIT-PERFECT im Display). Damit PipeWire die Abtastrate des \
                     Titels übernimmt, kann in ~/.config/pipewire/pipewire.conf.d/ default.clock.allowed-rates gesetzt werden \
                     (z. B. [ 44100 48000 88200 96000 176400 192000 ]).",
                )
                .build(),
        );
        win.add(&page3);
        win.present(Some(&u.win));
    }

    pub fn show_about(&self) {
        let Some(u) = self.ui() else { return };
        let d = adw::AboutDialog::builder()
            .application_name(APP_NAME)
            .application_icon(APP_ID)
            .developer_name("thisismade")
            .version(VERSION)
            .website(HOMEPAGE)
            .license_type(gtk::License::Bsd3)
            .comments("Musik-Mediathek-Player für GNOME (Rust) – CDP-2-Display trifft Mediathek.\nSpielt alle Formate, die GStreamer kennt, bit-perfect; importiert Audio-CDs.")
            .build();
        d.present(Some(&u.win));
    }

    pub fn show_shortcuts(&self) {
        let l = gtk::Label::new(None);
        l.set_xalign(0.0);
        l.set_markup(
            "<tt>Leertaste</tt>  Abspielen/Pause\n<tt>Strg+→ / Strg+←</tt>  nächster/vorheriger Titel\n\
             <tt>Shift+→ / Shift+←</tt>  ±10 s\n<tt>Strg+.</tt>  Stopp\n<tt>Strg+F</tt>  Suchen\n<tt>Strg+O</tt>  Ort hinzufügen\n\
             <tt>Strg+Shift+O</tt>  Dateien öffnen\n<tt>Strg+R</tt>  neu einlesen\n<tt>Strg+D</tt>  Audio-CD\n\
             <tt>Strg+,</tt>  Einstellungen\n<tt>Strg+Q</tt>  Beenden\n\nDisplay anklicken: vergangene Zeit ↔ Restzeit · \
             Disc im Deck drehen: spulen · Medientasten und GNOME-Mediensteuerung über MPRIS",
        );
        self.alert("Tastenkürzel", "", Some(l.upcast_ref()), &[("cancel", "Schließen")], None);
    }

    #[allow(dead_code)]
    pub fn music_dir(&self) -> String {
        music_dir()
    }
}

#[allow(dead_code)]
fn _unused(_: gsk::RenderNode) {}
