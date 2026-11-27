"""Zeichnungen im Stil des thisismade CDP-2: rotes 7-Segment-Display mit Pegel und Disc.

Das Display wird in Geräteeinheiten (DISP_W x DISP_H) gezeichnet und auf die
Widget-Größe skaliert – wie beim CDP-2.
"""
import math
import time

import cairo

FONT = "Inter"
MONO = "monospace"

TXT = (0.12, 0.12, 0.13)
TXT_DIM = (0.50, 0.50, 0.52)
LINE = (0.74, 0.74, 0.75)
ORANGE = (1.0, 0.40, 0.0)
VFD_ON = (1.0, 0.13, 0.08)
VFD_OFF = (0.20, 0.04, 0.035)
HOT_ON = (1.0, 0.62, 0.14)
HOT_OFF = (0.20, 0.11, 0.03)
GLASS = (0.06, 0.055, 0.055)

DISP_W, DISP_H = 600, 150

# ----------------------------------------------------------------- Helfer
def _rrect(cr, x, y, w, h, r):
    r = min(r, w / 2, h / 2)
    cr.new_sub_path()
    cr.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    cr.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    cr.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    cr.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    cr.close_path()


def _circle(cr, cx, cy, r):
    cr.new_sub_path()
    cr.arc(cx, cy, r, 0, 2 * math.pi)
    cr.close_path()


def _rgb(cr, c, a=1.0):
    cr.set_source_rgba(c[0], c[1], c[2], a)


def _text(cr, s, x, y, size, color=TXT, align="center", bold=False):
    cr.select_font_face(FONT, cairo.FONT_SLANT_NORMAL,
                        cairo.FONT_WEIGHT_BOLD if bold else cairo.FONT_WEIGHT_NORMAL)
    cr.set_font_size(size)
    adv = cr.text_extents(s).x_advance
    if align == "center":
        x -= adv / 2
    elif align == "right":
        x -= adv
    _rgb(cr, color)
    cr.move_to(x, y)
    cr.show_text(s)


def _lin(y0, y1, c0, c1):
    g = cairo.LinearGradient(0, y0, 0, y1)
    g.add_color_stop_rgb(0, *c0)
    g.add_color_stop_rgb(1, *c1)
    return g


# ----------------------------------------------------------------- 7 Segmente
SEG = {
    "0": "abcdef", "1": "bc", "2": "abged", "3": "abgcd", "4": "fgbc", "5": "afgcd",
    "6": "afgedc", "7": "abc", "8": "abcdefg", "9": "abcdfg", "-": "g", " ": "", "_": "d",
    "A": "abcefg", "b": "cdefg", "C": "adef", "c": "deg", "d": "bcdeg", "E": "adefg",
    "F": "aefg", "G": "acdef", "H": "bcefg", "h": "cefg", "I": "ef", "i": "e", "J": "bcde",
    "L": "def", "n": "ceg", "o": "cdeg", "O": "abcdef", "P": "abefg", "q": "abcfg", "r": "eg",
    "S": "afgcd", "t": "defg", "U": "bcdef", "V": "bcdef", "u": "cde", "y": "bcdfg", "Y": "bcdfg",
    "=": "dg",
}


def _seg_char(ch):
    for c in (ch, ch.upper(), ch.lower()):
        if c in SEG:
            return SEG[c]
    return ""


def _digit(cr, x, y, w, h, ch, on_col=VFD_ON, off_col=VFD_OFF):
    t = max(2.0, w * 0.17)
    sk = 0.08
    hh = h / 2
    lit = _seg_char(ch)

    def P(px, py):
        return x + px + (h - py) * sk, y + py

    def hseg(px, py, L):
        return [(px, py), (px + t / 2, py - t / 2), (px + L - t / 2, py - t / 2),
                (px + L, py), (px + L - t / 2, py + t / 2), (px + t / 2, py + t / 2)]

    def vseg(px, py, L):
        return [(px, py), (px + t / 2, py + t / 2), (px + t / 2, py + L - t / 2),
                (px, py + L), (px - t / 2, py + L - t / 2), (px - t / 2, py + t / 2)]

    g = 1.0
    segs = {
        "a": hseg(t / 2 + g, t / 2, w - t - 2 * g), "g": hseg(t / 2 + g, hh, w - t - 2 * g),
        "d": hseg(t / 2 + g, h - t / 2, w - t - 2 * g),
        "f": vseg(t / 2, t / 2 + g, hh - t / 2 - 2 * g), "e": vseg(t / 2, hh + g, hh - t / 2 - 2 * g),
        "b": vseg(w - t / 2, t / 2 + g, hh - t / 2 - 2 * g),
        "c": vseg(w - t / 2, hh + g, hh - t / 2 - 2 * g),
    }
    for name, pts in segs.items():
        cr.new_path()
        for i, (px, py) in enumerate(pts):
            X, Y = P(px, py)
            (cr.move_to if i == 0 else cr.line_to)(X, Y)
        cr.close_path()
        _rgb(cr, on_col if name in lit else off_col)
        cr.fill()


def _digits(cr, text, x, y, w, h, pitch, on_col=None, off_col=None):
    for i, c in enumerate(text):
        _digit(cr, x + i * pitch, y, w, h, c, on_col or VFD_ON, off_col or VFD_OFF)




# ----------------------------------------------------------------- Display
def draw_display(cr, w, h, st):
    """st: SimpleNamespace mit track, total, time, title, res, tempo, vol, vu, peaks,
    repeat, shuffle, keylock, paused, remain, bitperfect, msg."""
    s = min(w / DISP_W, h / DISP_H)
    ox, oy = (w - DISP_W * s) / 2, (h - DISP_H * s) / 2
    cr.save()
    cr.translate(ox, oy)
    cr.scale(s, s)
    _rrect(cr, 0, 0, DISP_W, DISP_H, 10)
    _rgb(cr, GLASS)
    cr.fill()
    # leichter Glanz wie beim CDP-2
    g = cairo.LinearGradient(0, 0, 0, DISP_H)
    g.add_color_stop_rgba(0, 1, 1, 1, 0.05)
    g.add_color_stop_rgba(0.5, 1, 1, 1, 0.0)
    _rrect(cr, 0, 0, DISP_W, DISP_H, 10)
    cr.set_source(g)
    cr.fill()
    _rrect(cr, 0.5, 0.5, DISP_W - 1, DISP_H - 1, 10)
    cr.set_source_rgba(0, 0, 0, 0.6)
    cr.set_line_width(1)
    cr.stroke()

    on = VFD_ON
    dw, dh, pitch = 24, 42, 31
    x, y = 16, 30
    msg = getattr(st, "msg", "")
    if msg:
        _digits(cr, (msg + " " * 12)[:12], x, y, dw, dh, pitch, on, VFD_OFF)
    else:
        _text(cr, "TRACK", x, 22, 10, on, align="left")
        _text(cr, "TOTAL", x + 108, 22, 10, on, align="left")
        _text(cr, "TIME", x + 216, 22, 10, on, align="left")
        _digits(cr, st.track, x, y, dw, dh, pitch, on, VFD_OFF)
        _digits(cr, st.total, x + 108, y, dw, dh, pitch, on, VFD_OFF)
        tm = (st.time + " " * 6)[:6]          # "MMM:SS" → 3 Ziffern, Doppelpunkt, 2 Ziffern
        _digits(cr, tm[0:3], x + 216, y, dw, dh, pitch, on, VFD_OFF)
        for dy in (13, 29):
            _circle(cr, x + 216 + 3 * pitch + 2 + (42 - dy) * 0.08, y + dy, 2.8)
            _rgb(cr, on)
            cr.fill()
        _digits(cr, tm[4:6], x + 216 + 3 * pitch + 10, y, dw, dh, pitch, on, VFD_OFF)
    # Anzeigen rechts
    ind = [("REPEAT 1" if st.repeat == 2 else "REPEAT", st.repeat > 0), ("SHUFFLE", st.shuffle),
           ("KEY LOCK", st.keylock), ("PAUSE", st.paused), ("REMAIN", st.remain),
           ("BIT-PERFECT", st.bitperfect)]
    for i, (t, a) in enumerate(ind):
        _text(cr, t, DISP_W - 14, 20 + i * 12.5, 9, on if a else VFD_OFF, align="right")
    # Titelzeile: Interpret – Titel (Laufschrift) und rechts Auflösung · Format
    _title_line(cr, st.title, st.res, 14, 95, DISP_W - 28, on)
    # untere Zeile: Tempo, Lautstärke, Pegel
    by = 112
    _text(cr, "TEMPO", 16, by - 3, 9, on, align="left")
    _digits(cr, st.tempo, 16, by + 1, 13, 23, 17, on, VFD_OFF)
    _text(cr, "%", 70, by + 23, 11, on, align="left")
    _text(cr, "VOL", 92, by - 3, 9, on, align="left")
    _digits(cr, st.vol, 92, by + 1, 13, 23, 17, on, VFD_OFF)
    mx, n = 166, 34
    seg = (DISP_W - 14 - mx - 14) / n
    for row in (0, 1):
        yy = by + row * 13
        _text(cr, "LR"[row], mx, yy + 9, 9, on, align="left")
        lit = int(round(max(0.0, min(1.0, st.vu[row])) * n))
        pk = int(round(max(0.0, min(1.0, st.peaks[row])) * n))
        for i in range(n):
            cr.rectangle(mx + 14 + i * seg, yy, seg - 2.2, 9)
            hot = i >= n - 6
            col, off = (HOT_ON, HOT_OFF) if hot else (on, VFD_OFF)
            _rgb(cr, col if (i < lit or (pk and i == pk - 1)) else off)
            cr.fill()
    cr.restore()
    return s, ox, oy


def _title_line(cr, title, res, x, ty, w, col):
    cr.select_font_face(FONT, cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(11.5)
    rw = cr.text_extents(res).x_advance if res else 0
    if res:
        _rgb(cr, col)
        cr.move_to(x + w - rw, ty)
        cr.show_text(res)
    if not title:
        return
    box_x, box_w = x, w - rw - (18 if res else 0)
    tw = cr.text_extents(title).x_advance
    cr.save()
    cr.rectangle(box_x, ty - 13, box_w, 18)
    cr.clip()
    _rgb(cr, col)
    if tw <= box_w:
        cr.move_to(box_x, ty)
        cr.show_text(title)
    else:
        gap = 60
        off = (time.monotonic() * 28) % (tw + gap)
        for k in (0, 1):
            cr.move_to(box_x - off + k * (tw + gap), ty)
            cr.show_text(title)
    cr.restore()


# ----------------------------------------------------------------- Disc
def draw_disc(cr, cx, cy, r, angle, cover=None, lines=(), playing=False, dark=False):
    """Weiße CDP-2-Disc mit Teller, Strichmarken und Cover-Label in der Mitte."""
    # Teller
    _circle(cr, cx, cy, r * 1.09)
    _rgb(cr, (0.20, 0.20, 0.21) if dark else (0.90, 0.90, 0.895))
    cr.fill()
    _circle(cr, cx, cy, r * 1.09)
    _rgb(cr, LINE)
    cr.set_line_width(1)
    cr.stroke()
    for i in range(24):           # Skala
        a = i * math.pi / 12
        r0, r1 = r * 1.045, r * (1.085 if i % 6 == 0 else 1.065)
        cr.move_to(cx + math.cos(a) * r0, cy + math.sin(a) * r0)
        cr.line_to(cx + math.cos(a) * r1, cy + math.sin(a) * r1)
    _rgb(cr, TXT_DIM)
    cr.set_line_width(1.2)
    cr.stroke()
    cr.save()
    cr.translate(cx, cy)
    cr.rotate(angle)
    # Scheibe
    _circle(cr, 0, 0, r)
    _rgb(cr, (0.985, 0.985, 0.98))
    cr.fill_preserve()
    _rgb(cr, LINE)
    cr.stroke()
    # Cover als rundes Label
    lr = r * 0.62
    if cover is not None:
        cw, ch = cover.get_width(), cover.get_height()
        sc = 2 * lr / min(cw, ch)
        cr.save()
        _circle(cr, 0, 0, lr)
        cr.clip()
        cr.scale(sc, sc)
        cr.set_source_surface(cover, -cw / 2, -ch / 2)
        cr.paint()
        cr.restore()
    else:
        _circle(cr, 0, 0, lr)
        _rgb(cr, (0.95, 0.95, 0.945))
        cr.fill()
        for i, ln in enumerate(lines[:4]):
            _text(cr, ln, -lr * 0.55, -lr * 0.35 + i * 15, 15 if i == 0 else 10,
                  TXT if i == 0 else TXT_DIM, align="left", bold=(i == 0))
    _circle(cr, 0, 0, lr)
    _rgb(cr, LINE)
    cr.set_line_width(1)
    cr.stroke()
    # Nabe
    _circle(cr, 0, 0, r * 0.2)
    _rgb(cr, (0.90, 0.90, 0.895))
    cr.fill()
    _circle(cr, 0, 0, r * 0.11)
    _rgb(cr, (0.80, 0.80, 0.80))
    cr.fill()
    _circle(cr, 0, 0, r * 0.045)
    _rgb(cr, ORANGE)
    cr.fill()
    # Markierung am Rand (zeigt die Drehung)
    cr.rectangle(r * 0.86, -4, r * 0.1, 8)
    _rgb(cr, ORANGE)
    cr.fill()
    _text(cr, "thisismade / mmp-1", -r * 0.55, r * 0.78, 11, TXT, align="left")
    cr.restore()
