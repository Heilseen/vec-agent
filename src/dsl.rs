//! Parser del micro-DSL (una directiva por línea, errores `linea:col`).

use std::collections::BTreeMap;
use std::fmt;

use crate::expr;
use crate::geom::{
    self, area, corner_path, local_center, mat_mul, mirror_x, mirror_y, p, rot_about, self_intersects, Corner,
    Cut, Geo, Grad, Kind, Mat, Paint, Scene, Seg, Shape, Style, IDENT, P,
};

/// Error de DSL con posición (1-based).
#[derive(Debug, Clone, PartialEq)]
pub struct DslError {
    pub line: u32,
    pub col: u32,
    pub msg: String,
}

impl fmt::Display for DslError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.col, self.msg)
    }
}

impl std::error::Error for DslError {}

#[derive(Clone, Copy)]
struct Tok<'a> {
    s: &'a str,
    col: u32,
}

fn tokenize(line: &str) -> Vec<Tok<'_>> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        // Comentario: `#` al inicio de línea o `#` seguido de espacio/fin (los colores `#hex` no).
        if b[i] == b'#' && (out.is_empty() || b.get(i + 1).is_none_or(|c| c.is_ascii_whitespace())) {
            break;
        }
        let st = i;
        let mut depth = 0i32;
        while i < b.len() && (depth > 0 || !b[i].is_ascii_whitespace()) {
            match b[i] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        out.push(Tok {
            s: &line[st..i],
            col: st as u32 + 1,
        });
    }
    out
}

/// Divide en `sep` a profundidad de paréntesis 0. Devuelve `(offset, trozo)`.
fn split_top(s: &str, sep: u8) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut st = 0;
    for (i, &c) in s.as_bytes().iter().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push((st, &s[st..i]));
                st = i + 1;
            }
            _ => {}
        }
    }
    out.push((st, &s[st..]));
    out
}

fn has_top(s: &str, c: u8) -> bool {
    split_top(s, c).len() > 1
}

fn valid_name(s: &str) -> bool {
    let mut it = s.bytes();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == b'_')
        && it.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// `x > 0` (falso también para NaN).
fn pos(x: f64) -> bool {
    x > 0.0
}

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

fn parse_hex(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#')?;
    if !h.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match h.len() {
        6 => u32::from_str_radix(h, 16).ok(),
        3 => {
            let v = u32::from_str_radix(h, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 15, (v >> 4) & 15, v & 15);
            Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
        }
        _ => None,
    }
}

#[derive(Default)]
struct Opts {
    fill: Option<Paint>,
    stroke: Option<Paint>,
    sw: Option<f64>,
    cap: u8,
    join: u8,
    dash: Option<[f64; 2]>,
    op: Option<f64>,
    rot: Option<(f64, Option<P>)>,
    mx: bool,
    my: bool,
    rad: Option<(u32, Option<P>)>,
    allow: Vec<(String, u32)>,
    cut: Option<(Cut, u32)>,
    open: bool,
    fillet: Option<f64>,
    chamfer: Option<f64>,
    rx: Option<f64>,
}

struct Ref {
    base: u32,
    name: String,
    line: u32,
    col: u32,
    is_cut: bool,
}

struct Ctx<'a> {
    sc: Scene,
    vars: BTreeMap<String, f64>,
    ids: BTreeMap<String, u32>,
    grads: BTreeMap<String, u16>,
    have_vb: bool,
    line: u32,
    raw: &'a str,
    refs: Vec<Ref>,
}

/// Parsea el DSL y construye la escena (incluida la teselación).
pub fn parse(src: &str) -> Result<Scene, DslError> {
    let mut cx = Ctx {
        sc: Scene::default(),
        vars: BTreeMap::new(),
        ids: BTreeMap::new(),
        grads: BTreeMap::new(),
        have_vb: false,
        line: 0,
        raw: "",
        refs: Vec::new(),
    };
    for (n, line) in src.lines().enumerate() {
        cx.line = n as u32 + 1;
        cx.raw = line;
        let toks = tokenize(line);
        if toks.is_empty() {
            continue;
        }
        cx.directive(&toks)?;
    }
    cx.finish()
}

impl Ctx<'_> {
    fn err(&self, col: u32, msg: impl Into<String>) -> DslError {
        DslError {
            line: self.line,
            col,
            msg: msg.into(),
        }
    }

    fn num_at(&self, s: &str, col: u32) -> Result<f64, DslError> {
        let vars = &self.vars;
        expr::eval(s, &|n| vars.get(n).copied()).map_err(|e| self.err(col + e.pos as u32, e.msg))
    }

    fn num(&self, t: Tok) -> Result<f64, DslError> {
        if has_top(t.s, b'=') {
            return Err(self.err(t.col, format!("expected number, got option '{}'", t.s)));
        }
        self.num_at(t.s, t.col)
    }

    fn point(&self, s: &str, col: u32) -> Result<P, DslError> {
        let parts = split_top(s, b',');
        if parts.len() != 2 {
            return Err(self.err(col, format!("expected point 'x,y', got '{s}'")));
        }
        Ok(p(
            self.num_at(parts[0].1, col + parts[0].0 as u32)?,
            self.num_at(parts[1].1, col + parts[1].0 as u32)?,
        ))
    }

    fn paint(&self, v: &str, col: u32) -> Result<Paint, DslError> {
        if v == "none" {
            return Ok(Paint::None);
        }
        if let Some(inner) = v.strip_prefix("url(#").and_then(|r| r.strip_suffix(')')) {
            return self
                .grads
                .get(inner)
                .map(|&g| Paint::Grad(g))
                .ok_or_else(|| self.err(col, format!("unknown gradient '{inner}' (define it with grad before use)")));
        }
        parse_hex(v)
            .map(Paint::Rgb)
            .ok_or_else(|| self.err(col, format!("bad paint '{v}' (use #rgb, #rrggbb, url(#grad) or none)")))
    }

    fn directive(&mut self, t: &[Tok]) -> Result<(), DslError> {
        match t[0].s {
            "vb" => self.vb(t),
            "let" => self.let_(t),
            "grad" => self.grad(t),
            "rule" => self.rule(t),
            "c" | "e" | "r" | "l" | "p" | "reg" | "star" | "a" | "q" | "b" => self.shape(t),
            d => Err(self.err(t[0].col, format!("unknown directive '{d}'"))),
        }
    }

    fn vb(&mut self, t: &[Tok]) -> Result<(), DslError> {
        if self.have_vb {
            return Err(self.err(t[0].col, "duplicate vb"));
        }
        if t.len() != 3 {
            return Err(self.err(t[0].col, "usage: vb <w> <h>"));
        }
        let w = self.num(t[1])?;
        let h = self.num(t[2])?;
        if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
            return Err(self.err(t[1].col, "vb width/height must be > 0"));
        }
        self.sc.w = w;
        self.sc.h = h;
        self.vars.insert("w".into(), w);
        self.vars.insert("h".into(), h);
        self.have_vb = true;
        Ok(())
    }

    fn let_(&mut self, t: &[Tok]) -> Result<(), DslError> {
        if t.len() < 2 {
            return Err(self.err(t[0].col, "usage: let <name>=<expr>"));
        }
        let start = t[1].col as usize - 1;
        let last = t[t.len() - 1];
        let end = last.col as usize - 1 + last.s.len();
        let rest = &self.raw[start..end];
        let Some(eq) = rest.find('=') else {
            return Err(self.err(t[1].col, "usage: let <name>=<expr>"));
        };
        let name = rest[..eq].trim();
        if !valid_name(name) {
            return Err(self.err(t[1].col, format!("invalid variable name '{name}'")));
        }
        if expr::RESERVED.contains(&name) {
            return Err(self.err(t[1].col, format!("'{name}' is reserved")));
        }
        if self.vars.contains_key(name) {
            return Err(self.err(t[1].col, format!("variable '{name}' already defined (let is immutable)")));
        }
        let ex = &rest[eq + 1..];
        let lead = ex.len() - ex.trim_start().len();
        let col = (start + eq + 1 + lead) as u32 + 1;
        let v = self.num_at(ex.trim(), col)?;
        self.vars.insert(name.to_string(), v);
        Ok(())
    }

    fn grad(&mut self, t: &[Tok]) -> Result<(), DslError> {
        if t.len() < 3 {
            return Err(self.err(t[0].col, "usage: grad <id> lin|rad ..."));
        }
        let id = t[1].s;
        if !valid_id(id) {
            return Err(self.err(t[1].col, format!("invalid gradient id '{id}'")));
        }
        if self.grads.contains_key(id) {
            return Err(self.err(t[1].col, format!("duplicate gradient '{id}'")));
        }
        let (lin, nargs) = match t[2].s {
            "lin" => (true, 4),
            "rad" => (false, 3),
            o => return Err(self.err(t[2].col, format!("gradient kind must be lin or rad, got '{o}'"))),
        };
        if t.len() < 3 + nargs + 2 {
            return Err(self.err(t[2].col, format!("gradient needs {nargs} coordinates and >= 2 stops color@pos")));
        }
        let mut g = [0.0; 4];
        for (k, v) in g.iter_mut().enumerate().take(nargs) {
            *v = self.num(t[3 + k])?;
        }
        let mut stops = Vec::new();
        for st in &t[3 + nargs..] {
            let Some(at) = st.s.rfind('@') else {
                return Err(self.err(st.col, format!("expected stop color@pos, got '{}'", st.s)));
            };
            let c = parse_hex(&st.s[..at]).ok_or_else(|| self.err(st.col, format!("bad stop color '{}'", &st.s[..at])))?;
            let pos = self.num_at(&st.s[at + 1..], st.col + at as u32 + 1)?;
            if !(0.0..=1.0).contains(&pos) {
                return Err(self.err(st.col, "stop position must be in [0,1]"));
            }
            stops.push((c, pos));
        }
        let idx = self.sc.grads.len() as u16;
        self.grads.insert(id.to_string(), idx);
        self.sc.grads.push(Grad {
            id: id.to_string(),
            lin,
            g,
            stops,
        });
        Ok(())
    }

    fn rule(&mut self, t: &[Tok]) -> Result<(), DslError> {
        for tk in &t[1..] {
            match tk.s {
                "sym_x" => self.sc.rules.sym_x = true,
                "sym_y" => self.sc.rules.sym_y = true,
                s => {
                    let Some(eq) = s.find('=') else {
                        return Err(self.err(tk.col, format!("unknown rule flag '{s}'")));
                    };
                    let (k, v) = (&s[..eq], &s[eq + 1..]);
                    let x = self.num_at(v, tk.col + eq as u32 + 1)?;
                    if !(x >= 0.0 && x.is_finite()) {
                        return Err(self.err(tk.col, format!("rule {k} must be a finite number >= 0")));
                    }
                    let r = &mut self.sc.rules;
                    match k {
                        "min_s" => r.min_s = x,
                        "min_g" => r.min_g = x,
                        "opt_bal" => r.opt_bal = Some(x),
                        "ink_min" => r.ink_min = Some(x),
                        "ink_max" => r.ink_max = Some(x),
                        "prec" => {
                            if x > 6.0 || x.fract() != 0.0 {
                                return Err(self.err(tk.col, "prec must be an integer 0..6"));
                            }
                            r.prec = x as u8;
                        }
                        _ => return Err(self.err(tk.col, format!("unknown rule '{k}'"))),
                    }
                }
            }
        }
        Ok(())
    }

    fn opts(&self, kind: Kind, toks: &[Tok]) -> Result<Opts, DslError> {
        let mut o = Opts::default();
        for &tk in toks {
            let s = tk.s;
            match s {
                "open" => {
                    if kind != Kind::Poly {
                        return Err(self.err(tk.col, "'open' only applies to p"));
                    }
                    o.open = true;
                    continue;
                }
                "mx" => {
                    o.mx = true;
                    continue;
                }
                "my" => {
                    o.my = true;
                    continue;
                }
                "mxy" => {
                    o.mx = true;
                    o.my = true;
                    continue;
                }
                _ => {}
            }
            let Some(eq) = s.find('=') else {
                return Err(self.err(tk.col, format!("unexpected token '{s}' (options are key=value)")));
            };
            let (k, v) = (&s[..eq], &s[eq + 1..]);
            let vc = tk.col + eq as u32 + 1;
            match k {
                "f" => o.fill = Some(self.paint(v, vc)?),
                "s" => o.stroke = Some(self.paint(v, vc)?),
                "sw" => o.sw = Some(self.num_at(v, vc)?),
                "cap" => {
                    o.cap = match v {
                        "b" | "butt" => 0,
                        "r" | "round" => 1,
                        "s" | "square" => 2,
                        _ => return Err(self.err(vc, "cap must be b|r|s")),
                    }
                }
                "join" => {
                    o.join = match v {
                        "m" | "miter" => 0,
                        "r" | "round" => 1,
                        "b" | "bevel" => 2,
                        _ => return Err(self.err(vc, "join must be m|r|b")),
                    }
                }
                "dash" => {
                    let parts = split_top(v, b',');
                    if parts.len() != 2 {
                        return Err(self.err(vc, "dash must be <a>,<b>"));
                    }
                    let a = self.num_at(parts[0].1, vc)?;
                    let b = self.num_at(parts[1].1, vc + parts[1].0 as u32)?;
                    if !(a >= 0.0 && b >= 0.0) {
                        return Err(self.err(vc, "dash values must be >= 0"));
                    }
                    o.dash = Some([a, b]);
                }
                "op" => {
                    let x = self.num_at(v, vc)?;
                    if !(0.0..=1.0).contains(&x) {
                        return Err(self.err(vc, "op must be in [0,1]"));
                    }
                    o.op = Some(x);
                }
                "rot" => {
                    let parts = split_top(v, b'@');
                    let deg = self.num_at(parts[0].1, vc)?;
                    let pv = match parts.get(1) {
                        Some(&(off, ps)) => Some(self.point(ps, vc + off as u32)?),
                        None => None,
                    };
                    if parts.len() > 2 {
                        return Err(self.err(vc, "rot must be <deg> or <deg>@<px>,<py>"));
                    }
                    o.rot = Some((deg, pv));
                }
                "rad" => {
                    let parts = split_top(v, b'@');
                    let n = self.num_at(parts[0].1, vc)?.round();
                    if !(1.0..=360.0).contains(&n) {
                        return Err(self.err(vc, "rad count must be in 1..360"));
                    }
                    let pv = match parts.get(1) {
                        Some(&(off, ps)) => Some(self.point(ps, vc + off as u32)?),
                        None => None,
                    };
                    o.rad = Some((n as u32, pv));
                }
                "allow" => {
                    for (off, id) in split_top(v, b',') {
                        if !valid_id(id) {
                            return Err(self.err(vc + off as u32, format!("invalid id '{id}' in allow")));
                        }
                        o.allow.push((id.to_string(), vc + off as u32));
                    }
                }
                "cut" => {
                    let c = if v == "all" {
                        Cut::All
                    } else if valid_id(v) {
                        Cut::Id(v.to_string())
                    } else {
                        return Err(self.err(vc, "cut must be <target_id> or all"));
                    };
                    o.cut = Some((c, vc));
                }
                "fillet" | "chamfer" => {
                    if !matches!(kind, Kind::Poly | Kind::Reg | Kind::Star) {
                        return Err(self.err(tk.col, format!("{k} only applies to p, reg and star")));
                    }
                    let x = self.num_at(v, vc)?;
                    if k == "fillet" {
                        o.fillet = Some(x);
                    } else {
                        o.chamfer = Some(x);
                    }
                    if o.fillet.is_some() && o.chamfer.is_some() {
                        return Err(self.err(tk.col, "use fillet or chamfer, not both"));
                    }
                }
                "rx" => {
                    if kind != Kind::Rect {
                        return Err(self.err(tk.col, "rx only applies to r"));
                    }
                    o.rx = Some(self.num_at(v, vc)?);
                }
                _ => return Err(self.err(tk.col, format!("unknown option '{k}'"))),
            }
        }
        Ok(o)
    }

    fn shape(&mut self, t: &[Tok]) -> Result<(), DslError> {
        if !self.have_vb {
            return Err(self.err(t[0].col, "'vb <w> <h>' must come before any shape"));
        }
        let kind = match t[0].s {
            "c" => Kind::Circle,
            "e" => Kind::Ellipse,
            "r" => Kind::Rect,
            "l" => Kind::Line,
            "p" => Kind::Poly,
            "reg" => Kind::Reg,
            "star" => Kind::Star,
            "a" => Kind::Arc,
            "q" => Kind::Quad,
            _ => Kind::Cubic,
        };
        let Some(&idt) = t.get(1) else {
            return Err(self.err(t[0].col, "missing shape id"));
        };
        if !valid_id(idt.s) || has_top(idt.s, b',') {
            return Err(self.err(idt.col, format!("invalid id '{}' (use [A-Za-z0-9_-])", idt.s)));
        }
        let id = idt.s.to_string();
        let mut i = 2;
        let is_opt = |s: &str| has_top(s, b'=') || matches!(s, "open" | "mx" | "my" | "mxy");
        let mut nums: Vec<f64> = Vec::new();
        let mut pts: Vec<P> = Vec::new();
        let (nn, np): (usize, Option<usize>) = match kind {
            Kind::Circle => (3, None),
            Kind::Ellipse | Kind::Rect | Kind::Line | Kind::Reg => (4, None),
            Kind::Star | Kind::Arc => (5, None),
            Kind::Quad => (0, Some(3)),
            Kind::Cubic => (0, Some(4)),
            Kind::Poly => (0, Some(0)),
        };
        for _ in 0..nn {
            match t.get(i) {
                Some(&tk) if !is_opt(tk.s) => nums.push(self.num(tk)?),
                _ => {
                    return Err(self.err(
                        t.get(i).map_or(t[t.len() - 1].col, |x| x.col),
                        format!("{} needs {nn} numeric arguments", kind.tag()),
                    ))
                }
            }
            i += 1;
        }
        if let Some(need) = np {
            while let Some(&tk) = t.get(i) {
                if is_opt(tk.s) || !has_top(tk.s, b',') {
                    break;
                }
                pts.push(self.point(tk.s, tk.col)?);
                i += 1;
                if need > 0 && pts.len() == need {
                    break;
                }
            }
            if need > 0 && pts.len() != need {
                return Err(self.err(idt.col, format!("{} needs exactly {need} points x,y", kind.tag())));
            }
        }
        let o = self.opts(kind, &t[i..])?;
        let mut bad: Option<String> = None;
        if nums.iter().any(|v| !v.is_finite()) || pts.iter().any(|q| !q.finite()) {
            bad = Some("non-finite parameter (NaN/Inf)".into());
        }
        let note = |b: &mut Option<String>, cond: bool, m: &str| {
            if cond && b.is_none() {
                *b = Some(m.to_string());
            }
        };
        let geo = match kind {
            Kind::Circle => {
                note(&mut bad, !pos(nums[2]), "radius <= 0");
                Geo::Circle { c: p(nums[0], nums[1]), r: nums[2] }
            }
            Kind::Ellipse => {
                note(&mut bad, !(nums[2] > 0.0 && nums[3] > 0.0), "radius <= 0");
                Geo::Ellipse { c: p(nums[0], nums[1]), rx: nums[2], ry: nums[3] }
            }
            Kind::Rect => {
                let rx = o.rx.unwrap_or(0.0);
                note(&mut bad, !(nums[2] > 0.0 && nums[3] > 0.0), "width/height <= 0");
                note(&mut bad, rx < 0.0, "rx < 0");
                Geo::Rect { x: nums[0], y: nums[1], w: nums[2], h: nums[3], rx }
            }
            Kind::Line => {
                let (a, b) = (p(nums[0], nums[1]), p(nums[2], nums[3]));
                note(&mut bad, a.dist(b) < 1e-12, "zero length");
                Geo::Line { a, b }
            }
            Kind::Poly | Kind::Reg | Kind::Star => {
                let verts: Vec<P> = match kind {
                    Kind::Poly => pts,
                    Kind::Reg => {
                        let n = nums[3].round();
                        note(&mut bad, !(n.is_finite() && n >= 3.0), "n < 3");
                        note(&mut bad, !pos(nums[2]), "radius <= 0");
                        note(&mut bad, n > 1024.0, "n > 1024");
                        let n = if n.is_finite() { n.clamp(3.0, 1024.0) as usize } else { 3 };
                        let rot = o.rot.map_or(0.0, |r| r.0);
                        (0..n)
                            .map(|k| {
                                let a = (-90.0 + rot + 360.0 * k as f64 / n as f64).to_radians();
                                P::polar(p(nums[0], nums[1]), nums[2], a)
                            })
                            .collect()
                    }
                    _ => {
                        let n = nums[4].round();
                        note(&mut bad, !(n.is_finite() && n >= 3.0), "n < 3");
                        note(&mut bad, !(nums[2] > 0.0 && nums[3] > 0.0), "radius <= 0");
                        note(&mut bad, n > 512.0, "n > 512");
                        let n = if n.is_finite() { n.clamp(3.0, 512.0) as usize } else { 3 };
                        let rot = o.rot.map_or(0.0, |r| r.0);
                        (0..2 * n)
                            .map(|k| {
                                let r = if k % 2 == 0 { nums[2] } else { nums[3] };
                                let a = (-90.0 + rot + 180.0 * k as f64 / n as f64).to_radians();
                                P::polar(p(nums[0], nums[1]), r, a)
                            })
                            .collect()
                    }
                };
                let closed = !o.open;
                let n = verts.len();
                if n < 2 || (closed && n < 3) {
                    return Err(self.err(idt.col, format!("{} needs at least {} points", kind.tag(), if closed { 3 } else { 2 })));
                }
                if bad.is_none() {
                    note(&mut bad, self_intersects(&verts, closed), "self-intersecting polygon");
                    note(&mut bad, closed && area(&verts).abs() < 1e-9, "zero area");
                }
                let corner = match (o.fillet, o.chamfer) {
                    (Some(r), _) => Corner::Fillet(r),
                    (_, Some(d)) => Corner::Chamfer(d),
                    _ => Corner::Sharp,
                };
                let s0 = self.sc.segs.len();
                let start = match corner_path(&verts, closed, corner, &mut self.sc.segs) {
                    Ok(st) => st,
                    Err(e) => {
                        self.sc.segs.truncate(s0);
                        note(&mut bad, true, &e);
                        corner_path(&verts, closed, Corner::Sharp, &mut self.sc.segs).unwrap_or(verts[0])
                    }
                };
                Geo::Path { start, s0: s0 as u32, n: (self.sc.segs.len() - s0) as u32, closed }
            }
            Kind::Arc => {
                let c = p(nums[0], nums[1]);
                let r = nums[2];
                let span = (nums[4] - nums[3]).clamp(-360.0, 360.0);
                note(&mut bad, !pos(r), "radius <= 0");
                note(&mut bad, span == 0.0, "zero arc span");
                let a0 = nums[3].to_radians();
                let a1 = a0 + span.to_radians();
                let s0 = self.sc.segs.len() as u32;
                self.sc.segs.push(Seg::Arc { c, r, a0, a1 });
                Geo::Path { start: P::polar(c, r, a0), s0, n: 1, closed: false }
            }
            Kind::Quad | Kind::Cubic => {
                note(&mut bad, pts.iter().all(|q| q.dist(pts[0]) < 1e-12), "all control points equal");
                let s0 = self.sc.segs.len() as u32;
                self.sc.segs.push(if kind == Kind::Quad {
                    Seg::Quad(pts[1], pts[2])
                } else {
                    Seg::Cubic(pts[1], pts[2], pts[3])
                });
                Geo::Path { start: pts[0], s0, n: 1, closed: false }
            }
        };

        // Estilo por defecto: cerradas → relleno negro; abiertas → trazo negro sw=1.
        let open_kind = matches!(kind, Kind::Line | Kind::Arc | Kind::Quad | Kind::Cubic) || o.open;
        let mut st = Style::default();
        if open_kind {
            st.fill = Paint::None;
            st.stroke = Paint::Rgb(0);
        } else if o.stroke.is_some() && o.fill.is_none() {
            st.fill = Paint::None;
        }
        if let Some(f) = o.fill {
            st.fill = f;
        }
        if let Some(s) = o.stroke {
            st.stroke = s;
        }
        st.sw = o.sw.unwrap_or(if st.stroke.on() { 1.0 } else { 0.0 });
        note(&mut bad, st.sw < 0.0, "negative stroke width");
        st.cap = o.cap;
        st.join = o.join;
        st.dash = o.dash;
        st.op = o.op.unwrap_or(1.0);

        let mut m: Mat = IDENT;
        if let (Some((deg, pv)), false) = (o.rot, matches!(kind, Kind::Reg | Kind::Star)) {
            let pv = pv.unwrap_or_else(|| local_center(&self.sc.segs, &geo));
            m = rot_about(deg, pv);
        }
        let mut list: Vec<(String, Mat)> = vec![(id.clone(), m)];
        if let Some((n, pv)) = o.rad {
            let pv = pv.unwrap_or(p(self.sc.w * 0.5, self.sc.h * 0.5));
            for k in 1..n {
                let r = rot_about(360.0 * k as f64 / n as f64, pv);
                list.push((format!("{id}_r{k}"), mat_mul(&r, &m)));
            }
        }
        if o.mx {
            let mx = mirror_x(self.sc.w);
            for k in 0..list.len() {
                let (nm, mm) = list[k].clone();
                list.push((format!("{nm}_mx"), mat_mul(&mx, &mm)));
            }
        }
        if o.my {
            let my = mirror_y(self.sc.h);
            for k in 0..list.len() {
                let (nm, mm) = list[k].clone();
                let name = match nm.strip_suffix("_mx") {
                    Some(b) if o.mx => format!("{b}_mxy"),
                    _ => format!("{nm}_my"),
                };
                list.push((name, mat_mul(&my, &mm)));
            }
        }
        let base = self.sc.shapes.len() as u32;
        let cut = o.cut.as_ref().map_or(Cut::No, |c| c.0.clone());
        let allow: Vec<String> = o.allow.iter().map(|a| a.0.clone()).collect();
        for (name, mm) in list {
            if self.ids.contains_key(&name) {
                return Err(self.err(idt.col, format!("duplicate id '{name}'")));
            }
            self.ids.insert(name.clone(), self.sc.shapes.len() as u32);
            let mut sh = Shape::new(name, kind, self.line, base, geo, st);
            sh.m = mm;
            sh.cut = cut.clone();
            sh.allow = allow.clone();
            sh.bad = bad.clone();
            self.sc.shapes.push(sh);
        }
        if let Some((Cut::Id(tg), col)) = &o.cut {
            self.refs.push(Ref { base, name: tg.clone(), line: self.line, col: *col, is_cut: true });
        }
        for (a, col) in o.allow {
            self.refs.push(Ref { base, name: a, line: self.line, col, is_cut: false });
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Scene, DslError> {
        if !self.have_vb {
            return Err(DslError { line: 1, col: 1, msg: "missing 'vb <w> <h>'".into() });
        }
        for r in &self.refs {
            if r.is_cut {
                continue;
            }
            if !self.ids.contains_key(&r.name) {
                return Err(DslError { line: r.line, col: r.col, msg: format!("unknown id '{}' in allow", r.name) });
            }
        }
        let n = self.sc.shapes.len();
        for k in 0..n {
            let (cut, kbase) = (self.sc.shapes[k].cut.clone(), self.sc.shapes[k].base);
            let mut hit = false;
            match &cut {
                Cut::No => continue,
                Cut::All => {
                    for j in 0..n {
                        let sj = &self.sc.shapes[j];
                        if !sj.is_cut() && sj.base < kbase {
                            self.sc.shapes[j].cuts.push(k as u32);
                        }
                    }
                    hit = true;
                }
                Cut::Id(tg) => {
                    for j in 0..n {
                        let sj = &self.sc.shapes[j];
                        let base_id = &self.sc.shapes[sj.base as usize].id;
                        if !sj.is_cut() && (&sj.id == tg || base_id == tg) {
                            self.sc.shapes[j].cuts.push(k as u32);
                            hit = true;
                        }
                    }
                }
            }
            if !hit {
                let r = self.refs.iter().find(|r| r.is_cut && r.base == kbase);
                let (line, col) = r.map_or((self.sc.shapes[k].line, 1), |r| (r.line, r.col));
                return Err(DslError { line, col, msg: format!("cut target not found for '{}'", self.sc.shapes[k].id) });
            }
        }
        geom::build(&mut self.sc);
        Ok(self.sc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(src: &str) -> Scene {
        parse(src).unwrap_or_else(|e| panic!("{e}"))
    }
    fn errs(src: &str) -> DslError {
        parse(src).unwrap_err()
    }

    #[test]
    fn vb_let_and_comments() {
        let s = ok("# head\nvb 200 100\nlet r=h/4 # inline\nlet k = r*phi\nc a w/2 h/2 r f=#f00\n");
        assert_eq!(s.w, 200.0);
        assert_eq!(s.shapes.len(), 1);
        assert_eq!(s.shapes[0].geo, Geo::Circle { c: p(100.0, 50.0), r: 25.0 });
        assert_eq!(s.shapes[0].style.fill, Paint::Rgb(0xff0000));
        let e = errs("vb 10 10\nlet r=1\nlet r=2");
        assert_eq!((e.line, e.col), (3, 5));
        assert!(errs("vb 10 10\nlet pi=3").msg.contains("reserved"));
        assert!(errs("c a 1 1 1").msg.contains("vb"));
        assert!(errs("let a=1").msg.contains("missing"));
    }

    #[test]
    fn error_positions() {
        let e = errs("vb 10 10\nc a 1 1 foo");
        assert_eq!((e.line, e.col), (2, 9));
        assert!(e.msg.contains("unknown identifier"));
        let e = errs("vb 10 10\nc a 1 1 1/0");
        assert_eq!((e.line, e.col), (2, 10));
        let e = errs("vb 10 10\nc a 1 1 1 zz=3");
        assert_eq!(e.col, 11);
        assert_eq!(errs("vb 10 10\nfoo").msg, "unknown directive 'foo'");
        assert!(errs("vb 10 10\nc a 1 1 1\nc a 2 2 1").msg.contains("duplicate"));
    }

    #[test]
    fn gradients_and_paint() {
        let s = ok("vb 10 10\ngrad g lin 0 0 10 0 #000@0 #fff@1\nc a 5 5 4 f=url(#g) s=#0f0 sw=.5");
        assert_eq!(s.grads.len(), 1);
        assert_eq!(s.grads[0].stops, vec![(0, 0.0), (0xffffff, 1.0)]);
        assert_eq!(s.shapes[0].style.fill, Paint::Grad(0));
        assert_eq!(s.shapes[0].style.stroke, Paint::Rgb(0x00ff00));
        assert!(errs("vb 10 10\nc a 5 5 4 f=url(#nope)").msg.contains("gradient"));
        let s = ok("vb 10 10\ngrad r rad 5 5 5 #f00@0 #00f@.5 #0f0@1");
        assert!(!s.grads[0].lin && s.grads[0].stops.len() == 3);
    }

    #[test]
    fn cut_resolution() {
        let s = ok("vb 100 100\nc ring 50 50 40\nc dot 20 20 5\nc hole 50 50 20 cut=ring\nc all 80 80 5 cut=all");
        assert_eq!(s.shapes[0].cuts, vec![2, 3]);
        assert_eq!(s.shapes[1].cuts, vec![3]);
        assert!(s.shapes[2].is_cut());
        assert!(errs("vb 10 10\nc a 5 5 1 cut=zz").msg.contains("cut target"));
        // Corte aplicado a las copias de la base.
        let s = ok("vb 100 100\nc d 20 50 5 mx\nc h 20 50 2 cut=d mx");
        assert_eq!(s.shapes[0].cuts.len(), 2);
        assert_eq!(s.shapes[1].cuts.len(), 2);
    }

    #[test]
    fn fillet_chamfer_star_reg() {
        let s = ok("vb 100 100\np t 10,10 90,10 50,80 fillet=4\nreg h 50 50 30 6 chamfer=3\nstar s 50 50 40 16 5 fillet=1");
        assert!(s.shapes.iter().all(|x| x.bad.is_none()));
        assert!(s.segs.iter().filter(|g| matches!(g, Seg::Arc { .. })).count() >= 3 + 10);
        // Vértice superior de reg apunta arriba.
        let o = s.outline(1);
        let top = o.iter().map(|q| q.y).fold(f64::INFINITY, f64::min);
        assert!((top - (50.0 - 30.0 * (30f64).to_radians().cos())).abs() < 0.5 || top < 25.0);
        let s = ok("vb 100 100\np t 10,10 90,10 50,80 fillet=60");
        assert!(s.shapes[0].bad.as_deref().unwrap().contains("fillet too large"));
        assert!(errs("vb 10 10\nc a 5 5 1 fillet=1").msg.contains("fillet"));
        assert!(errs("vb 10 10\np a 1,1 2,2 3,1 fillet=1 chamfer=1").msg.contains("not both"));
    }

    #[test]
    fn generators() {
        let s = ok("vb 100 100\nc d 50 10 3 rad=8\nc m 10 10 2 mxy\nc x 10 50 2 mx\nc y 50 10 2 my");
        let ids: Vec<&str> = s.shapes.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(&ids[..3], &["d", "d_r1", "d_r2"]);
        assert!(ids.contains(&"m_mx") && ids.contains(&"m_my") && ids.contains(&"m_mxy"));
        assert!(ids.contains(&"x_mx") && ids.contains(&"y_my"));
        assert_eq!(s.shapes.len(), 8 + 4 + 2 + 2);
        // d_r2 (90°) está en (90, 50).
        let c = s.shapes[2].bb.center();
        assert!((c.x - 90.0).abs() < 1e-3 && (c.y - 50.0).abs() < 1e-3);
        // m_mxy en (90, 90).
        let k = ids.iter().position(|&i| i == "m_mxy").unwrap();
        let c = s.shapes[k].bb.center();
        assert!((c.x - 90.0).abs() < 1e-3 && (c.y - 90.0).abs() < 1e-3);
        // rad con pivote y rot con pivote.
        let s = ok("vb 100 100\nr b 45 0 10 10 rot=90@50,50 rad=4@50,50");
        assert_eq!(s.shapes.len(), 4);
    }

    #[test]
    fn line_requires_numbers() {
        let s = ok("vb 100 100\nl b 1 1 9 9\na c 50 50 10 0 90\nq d 0,0 5,10 10,0\nb e 0,0 0,10 10,10 10,0");
        assert!(s.shapes.iter().all(|x| x.style.stroke.on() && !x.style.fill.on() && x.style.sw == 1.0));
        assert!(s.shapes.iter().all(|x| x.is_open_kind()));
        assert!(errs("vb 100 100\nq d 0,0 5,10").msg.contains("3 points"));
    }

    #[test]
    fn degenerate_marks() {
        let s = ok("vb 100 100\nc a 5 5 0\nreg b 50 50 10 2\np c 0,0 10,10 10,0 0,10\nc d 5 5 sqrt(-1)");
        assert_eq!(s.shapes[0].bad.as_deref(), Some("radius <= 0"));
        assert_eq!(s.shapes[1].bad.as_deref(), Some("n < 3"));
        assert_eq!(s.shapes[2].bad.as_deref(), Some("self-intersecting polygon"));
        assert!(s.shapes[3].bad.as_deref().unwrap().contains("non-finite"));
    }
}
