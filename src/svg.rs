//! Emisor SVG minificado (sin atributos `transform`), generador del Logo Proof Sheet de
//! 4 paneles con fuente de trazos vectorial propia, y rasterizado PNG (`resvg`, feature `png`).

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::fmt::Write as _;

use crate::geom::{det, is_ident, p, xf, Geo, Mat, Paint, Scene, Seg, Shape, P};
use crate::lint::{fmt_s, Report};

// ───────────────────────────── emisor ─────────────────────────────

/// Buffer de salida con formateo numérico minificado y buffer temporal reutilizable.
pub struct Em {
    pub out: String,
    tmp: String,
    prec: u8,
}

impl Em {
    pub fn new(cap: usize, prec: u8) -> Em {
        Em {
            out: String::with_capacity(cap),
            tmp: String::with_capacity(32),
            prec,
        }
    }
    #[inline]
    pub fn s(&mut self, t: &str) {
        self.out.push_str(t);
    }
    /// Número con `prec` decimales, sin ceros sobrantes, `-0`→`0`, `0.5`→`.5`.
    pub fn n(&mut self, v: f64) {
        let v = if v.is_finite() { v } else { 0.0 };
        // Ruta rápida: entero escalado (sin `fmt`), salida idéntica a la ruta lenta.
        const POW: [f64; 7] = [1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6];
        let prec = self.prec.min(6) as usize;
        let scaled = (v * POW[prec]).round();
        if scaled.abs() < 1e15 {
            let mut i = scaled.abs() as u64;
            if i == 0 {
                self.out.push('0');
                return;
            }
            if scaled < 0.0 {
                self.out.push('-');
            }
            let mut frac = [0u8; 6];
            let mut fl = 0;
            for _ in 0..prec {
                frac[fl] = (i % 10) as u8;
                fl += 1;
                i /= 10;
            }
            if i > 0 {
                let mut dig = [0u8; 20];
                let mut dl = 0;
                while i > 0 {
                    dig[dl] = b'0' + (i % 10) as u8;
                    dl += 1;
                    i /= 10;
                }
                for k in (0..dl).rev() {
                    self.out.push(dig[k] as char);
                }
            }
            // frac[0] es el dígito menos significativo; quitar ceros finales.
            let mut lo = 0;
            while lo < fl && frac[lo] == 0 {
                lo += 1;
            }
            if lo < fl {
                self.out.push('.');
                for k in (lo..fl).rev() {
                    self.out.push((b'0' + frac[k]) as char);
                }
            }
            return;
        }
        self.tmp.clear();
        let _ = write!(self.tmp, "{:.*}", self.prec as usize, v);
        let mut t: &str = &self.tmp;
        if t.contains('.') {
            t = t.trim_end_matches('0').trim_end_matches('.');
        }
        if t == "-0" || t.is_empty() {
            t = "0";
        }
        if let Some(r) = t.strip_prefix("0.") {
            self.out.push('.');
            self.out.push_str(r);
        } else if let Some(r) = t.strip_prefix("-0.") {
            self.out.push_str("-.");
            self.out.push_str(r);
        } else {
            self.out.push_str(t);
        }
    }
    #[inline]
    pub fn pt(&mut self, q: P) {
        self.n(q.x);
        self.out.push(' ');
        self.n(q.y);
    }
    pub fn attr(&mut self, name: &str, v: f64) {
        self.out.push(' ');
        self.out.push_str(name);
        self.out.push_str("=\"");
        self.n(v);
        self.out.push('"');
    }
    pub fn color(&mut self, c: u32) {
        let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
        if r % 17 == 0 && g % 17 == 0 && b % 17 == 0 {
            let _ = write!(self.out, "#{:x}{:x}{:x}", r / 17, g / 17, b / 17);
        } else {
            let _ = write!(self.out, "#{c:06x}");
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Silhouette,
    Mask,
}

fn paint_attr(e: &mut Em, s: &Scene, name: &str, pt: Paint, mode: Mode, pfx: &str) {
    let c = match (mode, pt) {
        (_, Paint::None) => {
            if name == "fill" {
                e.s(" fill=\"none\"");
            }
            return;
        }
        (Mode::Silhouette, _) => 0x111111,
        (Mode::Mask, _) => 0,
        (Mode::Normal, Paint::Rgb(c)) => c,
        (Mode::Normal, Paint::Grad(g)) => {
            let _ = write!(e.out, " {name}=\"url(#{pfx}{})\"", s.grads[g as usize].id);
            return;
        }
    };
    if name == "fill" && c == 0 {
        return; // negro = valor por defecto de SVG
    }
    let _ = write!(e.out, " {name}=\"");
    e.color(c);
    e.out.push('"');
}

fn style_attrs(e: &mut Em, s: &Scene, sh: &Shape, mode: Mode, pfx: &str) {
    let st = &sh.style;
    if !matches!(sh.geo, Geo::Line { .. }) {
        paint_attr(e, s, "fill", st.fill, mode, pfx);
    }
    if st.stroke.on() {
        paint_attr(e, s, "stroke", st.stroke, mode, pfx);
        e.attr("stroke-width", st.sw);
        match st.cap {
            1 => e.s(" stroke-linecap=\"round\""),
            2 => e.s(" stroke-linecap=\"square\""),
            _ => {}
        }
        match st.join {
            1 => e.s(" stroke-linejoin=\"round\""),
            2 => e.s(" stroke-linejoin=\"bevel\""),
            _ => {}
        }
        if let Some([a, b]) = st.dash {
            e.s(" stroke-dasharray=\"");
            e.n(a);
            e.s(" ");
            e.n(b);
            e.s("\"");
        }
    }
    if mode == Mode::Normal && st.op < 1.0 {
        e.attr("opacity", st.op);
    }
}

fn path_d(e: &mut Em, m: &Mat, start: P, segs: &[Seg], closed: bool) {
    let flip = det(m) < 0.0;
    e.s(" d=\"M");
    e.pt(xf(m, start));
    for sg in segs {
        match *sg {
            Seg::Line(q) => {
                e.s("L");
                e.pt(xf(m, q));
            }
            Seg::Arc { c, r, a0, a1 } => {
                let span = a1 - a0;
                let pieces: &[(f64, f64)] = if span.abs() >= TAU - 1e-9 {
                    &[(a0, a0 + span * 0.5), (a0 + span * 0.5, a1)]
                } else {
                    &[(a0, a1)]
                };
                for &(b0, b1) in pieces {
                    let sp = b1 - b0;
                    e.s("A");
                    e.n(r);
                    e.s(" ");
                    e.n(r);
                    e.s(if sp.abs() > PI { " 0 1 " } else { " 0 0 " });
                    e.s(if (sp > 0.0) != flip { "1 " } else { "0 " });
                    e.pt(xf(m, P::polar(c, r, b1)));
                }
            }
            Seg::Quad(c, q) => {
                e.s("Q");
                e.pt(xf(m, c));
                e.s(" ");
                e.pt(xf(m, q));
            }
            Seg::Cubic(c1, c2, q) => {
                e.s("C");
                e.pt(xf(m, c1));
                e.s(" ");
                e.pt(xf(m, c2));
                e.s(" ");
                e.pt(xf(m, q));
            }
        }
    }
    if closed {
        e.s("Z");
    }
    e.s("\"");
}

fn rect_segs(x: f64, y: f64, w: f64, h: f64, rx: f64) -> (P, Vec<Seg>) {
    let r = rx.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.0 {
        return (p(x, y), vec![Seg::Line(p(x + w, y)), Seg::Line(p(x + w, y + h)), Seg::Line(p(x, y + h))]);
    }
    let arc = |c: P, a0: f64| Seg::Arc { c, r, a0, a1: a0 + FRAC_PI_2 };
    (
        p(x + r, y),
        vec![
            Seg::Line(p(x + w - r, y)),
            arc(p(x + w - r, y + r), -FRAC_PI_2),
            Seg::Line(p(x + w, y + h - r)),
            arc(p(x + w - r, y + h - r), 0.0),
            Seg::Line(p(x + r, y + h)),
            arc(p(x + r, y + h - r), FRAC_PI_2),
            Seg::Line(p(x, y + r)),
            arc(p(x + r, y + r), PI),
        ],
    )
}

fn shape_el(e: &mut Em, s: &Scene, sh: &Shape, mode: Mode, pfx: &str) {
    let m = &sh.m;
    let ident = is_ident(m);
    match sh.geo {
        Geo::Circle { c, r } => {
            let c = xf(m, c);
            e.s("<circle");
            e.attr("cx", c.x);
            e.attr("cy", c.y);
            e.attr("r", r);
        }
        Geo::Ellipse { c, rx, ry } if ident => {
            e.s("<ellipse");
            e.attr("cx", c.x);
            e.attr("cy", c.y);
            e.attr("rx", rx);
            e.attr("ry", ry);
        }
        Geo::Ellipse { c, rx, ry } => {
            let (p0, p1) = (xf(m, p(c.x + rx, c.y)), xf(m, p(c.x - rx, c.y)));
            let phi = m[1].atan2(m[0]).to_degrees();
            let sweep = if det(m) < 0.0 { "0 " } else { "1 " };
            e.s("<path d=\"M");
            e.pt(p0);
            for q in [p1, p0] {
                e.s("A");
                e.n(rx);
                e.s(" ");
                e.n(ry);
                e.s(" ");
                e.n(phi);
                e.s(" 0 ");
                e.s(sweep);
                e.pt(q);
            }
            e.s("Z\"");
        }
        Geo::Rect { x, y, w, h, rx } if ident => {
            e.s("<rect");
            e.attr("x", x);
            e.attr("y", y);
            e.attr("width", w);
            e.attr("height", h);
            if rx > 0.0 {
                e.attr("rx", rx.min(w * 0.5).min(h * 0.5));
            }
        }
        Geo::Rect { x, y, w, h, rx } => {
            let (st, segs) = rect_segs(x, y, w, h, rx);
            e.s("<path");
            path_d(e, m, st, &segs, true);
        }
        Geo::Line { a, b } => {
            let (a, b) = (xf(m, a), xf(m, b));
            e.s("<line");
            e.attr("x1", a.x);
            e.attr("y1", a.y);
            e.attr("x2", b.x);
            e.attr("y2", b.y);
        }
        Geo::Path { start, closed, .. } => {
            e.s("<path");
            path_d(e, m, start, s.segs_of(&sh.geo), closed);
        }
    }
    style_attrs(e, s, sh, mode, pfx);
    e.s("/>");
}

/// Cuerpo del diseño (defs + figuras) en coordenadas del viewBox.
fn body(e: &mut Em, s: &Scene, mode: Mode, pfx: &str) {
    // Conjuntos de cortes únicos → máscaras compartidas.
    let mut sets: Vec<&[u32]> = Vec::new();
    let mut mask_of: Vec<Option<usize>> = vec![None; s.shapes.len()];
    for (i, sh) in s.shapes.iter().enumerate() {
        if !sh.visible() || sh.cuts.is_empty() {
            continue;
        }
        let k = match sets.iter().position(|x| *x == sh.cuts.as_slice()) {
            Some(k) => k,
            None => {
                sets.push(&sh.cuts);
                sets.len() - 1
            }
        };
        mask_of[i] = Some(k);
    }
    let grads = mode == Mode::Normal && !s.grads.is_empty();
    if grads || !sets.is_empty() {
        e.s("<defs>");
        if grads {
            for g in &s.grads {
                if g.lin {
                    let _ = write!(e.out, "<linearGradient id=\"{pfx}{}\" gradientUnits=\"userSpaceOnUse\"", g.id);
                    e.attr("x1", g.g[0]);
                    e.attr("y1", g.g[1]);
                    e.attr("x2", g.g[2]);
                    e.attr("y2", g.g[3]);
                } else {
                    let _ = write!(e.out, "<radialGradient id=\"{pfx}{}\" gradientUnits=\"userSpaceOnUse\"", g.id);
                    e.attr("cx", g.g[0]);
                    e.attr("cy", g.g[1]);
                    e.attr("r", g.g[2]);
                }
                e.s(">");
                for &(c, pos) in &g.stops {
                    e.s("<stop");
                    e.attr("offset", pos);
                    e.s(" stop-color=\"");
                    e.color(c);
                    e.s("\"/>");
                }
                e.s(if g.lin { "</linearGradient>" } else { "</radialGradient>" });
            }
        }
        for (k, set) in sets.iter().enumerate() {
            let _ = write!(e.out, "<mask id=\"{pfx}m{k}\" maskUnits=\"userSpaceOnUse\"");
            e.attr("x", -s.w);
            e.attr("y", -s.h);
            e.attr("width", s.w * 3.0);
            e.attr("height", s.h * 3.0);
            e.s("><rect");
            e.attr("x", -s.w);
            e.attr("y", -s.h);
            e.attr("width", s.w * 3.0);
            e.attr("height", s.h * 3.0);
            e.s(" fill=\"#fff\"/>");
            for &c in set.iter() {
                shape_el(e, s, &s.shapes[c as usize], Mode::Mask, pfx);
            }
            e.s("</mask>");
        }
        e.s("</defs>");
    }
    let mut cur: Option<usize> = None;
    for (i, sh) in s.shapes.iter().enumerate() {
        if !sh.visible() {
            continue;
        }
        if mask_of[i] != cur {
            if cur.is_some() {
                e.s("</g>");
            }
            if let Some(k) = mask_of[i] {
                let _ = write!(e.out, "<g mask=\"url(#{pfx}m{k})\">");
            }
            cur = mask_of[i];
        }
        shape_el(e, s, sh, mode, pfx);
    }
    if cur.is_some() {
        e.s("</g>");
    }
}

/// SVG final minificado y determinista.
pub fn emit_svg(s: &Scene) -> String {
    let mut e = Em::new(160 + s.shapes.len() * 96, s.rules.prec);
    e.s("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 ");
    e.n(s.w);
    e.s(" ");
    e.n(s.h);
    e.s("\">");
    body(&mut e, s, Mode::Normal, "");
    e.s("</svg>");
    e.out
}

// ───────────────────────────── fuente de trazos ─────────────────────────────

/// Glifos en una rejilla 4×6 (y hacia abajo): cada trazo es una polilínea codificada como
/// pares de dígitos `xy`; los trazos se separan por espacios.
fn glyph(c: char) -> &'static str {
    match c {
        'A' => "0602204246 0444",
        'B' => "06003041423303 3344453606",
        'C' => "4130100105163645",
        'D' => "00304145360600",
        'E' => "40000646 0333",
        'F' => "400006 0333",
        'G' => "41301001051636454323",
        'H' => "0006 4046 0343",
        'I' => "1030 2026 1636",
        'J' => "4045361605",
        'K' => "0006 4004 2246",
        'L' => "000646",
        'M' => "0600234046",
        'N' => "06004640",
        'O' => "103041453616050110",
        'P' => "06003041423303",
        'Q' => "103041453616050110 3446",
        'R' => "06003041423303 3346",
        'S' => "413010010213334445361605",
        'T' => "0040 2026",
        'U' => "000516364540",
        'V' => "002640",
        'W' => "0016233640",
        'X' => "0046 4006",
        'Y' => "002340 2326",
        'Z' => "00400646",
        '0' => "103041453616050110 4105",
        '1' => "112026 1636",
        '2' => "01103041420646",
        '3' => "01103041423313 334445361605",
        '4' => "300444 3036",
        '5' => "4000023243453606",
        '6' => "413010010516364543321203",
        '7' => "004016",
        '8' => "103041423313020110 1304051636454433",
        '9' => "4334140301103041453616",
        '.' => "2526",
        ',' => "2516",
        '-' => "0343",
        '+' => "0343 2125",
        '%' => "0640 0011 3546",
        '/' => "0640",
        ':' => "2122 2425",
        '=' => "0242 0444",
        '(' => "20111526",
        ')' => "20313526",
        _ => "",
    }
}

fn text_w(cap: f64, t: &str) -> f64 {
    let u = cap / 6.0;
    t.chars().map(|c| if c == ' ' { 4.0 * u } else { 6.0 * u }).sum::<f64>() - 2.0 * u
}

/// Texto vectorial en (x, y) = esquina superior izquierda, altura de mayúscula `cap`.
fn text(e: &mut Em, x: f64, y: f64, cap: f64, color: &str, t: &str) {
    let u = cap / 6.0;
    let _ = write!(e.out, "<path fill=\"none\" stroke=\"{color}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"");
    e.attr("stroke-width", (cap * 0.15).max(0.8));
    e.s(" d=\"");
    let mut cx = x;
    for ch in t.chars() {
        let ch = ch.to_ascii_uppercase();
        if ch == ' ' {
            cx += 4.0 * u;
            continue;
        }
        for stroke in glyph(ch).split(' ') {
            let b = stroke.as_bytes();
            for (k, pair) in b.chunks(2).enumerate() {
                if pair.len() < 2 {
                    continue;
                }
                let gx = f64::from(pair[0] - b'0');
                let gy = f64::from(pair[1] - b'0');
                e.s(if k == 0 { "M" } else { "L" });
                e.pt(p(cx + gx * u, y + gy * u));
            }
        }
        cx += 6.0 * u;
    }
    e.s("\"/>");
}

// ───────────────────────────── Proof Sheet ─────────────────────────────

/// Opciones del Logo Proof Sheet.
#[derive(Clone, Copy, Debug)]
pub struct ProofOpts {
    /// Ancho en píxeles del PNG final (alto = 3/4). Por defecto 800.
    pub width: u32,
    pub show_grid: bool,
}

impl Default for ProofOpts {
    fn default() -> Self {
        ProofOpts { width: 800, show_grid: true }
    }
}

const SHEET_W: f64 = 800.0;
const SHEET_H: f64 = 600.0;
const RED: &str = "#e5242b";
const GREEN: &str = "#00a651";
const GUIDE: &str = "#8fa8d6";
const DARK: &str = "#0f0f12";

fn rect(e: &mut Em, x: f64, y: f64, w: f64, h: f64, rx: f64, fill: &str) {
    e.s("<rect");
    e.attr("x", x);
    e.attr("y", y);
    e.attr("width", w);
    e.attr("height", h);
    if rx > 0.0 {
        e.attr("rx", rx);
    }
    let _ = write!(e.out, " fill=\"{fill}\"/>");
}

/// Abre un grupo que mapea el viewBox al cuadrado (x, y, size). Devuelve la escala.
fn open_fit(e: &mut Em, s: &Scene, x: f64, y: f64, size: f64) -> f64 {
    let k = size / s.w.max(s.h);
    let tx = x + (size - s.w * k) * 0.5;
    let ty = y + (size - s.h * k) * 0.5;
    e.s("<g transform=\"matrix(");
    e.n(k);
    e.s(" 0 0 ");
    e.n(k);
    e.s(" ");
    e.n(tx);
    e.s(" ");
    e.n(ty);
    e.s(")\">");
    k
}

fn line(e: &mut Em, a: P, b: P, color: &str, sw: f64, dash: Option<f64>) {
    e.s("<line");
    e.attr("x1", a.x);
    e.attr("y1", a.y);
    e.attr("x2", b.x);
    e.attr("y2", b.y);
    let _ = write!(e.out, " stroke=\"{color}\"");
    e.attr("stroke-width", sw);
    if let Some(d) = dash {
        e.s(" stroke-dasharray=\"");
        e.n(d);
        e.s(" ");
        e.n(d * 0.75);
        e.s("\"");
    }
    e.s("/>");
}

fn circle_o(e: &mut Em, c: P, r: f64, color: &str, sw: f64, dash: Option<f64>) {
    e.s("<circle");
    e.attr("cx", c.x);
    e.attr("cy", c.y);
    e.attr("r", r);
    let _ = write!(e.out, " fill=\"none\" stroke=\"{color}\"");
    e.attr("stroke-width", sw);
    if let Some(d) = dash {
        e.s(" stroke-dasharray=\"");
        e.n(d);
        e.s(" ");
        e.n(d * 0.75);
        e.s("\"");
    }
    e.s("/>");
}

fn grid(e: &mut Em, s: &Scene, px: f64) {
    let (w, h) = (s.w, s.h);
    for t in [1.0 / 3.0, 2.0 / 3.0] {
        line(e, p(w * t, 0.0), p(w * t, h), "#e1e5ee", px, None);
        line(e, p(0.0, h * t), p(w, h * t), "#e1e5ee", px, None);
    }
    let c = p(w * 0.5, h * 0.5);
    let r = w.min(h) * 0.5;
    circle_o(e, c, r / crate::expr::PHI, "#e1e5ee", px, Some(4.0 * px));
    line(e, p(c.x, 0.0), p(c.x, h), GUIDE, px, None);
    line(e, p(0.0, c.y), p(w, c.y), GUIDE, px, None);
    circle_o(e, c, r, GUIDE, px, Some(5.0 * px));
    e.s("<rect");
    e.attr("width", w);
    e.attr("height", h);
    e.s(" fill=\"none\" stroke=\"#c3c8d4\"");
    e.attr("stroke-width", px);
    e.s("/>");
}

fn overlays(e: &mut Em, s: &Scene, r: &Report, px: f64) {
    // Centro geométrico y centroide óptico.
    circle_o(e, p(s.w * 0.5, s.h * 0.5), 3.0 * px, GUIDE, px, None);
    let c = r.centroid;
    let a = 7.0 * px;
    line(e, p(c.x - a, c.y), p(c.x + a, c.y), GREEN, 1.6 * px, None);
    line(e, p(c.x, c.y - a), p(c.x, c.y + a), GREEN, 1.6 * px, None);
    for i in &r.issues {
        match (i.at, i.at2, i.bbox) {
            (Some(a), Some(b), _) => {
                line(e, a, b, RED, 1.4 * px, None);
                for q in [a, b] {
                    e.s("<circle");
                    e.attr("cx", q.x);
                    e.attr("cy", q.y);
                    e.attr("r", 2.2 * px);
                    let _ = write!(e.out, " fill=\"{RED}\"/>");
                }
                circle_o(e, (a + b) * 0.5, 9.0 * px, RED, 1.2 * px, None);
            }
            (_, _, Some(bb)) => {
                let bb = bb.expand(3.0 * px);
                e.s("<rect");
                e.attr("x", bb.x0);
                e.attr("y", bb.y0);
                e.attr("width", bb.w());
                e.attr("height", bb.h());
                let _ = write!(e.out, " fill=\"none\" stroke=\"{RED}\"");
                e.attr("stroke-width", 1.4 * px);
                e.s(" stroke-dasharray=\"");
                e.n(4.0 * px);
                e.s(" ");
                e.n(3.0 * px);
                e.s("\"/>");
            }
            (Some(a), None, None) => circle_o(e, a, 9.0 * px, RED, 1.4 * px, None),
            _ => {}
        }
    }
}

/// Logo Proof Sheet de 4 paneles (SVG). Ver `CLAUDE.md` §7.
pub fn emit_proof_svg(s: &Scene, r: &Report, o: &ProofOpts) -> String {
    let width = o.width.clamp(200, 4000);
    let mut e = Em::new(8192 + s.shapes.len() * 512, s.rules.prec.max(2));
    let _ = write!(
        e.out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 800 600\" width=\"{width}\" height=\"{}\">",
        width * 3 / 4
    );
    rect(&mut e, 0.0, 0.0, SHEET_W, SHEET_H, 0.0, "#e4e4e8");
    let panels = [(8.0, 8.0), (404.0, 8.0), (8.0, 304.0), (404.0, 304.0)];
    let (pw, ph) = (388.0, 288.0);
    let size = 236.0;
    e.s("<defs>");
    for (k, &(x, y)) in panels.iter().enumerate() {
        let _ = write!(e.out, "<clipPath id=\"k{k}\">");
        rect(&mut e, x, y, pw, ph, 6.0, "#fff");
        e.s("</clipPath>");
    }
    e.s("</defs>");

    // Panel 1 — claro + retícula.
    let (x, y) = panels[0];
    rect(&mut e, x, y, pw, ph, 6.0, "#ffffff");
    text(&mut e, x + 12.0, y + 12.0, 8.0, "#55555f", "1 LIGHT + GRID");
    let status = if r.ok() {
        format!("OK INK {:.1}% OPT {},{}", r.ink_pct, fmt_s(r.opt.x), fmt_s(r.opt.y))
    } else {
        format!("FAIL {}E {}W", r.errors, r.warnings)
    };
    let col = if r.ok() { GREEN } else { RED };
    let tw = text_w(7.0, &status);
    text(&mut e, x + pw - 12.0 - tw, y + 13.0, 7.0, col, &status);
    e.s("<g clip-path=\"url(#k0)\">");
    let k = open_fit(&mut e, s, x + (pw - size) * 0.5, y + 36.0, size);
    if o.show_grid {
        grid(&mut e, s, 1.0 / k);
    }
    body(&mut e, s, Mode::Normal, "a");
    if o.show_grid {
        overlays(&mut e, s, r, 1.0 / k);
    }
    e.s("</g></g>");

    // Panel 2 — modo oscuro.
    let (x, y) = panels[1];
    rect(&mut e, x, y, pw, ph, 6.0, DARK);
    text(&mut e, x + 12.0, y + 12.0, 8.0, "#9a9aa6", "2 DARK MODE");
    e.s("<g clip-path=\"url(#k1)\">");
    open_fit(&mut e, s, x + (pw - size) * 0.5, y + 36.0, size);
    body(&mut e, s, Mode::Normal, "b");
    e.s("</g></g>");

    // Panel 3 — silueta 1-bit.
    let (x, y) = panels[2];
    rect(&mut e, x, y, pw, ph, 6.0, "#ffffff");
    text(&mut e, x + 12.0, y + 12.0, 8.0, "#55555f", "3 1-BIT SILHOUETTE");
    e.s("<g clip-path=\"url(#k2)\">");
    open_fit(&mut e, s, x + (pw - size) * 0.5, y + 36.0, size);
    body(&mut e, s, Mode::Silhouette, "c");
    e.s("</g></g>");

    // Panel 4 — micro-escala a tamaño real.
    let (x, y) = panels[3];
    rect(&mut e, x, y, pw, ph, 6.0, "#ffffff");
    text(&mut e, x + 12.0, y + 12.0, 8.0, "#55555f", "4 MICRO-SCALE 64 / 32 / 16 PX");
    let unit = SHEET_W / f64::from(width); // 1 px real en unidades internas
    let sizes = [64.0, 32.0, 16.0];
    let strip_h = 112.0;
    for (row, (sy, bg, fg)) in [(y + 34.0, "#ffffff", "#8a8a96"), (y + 34.0 + strip_h + 10.0, DARK, "#8a8a96")]
        .into_iter()
        .enumerate()
    {
        if row == 1 {
            rect(&mut e, x + 12.0, sy, pw - 24.0, strip_h, 4.0, bg);
        } else {
            e.s("<rect");
            e.attr("x", x + 12.0);
            e.attr("y", sy);
            e.attr("width", pw - 24.0);
            e.attr("height", strip_h);
            e.s(" rx=\"4\" fill=\"#fff\" stroke=\"#e1e5ee\"/>");
        }
        let mut cx = x + 44.0;
        for (i, &sz) in sizes.iter().enumerate() {
            let d = sz * unit;
            let top = sy + (strip_h - d) * 0.5 - 6.0;
            open_fit(&mut e, s, cx, top, d);
            body(&mut e, s, Mode::Normal, &format!("d{row}{i}"));
            e.s("</g>");
            let label = format!("{}", sz as u32);
            let lw = text_w(6.0, &label);
            text(&mut e, cx + (d - lw) * 0.5, sy + strip_h - 16.0, 6.0, fg, &label);
            cx += d + 56.0;
        }
    }
    e.s("</svg>");
    e.out
}

// ───────────────────────────── PNG ─────────────────────────────

/// Rasteriza un SVG a PNG de `width` píxeles de ancho (alto proporcional).
#[cfg(feature = "png")]
pub fn render_png(svg: &str, width: u32) -> Result<Vec<u8>, String> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).map_err(|e| e.to_string())?;
    let size = tree.size();
    let width = width.clamp(1, 8192);
    let scale = width as f32 / size.width();
    let height = ((size.height() * scale).ceil() as u32).clamp(1, 8192);
    let mut pm = tiny_skia::Pixmap::new(width, height).ok_or("invalid pixmap size")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pm.as_mut());
    pm.encode_png().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::parse;
    use crate::lint::lint;

    #[test]
    fn number_minification() {
        let mut e = Em::new(64, 2);
        for v in [0.5, -0.5, 1.0, -0.0, 12.345, 100.0, 0.004, -0.004, f64::NAN, 1.10] {
            e.n(v);
            e.s(",");
        }
        assert_eq!(e.out, ".5,-.5,1,0,12.35,100,0,0,0,1.1,");
        let mut e = Em::new(8, 0);
        e.n(2.6);
        assert_eq!(e.out, "3");
    }

    #[test]
    fn emits_minified_svg() {
        let s = parse("vb 100 100\nc a 50 50 20 f=#ff0000\nr b 10 10 20 10 rx=2 s=#000 sw=2 f=none").unwrap();
        let out = emit_svg(&s);
        assert_eq!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><circle cx=\"50\" cy=\"50\" r=\"20\" fill=\"#f00\"/><rect x=\"10\" y=\"10\" width=\"20\" height=\"10\" rx=\"2\" fill=\"none\" stroke=\"#000\" stroke-width=\"2\"/></svg>"
        );
        assert!(!out.contains("transform"));
    }

    #[test]
    fn bakes_transforms_and_masks() {
        let s = parse("vb 100 100\nr a 40 10 20 10 rot=45\nc d 20 50 5 mx\nc h 20 50 2 cut=d mx\ne el 50 80 10 5 rot=30").unwrap();
        let out = emit_svg(&s);
        assert!(!out.contains("transform"));
        assert!(out.contains("<mask id=\"m0\""));
        assert!(out.contains("<g mask=\"url(#m0)\"><circle cx=\"20\""));
        assert!(out.contains("cx=\"80\""));
        // Rect rotado → path; elipse rotada → path con rotación de eje 30.
        assert!(out.contains("<path d=\"M"));
        assert!(out.contains("A10 5 30 0 1"));
        // Determinismo byte a byte.
        assert_eq!(out, emit_svg(&parse("vb 100 100\nr a 40 10 20 10 rot=45\nc d 20 50 5 mx\nc h 20 50 2 cut=d mx\ne el 50 80 10 5 rot=30").unwrap()));
    }

    #[test]
    fn mirrored_arc_flips_sweep() {
        let s = parse("vb 100 100\na k 30 50 10 0 90 mx").unwrap();
        let out = emit_svg(&s);
        assert!(out.contains("A10 10 0 0 1 30 60"));
        assert!(out.contains("A10 10 0 0 0 70 60"));
    }

    #[test]
    fn proof_sheet_structure() {
        let s = parse("grad g lin 0 0 100 0 #f00@0 #00f@1\nvb 100 100\nc a 50 50 30 f=url(#g)\nc b 52 50 10 cut=a\nc x 99 50 5").unwrap();
        let r = lint(&s);
        let pr = emit_proof_svg(&s, &r, &ProofOpts::default());
        assert!(pr.starts_with("<svg") && pr.ends_with("</svg>"));
        assert!(pr.contains("width=\"800\" height=\"600\""));
        for id in ["am0", "bm0", "cm0", "ag", "bg"] {
            assert!(pr.contains(&format!("id=\"{id}\"")), "{id}");
        }
        assert!(pr.contains("#111"), "silueta");
        assert!(pr.contains(RED), "cotas rojas");
        assert!(pr.contains(GREEN));
        assert!(pr.contains("#0f0f12"));
        assert!(!pr.contains("<text"));
    }

    #[test]
    fn font_has_label_glyphs() {
        for c in "LIGHTGRIDDARKMODE1-BITSILHOUETTEMICRO-SCALE6432PXOKFAILINK0123456789%.,+-/".chars() {
            assert!(!glyph(c).is_empty(), "{c}");
        }
    }

    #[cfg(feature = "png")]
    #[test]
    fn png_render_nonempty() {
        let s = parse("vb 100 100\nc a 50 50 30 f=#2a6\nc h 50 50 10 cut=a").unwrap();
        let png = render_png(&emit_svg(&s), 64).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let r = lint(&s);
        let proof = render_png(&emit_proof_svg(&s, &r, &ProofOpts::default()), 800).unwrap();
        assert_eq!(&proof[..4], b"\x89PNG");
        assert!(proof.len() > 4000);
    }
}
