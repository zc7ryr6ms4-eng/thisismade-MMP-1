//! Zeichnungen im Stil des thisismade CDP-2: rotes 7-Segment-Display mit Pegel und Disc
//! (Helfer aus dem CDP-2r, Display/Disc wie in der Python-Fassung von MMP-1).

#![allow(clippy::too_many_arguments)]

use cairo::{Context, FontSlant, FontWeight};
use std::f64::consts::PI;

pub type Rgb = (f64, f64, f64);
pub const FONT: &str = "Inter";

pub const TXT: Rgb = (0.12, 0.12, 0.13);
pub const TXT_DIM: Rgb = (0.50, 0.50, 0.52);
pub const LINE: Rgb = (0.74, 0.74, 0.75);
pub const ORANGE: Rgb = (1.0, 0.40, 0.0);
pub const VFD_ON: Rgb = (1.0, 0.13, 0.08);
pub const VFD_OFF: Rgb = (0.20, 0.04, 0.035);
pub const HOT_ON: Rgb = (1.0, 0.62, 0.14);
pub const HOT_OFF: Rgb = (0.20, 0.11, 0.03);
pub const GLASS: Rgb = (0.06, 0.055, 0.055);
pub const DISP_W: f64 = 600.0;
pub const DISP_H: f64 = 150.0;

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub fn rrect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}

pub fn circle(cr: &Context, cx: f64, cy: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(cx, cy, r, 0.0, 2.0 * PI);
    cr.close_path();
}

pub fn rgb(cr: &Context, c: Rgb) {
    cr.set_source_rgba(c.0, c.1, c.2, 1.0);
}

pub fn advance(cr: &Context, s: &str) -> f64 {
    cr.text_extents(s).map(|e| e.x_advance()).unwrap_or(0.0)
}

pub fn text_font(cr: &Context, family: &str, s: &str, x: f64, y: f64, size: f64, color: Rgb, align: Align, bold: bool) {
    cr.select_font_face(
        family,
        FontSlant::Normal,
        if bold { FontWeight::Bold } else { FontWeight::Normal },
    );
    cr.set_font_size(size);
    let adv = advance(cr, s);
    let x = match align {
        Align::Center => x - adv / 2.0,
        Align::Right => x - adv,
        Align::Left => x,
    };
    rgb(cr, color);
    cr.move_to(x, y);
    let _ = cr.show_text(s);
}

pub fn text(cr: &Context, s: &str, x: f64, y: f64, size: f64, color: Rgb, align: Align, bold: bool) {
    text_font(cr, FONT, s, x, y, size, color, align, bold);
}

fn seg(c: char) -> Option<&'static str> {
    Some(match c {
        '0' => "abcdef",
        '1' => "bc",
        '2' => "abged",
        '3' => "abgcd",
        '4' => "fgbc",
        '5' => "afgcd",
        '6' => "afgedc",
        '7' => "abc",
        '8' => "abcdefg",
        '9' => "abcdfg",
        '-' => "g",
        ' ' => "",
        '_' => "d",
        'A' => "abcefg",
        'b' => "cdefg",
        'C' => "adef",
        'c' => "deg",
        'd' => "bcdeg",
        'E' => "adefg",
        'F' => "aefg",
        'G' => "acdef",
        'H' => "bcefg",
        'h' => "cefg",
        'I' => "ef",
        'i' => "e",
        'J' => "bcde",
        'L' => "def",
        'n' => "ceg",
        'o' => "cdeg",
        'O' => "abcdef",
        'P' => "abefg",
        'q' => "abcfg",
        'r' => "eg",
        'S' => "afgcd",
        't' => "defg",
        'U' => "bcdef",
        'V' => "bcdef",
        'u' => "cde",
        'y' => "bcdfg",
        'Y' => "bcdfg",
        '=' => "dg",
        _ => return None,
    })
}
fn seg_char(ch: char) -> &'static str {
    let up = ch.to_uppercase().next().unwrap_or(ch);
    let lo = ch.to_lowercase().next().unwrap_or(ch);
    seg(ch).or_else(|| seg(up)).or_else(|| seg(lo)).unwrap_or("")
}

pub fn digit(cr: &Context, x: f64, y: f64, w: f64, h: f64, ch: char, on_col: Rgb, off_col: Rgb) {
    let t = (w * 0.17).max(2.0);
    let sk = 0.08;
    let hh = h / 2.0;
    let lit = seg_char(ch);
    let p = |px: f64, py: f64| (x + px + (h - py) * sk, y + py);
    let hseg = |px: f64, py: f64, l: f64| {
        vec![
            (px, py),
            (px + t / 2.0, py - t / 2.0),
            (px + l - t / 2.0, py - t / 2.0),
            (px + l, py),
            (px + l - t / 2.0, py + t / 2.0),
            (px + t / 2.0, py + t / 2.0),
        ]
    };
    let vseg = |px: f64, py: f64, l: f64| {
        vec![
            (px, py),
            (px + t / 2.0, py + t / 2.0),
            (px + t / 2.0, py + l - t / 2.0),
            (px, py + l),
            (px - t / 2.0, py + l - t / 2.0),
            (px - t / 2.0, py + t / 2.0),
        ]
    };
    let g = 1.0;
    let segs = [
        ('a', hseg(t / 2.0 + g, t / 2.0, w - t - 2.0 * g)),
        ('g', hseg(t / 2.0 + g, hh, w - t - 2.0 * g)),
        ('d', hseg(t / 2.0 + g, h - t / 2.0, w - t - 2.0 * g)),
        ('f', vseg(t / 2.0, t / 2.0 + g, hh - t / 2.0 - 2.0 * g)),
        ('e', vseg(t / 2.0, hh + g, hh - t / 2.0 - 2.0 * g)),
        ('b', vseg(w - t / 2.0, t / 2.0 + g, hh - t / 2.0 - 2.0 * g)),
        ('c', vseg(w - t / 2.0, hh + g, hh - t / 2.0 - 2.0 * g)),
    ];
    for (name, pts) in segs.iter() {
        cr.new_path();
        for (i, (px, py)) in pts.iter().enumerate() {
            let (xx, yy) = p(*px, *py);
            if i == 0 {
                cr.move_to(xx, yy);
            } else {
                cr.line_to(xx, yy);
            }
        }
        cr.close_path();
        rgb(cr, if lit.contains(*name) { on_col } else { off_col });
        let _ = cr.fill();
    }
}
pub fn digits(cr: &Context, text: &str, x: f64, y: f64, w: f64, h: f64, pitch: f64, on_col: Rgb, off_col: Rgb) {
    for (i, c) in text.chars().enumerate() {
        digit(cr, x + i as f64 * pitch, y, w, h, c, on_col, off_col);
    }
}

// ----------------------------------------------------------------- Display
#[derive(Clone, Default)]
pub struct DisplayState {
    pub track: String,
    pub total: String,
    pub time: String,
    pub title: String,
    pub res: String,
    pub tempo: String,
    pub vol: String,
    pub vu: [f64; 2],
    pub peaks: [f64; 2],
    pub repeat: i32,
    pub shuffle: bool,
    pub keylock: bool,
    pub paused: bool,
    pub remain: bool,
    pub bitperfect: bool,
    pub msg: String,
}

fn pad(s: &str, n: usize) -> String {
    let mut v: Vec<char> = s.chars().collect();
    v.resize(n.max(v.len()), ' ');
    v.into_iter().take(n).collect()
}

/// Display in Geräteeinheiten (DISP_W x DISP_H), auf die Widget-Größe skaliert.
pub fn draw_display(cr: &Context, w: f64, h: f64, st: &DisplayState) {
    let s = (w / DISP_W).min(h / DISP_H);
    let (ox, oy) = ((w - DISP_W * s) / 2.0, (h - DISP_H * s) / 2.0);
    cr.save().ok();
    cr.translate(ox, oy);
    cr.scale(s, s);
    rrect(cr, 0.0, 0.0, DISP_W, DISP_H, 10.0);
    rgb(cr, GLASS);
    let _ = cr.fill();
    let g = cairo::LinearGradient::new(0.0, 0.0, 0.0, DISP_H);
    g.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.05);
    g.add_color_stop_rgba(0.5, 1.0, 1.0, 1.0, 0.0);
    rrect(cr, 0.0, 0.0, DISP_W, DISP_H, 10.0);
    let _ = cr.set_source(&g);
    let _ = cr.fill();

    let on = VFD_ON;
    let (dw, dh, pitch) = (24.0, 42.0, 31.0);
    let (x, y) = (16.0, 30.0);
    if !st.msg.is_empty() {
        digits(cr, &pad(&st.msg, 12), x, y, dw, dh, pitch, on, VFD_OFF);
    } else {
        text(cr, "TRACK", x, 22.0, 10.0, on, Align::Left, false);
        text(cr, "TOTAL", x + 108.0, 22.0, 10.0, on, Align::Left, false);
        text(cr, "TIME", x + 216.0, 22.0, 10.0, on, Align::Left, false);
        digits(cr, &pad(&st.track, 3), x, y, dw, dh, pitch, on, VFD_OFF);
        digits(cr, &pad(&st.total, 3), x + 108.0, y, dw, dh, pitch, on, VFD_OFF);
        let tm: Vec<char> = pad(&st.time, 6).chars().collect();
        let mins: String = tm[0..3].iter().collect();
        let secs: String = tm[4..6].iter().collect();
        digits(cr, &mins, x + 216.0, y, dw, dh, pitch, on, VFD_OFF);
        for dy in [13.0, 29.0] {
            circle(cr, x + 216.0 + 3.0 * pitch + 2.0 + (42.0 - dy) * 0.08, y + dy, 2.8);
            rgb(cr, on);
            let _ = cr.fill();
        }
        digits(cr, &secs, x + 216.0 + 3.0 * pitch + 10.0, y, dw, dh, pitch, on, VFD_OFF);
    }
    let ind = [
        (if st.repeat == 2 { "REPEAT 1" } else { "REPEAT" }, st.repeat > 0),
        ("SHUFFLE", st.shuffle),
        ("KEY LOCK", st.keylock),
        ("PAUSE", st.paused),
        ("REMAIN", st.remain),
        ("BIT-PERFECT", st.bitperfect),
    ];
    for (i, (t, a)) in ind.iter().enumerate() {
        text(cr, t, DISP_W - 14.0, 20.0 + i as f64 * 12.5, 9.0, if *a { on } else { VFD_OFF }, Align::Right, false);
    }
    title_line(cr, &st.title, &st.res, 14.0, 95.0, DISP_W - 28.0, on);
    let by = 112.0;
    text(cr, "TEMPO", 16.0, by - 3.0, 9.0, on, Align::Left, false);
    digits(cr, &pad(&st.tempo, 3), 16.0, by + 1.0, 13.0, 23.0, 17.0, on, VFD_OFF);
    text(cr, "%", 70.0, by + 23.0, 11.0, on, Align::Left, false);
    text(cr, "VOL", 92.0, by - 3.0, 9.0, on, Align::Left, false);
    digits(cr, &pad(&st.vol, 3), 92.0, by + 1.0, 13.0, 23.0, 17.0, on, VFD_OFF);
    let (mx, n) = (166.0, 34usize);
    let seg = (DISP_W - 14.0 - mx - 14.0) / n as f64;
    for row in 0..2 {
        let yy = by + row as f64 * 13.0;
        text(cr, if row == 0 { "L" } else { "R" }, mx, yy + 9.0, 9.0, on, Align::Left, false);
        let lit = (st.vu[row].clamp(0.0, 1.0) * n as f64).round() as usize;
        let pk = (st.peaks[row].clamp(0.0, 1.0) * n as f64).round() as usize;
        for i in 0..n {
            cr.rectangle(mx + 14.0 + i as f64 * seg, yy, seg - 2.2, 9.0);
            let hot = i >= n - 6;
            let (col, off) = if hot { (HOT_ON, HOT_OFF) } else { (on, VFD_OFF) };
            rgb(cr, if i < lit || (pk > 0 && i == pk - 1) { col } else { off });
            let _ = cr.fill();
        }
    }
    cr.restore().ok();
}

fn title_line(cr: &Context, title: &str, res: &str, x: f64, ty: f64, w: f64, col: Rgb) {
    cr.select_font_face(FONT, FontSlant::Normal, FontWeight::Bold);
    cr.set_font_size(11.5);
    let rw = if res.is_empty() { 0.0 } else { advance(cr, res) };
    if !res.is_empty() {
        rgb(cr, col);
        cr.move_to(x + w - rw, ty);
        let _ = cr.show_text(res);
    }
    if title.is_empty() {
        return;
    }
    let box_w = w - rw - if res.is_empty() { 0.0 } else { 18.0 };
    let tw = advance(cr, title);
    cr.save().ok();
    cr.rectangle(x, ty - 13.0, box_w, 18.0);
    cr.clip();
    rgb(cr, col);
    if tw <= box_w {
        cr.move_to(x, ty);
        let _ = cr.show_text(title);
    } else {
        let gap = 60.0;
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let off = (t * 28.0) % (tw + gap);
        for k in 0..2 {
            cr.move_to(x - off + k as f64 * (tw + gap), ty);
            let _ = cr.show_text(title);
        }
    }
    cr.restore().ok();
}

// ----------------------------------------------------------------- Disc
/// Weiße CDP-2-Disc mit Teller, Skala und Cover-Label in der Mitte.
pub fn draw_disc(cr: &Context, cx: f64, cy: f64, r: f64, angle: f64, cover: Option<&cairo::ImageSurface>, lines: &[String]) {
    circle(cr, cx, cy, r * 1.09);
    rgb(cr, (0.90, 0.90, 0.895));
    let _ = cr.fill();
    circle(cr, cx, cy, r * 1.09);
    rgb(cr, LINE);
    cr.set_line_width(1.0);
    let _ = cr.stroke();
    for i in 0..24 {
        let a = i as f64 * PI / 12.0;
        let (r0, r1) = (r * 1.045, r * if i % 6 == 0 { 1.085 } else { 1.065 });
        cr.move_to(cx + a.cos() * r0, cy + a.sin() * r0);
        cr.line_to(cx + a.cos() * r1, cy + a.sin() * r1);
    }
    rgb(cr, TXT_DIM);
    cr.set_line_width(1.2);
    let _ = cr.stroke();
    cr.save().ok();
    cr.translate(cx, cy);
    cr.rotate(angle);
    circle(cr, 0.0, 0.0, r);
    rgb(cr, (0.985, 0.985, 0.98));
    let _ = cr.fill_preserve();
    rgb(cr, LINE);
    let _ = cr.stroke();
    let lr = r * 0.62;
    if let Some(img) = cover {
        let (cw, ch) = (img.width() as f64, img.height() as f64);
        let sc = 2.0 * lr / cw.min(ch);
        cr.save().ok();
        circle(cr, 0.0, 0.0, lr);
        cr.clip();
        cr.scale(sc, sc);
        let _ = cr.set_source_surface(img, -cw / 2.0, -ch / 2.0);
        let _ = cr.paint();
        cr.restore().ok();
    } else {
        circle(cr, 0.0, 0.0, lr);
        rgb(cr, (0.95, 0.95, 0.945));
        let _ = cr.fill();
        for (i, ln) in lines.iter().take(4).enumerate() {
            text(cr, ln, -lr * 0.55, -lr * 0.35 + i as f64 * 15.0, if i == 0 { 15.0 } else { 10.0 },
                 if i == 0 { TXT } else { TXT_DIM }, Align::Left, i == 0);
        }
    }
    circle(cr, 0.0, 0.0, lr);
    rgb(cr, LINE);
    cr.set_line_width(1.0);
    let _ = cr.stroke();
    circle(cr, 0.0, 0.0, r * 0.2);
    rgb(cr, (0.90, 0.90, 0.895));
    let _ = cr.fill();
    circle(cr, 0.0, 0.0, r * 0.11);
    rgb(cr, (0.80, 0.80, 0.80));
    let _ = cr.fill();
    circle(cr, 0.0, 0.0, r * 0.045);
    rgb(cr, ORANGE);
    let _ = cr.fill();
    cr.rectangle(r * 0.86, -4.0, r * 0.1, 8.0);
    rgb(cr, ORANGE);
    let _ = cr.fill();
    text(cr, "thisismade / mmp-1r", -r * 0.55, r * 0.78, 11.0, TXT, Align::Left, false);
    cr.restore().ok();
}

/// Punktraster-Hintergrund wie beim CDP-2.
pub fn dots(cr: &Context, w: i32, h: i32) {
    cr.set_source_rgb(0.957, 0.957, 0.949);
    let _ = cr.paint();
    cr.set_source_rgb(0.80, 0.80, 0.81);
    let mut y = 8;
    while y < h {
        let mut x = 8;
        while x < w {
            cr.rectangle(x as f64, y as f64, 1.2, 1.2);
            x += 14;
        }
        y += 14;
    }
    let _ = cr.fill();
}
