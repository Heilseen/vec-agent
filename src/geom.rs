//! Modelo de escena y geometría exacta en `f64`: transformaciones rígidas, fillet/chamfer,
//! teselación adaptativa (arcos por sagita, Bézier por De Casteljau), distancias
//! superficie-a-superficie, contención (winding number), auto-intersección, broad-phase
//! sweep-and-prune, cobertura de tinta y métricas ópticas.

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::ops::{Add, Mul, Neg, Sub};

/// Tolerancia de teselación (unidades del viewBox).
pub const TOL: f64 = 1e-3;
/// Segmentos por chunk para la poda AABB de distancias.
pub const CHUNK: usize = 8;

// ───────────────────────────── primitivas ─────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

#[inline]
pub const fn p(x: f64, y: f64) -> P {
    P { x, y }
}

impl Add for P {
    type Output = P;
    #[inline]
    fn add(self, o: P) -> P {
        p(self.x + o.x, self.y + o.y)
    }
}
impl Sub for P {
    type Output = P;
    #[inline]
    fn sub(self, o: P) -> P {
        p(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f64> for P {
    type Output = P;
    #[inline]
    fn mul(self, k: f64) -> P {
        p(self.x * k, self.y * k)
    }
}
impl Neg for P {
    type Output = P;
    #[inline]
    fn neg(self) -> P {
        p(-self.x, -self.y)
    }
}

impl P {
    #[inline]
    pub fn dot(self, o: P) -> f64 {
        self.x * o.x + self.y * o.y
    }
    #[inline]
    pub fn cross(self, o: P) -> f64 {
        self.x * o.y - self.y * o.x
    }
    #[inline]
    pub fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
    #[inline]
    pub fn dist(self, o: P) -> f64 {
        (self - o).len()
    }
    #[inline]
    pub fn norm(self) -> P {
        let l = self.len();
        if l > 0.0 {
            self * (1.0 / l)
        } else {
            self
        }
    }
    #[inline]
    pub fn finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
    #[inline]
    pub fn polar(c: P, r: f64, a: f64) -> P {
        let (s, co) = a.sin_cos();
        p(c.x + r * co, c.y + r * s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb {
        x0: f64::INFINITY,
        y0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y1: f64::NEG_INFINITY,
    };
    #[inline]
    pub fn add(&mut self, q: P) {
        self.x0 = self.x0.min(q.x);
        self.y0 = self.y0.min(q.y);
        self.x1 = self.x1.max(q.x);
        self.y1 = self.y1.max(q.y);
    }
    pub fn union(self, o: Aabb) -> Aabb {
        Aabb {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
    pub fn expand(self, d: f64) -> Aabb {
        Aabb {
            x0: self.x0 - d,
            y0: self.y0 - d,
            x1: self.x1 + d,
            y1: self.y1 + d,
        }
    }
    pub fn is_empty(self) -> bool {
        !(self.x0 <= self.x1 && self.y0 <= self.y1)
    }
    pub fn finite(self) -> bool {
        self.x0.is_finite() && self.y0.is_finite() && self.x1.is_finite() && self.y1.is_finite()
    }
    pub fn w(self) -> f64 {
        self.x1 - self.x0
    }
    pub fn h(self) -> f64 {
        self.y1 - self.y0
    }
    pub fn center(self) -> P {
        p((self.x0 + self.x1) * 0.5, (self.y0 + self.y1) * 0.5)
    }
    /// Distancia euclídea entre cajas (0 si se solapan).
    #[inline]
    pub fn dist(self, o: Aabb) -> f64 {
        let dx = (o.x0 - self.x1).max(self.x0 - o.x1).max(0.0);
        let dy = (o.y0 - self.y1).max(self.y0 - o.y1).max(0.0);
        if dx == 0.0 {
            dy
        } else if dy == 0.0 {
            dx
        } else {
            dx.hypot(dy)
        }
    }
    #[inline]
    pub fn dist_pt(self, q: P) -> f64 {
        let dx = (self.x0 - q.x).max(q.x - self.x1).max(0.0);
        let dy = (self.y0 - q.y).max(q.y - self.y1).max(0.0);
        dx.hypot(dy)
    }
    /// ¿Coinciden los cuatro lados dentro de `tol`?
    pub fn near(self, o: Aabb, tol: f64) -> bool {
        (self.x0 - o.x0).abs() <= tol
            && (self.y0 - o.y0).abs() <= tol
            && (self.x1 - o.x1).abs() <= tol
            && (self.y1 - o.y1).abs() <= tol
    }
}

/// Matriz afín SVG `[a b c d e f]`: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
pub type Mat = [f64; 6];
pub const IDENT: Mat = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

#[inline]
pub fn xf(m: &Mat, q: P) -> P {
    p(m[0] * q.x + m[2] * q.y + m[4], m[1] * q.x + m[3] * q.y + m[5])
}
/// `a ∘ b` (aplica `b` y luego `a`).
pub fn mat_mul(a: &Mat, b: &Mat) -> Mat {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}
/// Rotación de `deg` grados (horaria en pantalla) alrededor de `c`.
pub fn rot_about(deg: f64, c: P) -> Mat {
    let (s, co) = deg.to_radians().sin_cos();
    [co, s, -s, co, c.x - co * c.x + s * c.y, c.y - s * c.x - co * c.y]
}
pub fn mirror_x(w: f64) -> Mat {
    [-1.0, 0.0, 0.0, 1.0, w, 0.0]
}
pub fn mirror_y(h: f64) -> Mat {
    [1.0, 0.0, 0.0, -1.0, 0.0, h]
}
pub fn is_ident(m: &Mat) -> bool {
    m.iter().zip(IDENT.iter()).all(|(a, b)| (a - b).abs() < 1e-12)
}
#[inline]
pub fn det(m: &Mat) -> f64 {
    m[0] * m[3] - m[1] * m[2]
}

// ───────────────────────────── modelo de escena ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    None,
    Rgb(u32),
    Grad(u16),
}
impl Paint {
    #[inline]
    pub fn on(self) -> bool {
        !matches!(self, Paint::None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub fill: Paint,
    pub stroke: Paint,
    pub sw: f64,
    /// 0 butt, 1 round, 2 square.
    pub cap: u8,
    /// 0 miter, 1 round, 2 bevel.
    pub join: u8,
    pub dash: Option<[f64; 2]>,
    pub op: f64,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            fill: Paint::Rgb(0),
            stroke: Paint::None,
            sw: 0.0,
            cap: 0,
            join: 0,
            dash: None,
            op: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Circle,
    Ellipse,
    Rect,
    Line,
    Poly,
    Reg,
    Star,
    Arc,
    Quad,
    Cubic,
}

impl Kind {
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Circle => "c",
            Kind::Ellipse => "e",
            Kind::Rect => "r",
            Kind::Line => "l",
            Kind::Poly => "p",
            Kind::Reg => "reg",
            Kind::Star => "star",
            Kind::Arc => "a",
            Kind::Quad => "q",
            Kind::Cubic => "b",
        }
    }
}

/// Segmento de path (el punto inicial es el final del segmento anterior).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line(P),
    /// Arco circular de `a0` a `a1` (radianes, span con signo; positivo = horario).
    Arc { c: P, r: f64, a0: f64, a1: f64 },
    Quad(P, P),
    Cubic(P, P, P),
}

impl Seg {
    pub fn end(&self) -> P {
        match *self {
            Seg::Line(q) | Seg::Quad(_, q) | Seg::Cubic(_, _, q) => q,
            Seg::Arc { c, r, a1, .. } => P::polar(c, r, a1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Geo {
    Circle { c: P, r: f64 },
    Ellipse { c: P, rx: f64, ry: f64 },
    Rect { x: f64, y: f64, w: f64, h: f64, rx: f64 },
    Line { a: P, b: P },
    /// Path con segmentos en `Scene::segs[s0..s0+n]`.
    Path { start: P, s0: u32, n: u32, closed: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cut {
    No,
    All,
    Id(String),
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub id: String,
    pub kind: Kind,
    /// Línea de declaración en el DSL (1-based).
    pub line: u32,
    /// Índice de la figura declarada de la que procede (ella misma si no es copia).
    pub base: u32,
    pub geo: Geo,
    pub m: Mat,
    pub style: Style,
    pub cut: Cut,
    /// Índices de las figuras `cut` que se restan de esta.
    pub cuts: Vec<u32>,
    pub allow: Vec<String>,
    /// Motivo de degeneración (`None` = válida).
    pub bad: Option<String>,
    // Derivados por `build`:
    pub o0: u32,
    pub o1: u32,
    pub closed: bool,
    pub c0: u32,
    pub c1: u32,
    /// AABB del contorno (línea central) en coordenadas del mundo.
    pub bb: Aabb,
    /// AABB efectivo: `bb` expandido por `sw/2` si hay trazo visible.
    pub ebb: Aabb,
}

impl Shape {
    pub fn new(id: String, kind: Kind, line: u32, base: u32, geo: Geo, style: Style) -> Shape {
        Shape {
            id,
            kind,
            line,
            base,
            geo,
            m: IDENT,
            style,
            cut: Cut::No,
            cuts: Vec::new(),
            allow: Vec::new(),
            bad: None,
            o0: 0,
            o1: 0,
            closed: false,
            c0: 0,
            c1: 0,
            bb: Aabb::EMPTY,
            ebb: Aabb::EMPTY,
        }
    }
    #[inline]
    pub fn is_cut(&self) -> bool {
        self.cut != Cut::No
    }
    /// Tiene tinta propia (relleno o trazo) con opacidad > 0.
    #[inline]
    pub fn inked(&self) -> bool {
        self.style.op > 0.0 && (self.style.fill.on() || self.style.stroke.on())
    }
    /// Figura visible en el resultado (no es máscara de corte, tiene tinta y es válida).
    #[inline]
    pub fn visible(&self) -> bool {
        !self.is_cut() && self.inked()
    }
    #[inline]
    pub fn half_sw(&self) -> f64 {
        if self.style.stroke.on() {
            self.style.sw * 0.5
        } else {
            0.0
        }
    }
    pub fn is_open_kind(&self) -> bool {
        match self.geo {
            Geo::Line { .. } => true,
            Geo::Path { closed, .. } => !closed,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub min_s: f64,
    pub min_g: f64,
    pub sym_x: bool,
    pub sym_y: bool,
    pub opt_bal: Option<f64>,
    pub ink_min: Option<f64>,
    pub ink_max: Option<f64>,
    pub prec: u8,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            min_s: 1.0,
            min_g: 1.0,
            sym_x: false,
            sym_y: false,
            opt_bal: None,
            ink_min: None,
            ink_max: None,
            prec: 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grad {
    pub id: String,
    pub lin: bool,
    /// Lineal: x1 y1 x2 y2. Radial: cx cy r 0.
    pub g: [f64; 4],
    pub stops: Vec<(u32, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub w: f64,
    pub h: f64,
    pub rules: Rules,
    pub grads: Vec<Grad>,
    pub shapes: Vec<Shape>,
    pub segs: Vec<Seg>,
    pub pts: Vec<P>,
    pub chunks: Vec<Aabb>,
}

impl Scene {
    #[inline]
    pub fn outline(&self, i: usize) -> &[P] {
        let s = &self.shapes[i];
        &self.pts[s.o0 as usize..s.o1 as usize]
    }
    #[inline]
    pub fn chunks_of(&self, i: usize) -> &[Aabb] {
        let s = &self.shapes[i];
        &self.chunks[s.c0 as usize..s.c1 as usize]
    }
    pub fn segs_of(&self, g: &Geo) -> &[Seg] {
        match *g {
            Geo::Path { s0, n, .. } => &self.segs[s0 as usize..(s0 + n) as usize],
            _ => &[],
        }
    }
}

// ───────────────────────────── teselación ─────────────────────────────

fn arc_steps(r: f64, span: f64) -> usize {
    let step = if r > TOL {
        2.0 * (1.0 - TOL / r).acos()
    } else {
        FRAC_PI_2
    };
    let n = (span.abs() / step).ceil();
    if n.is_finite() {
        (n as usize).clamp(1, 4096)
    } else {
        1
    }
}

/// Puntos `k=from..=to` de un arco de `n` pasos mediante recurrencia de rotación
/// (un `sin_cos` por arco, no por punto; se re-sincroniza cada 64 pasos).
fn arc_points(out: &mut Vec<P>, c: P, r: f64, a0: f64, step: f64, from: usize, to: usize) {
    let (ds, dc) = step.sin_cos();
    let mut k = from;
    while k <= to {
        let (mut s, mut co) = (a0 + step * k as f64).sin_cos();
        let end = (k + 63).min(to);
        loop {
            out.push(p(c.x + r * co, c.y + r * s));
            if k == end {
                break;
            }
            let ns = s * dc + co * ds;
            co = co * dc - s * ds;
            s = ns;
            k += 1;
        }
        k += 1;
    }
}

fn push_arc(out: &mut Vec<P>, c: P, r: f64, a0: f64, a1: f64) {
    let n = arc_steps(r, a1 - a0);
    arc_points(out, c, r, a0, (a1 - a0) / n as f64, 1, n);
}

fn line_dist(q: P, a: P, b: P) -> f64 {
    let d = b - a;
    let l = d.len();
    if l < 1e-15 {
        q.dist(a)
    } else {
        (q - a).cross(d).abs() / l
    }
}

fn push_quad(out: &mut Vec<P>, p0: P, c: P, p1: P, depth: u32) {
    // Desviación máxima de la cuadrática respecto a la cuerda = d(c)/2.
    if depth >= 18 || line_dist(c, p0, p1) * 0.5 <= TOL {
        out.push(p1);
        return;
    }
    let a = (p0 + c) * 0.5;
    let b = (c + p1) * 0.5;
    let m = (a + b) * 0.5;
    push_quad(out, p0, a, m, depth + 1);
    push_quad(out, m, b, p1, depth + 1);
}

fn push_cubic(out: &mut Vec<P>, p0: P, c1: P, c2: P, p1: P, depth: u32) {
    // Cota de planitud De Casteljau: 3/4 · max(d(c1), d(c2)).
    let d = line_dist(c1, p0, p1).max(line_dist(c2, p0, p1));
    if depth >= 18 || d * 0.75 <= TOL {
        out.push(p1);
        return;
    }
    let ab = (p0 + c1) * 0.5;
    let bc = (c1 + c2) * 0.5;
    let cd = (c2 + p1) * 0.5;
    let abc = (ab + bc) * 0.5;
    let bcd = (bc + cd) * 0.5;
    let m = (abc + bcd) * 0.5;
    push_cubic(out, p0, ab, abc, m, depth + 1);
    push_cubic(out, m, bcd, cd, p1, depth + 1);
}

/// Tesela la geometría local en `out`; devuelve si el contorno es cerrado.
pub fn tessellate(segs: &[Seg], g: &Geo, out: &mut Vec<P>) -> bool {
    match *g {
        Geo::Circle { c, r } => {
            let n = arc_steps(r, TAU).max(8);
            arc_points(out, c, r, 0.0, TAU / n as f64, 0, n - 1);
            true
        }
        Geo::Ellipse { c, rx, ry } => {
            let n = arc_steps(rx.max(ry), TAU).max(8);
            for k in 0..n {
                let (s, co) = (TAU * k as f64 / n as f64).sin_cos();
                out.push(p(c.x + rx * co, c.y + ry * s));
            }
            true
        }
        Geo::Rect { x, y, w, h, rx } => {
            let r = rx.min(w * 0.5).min(h * 0.5).max(0.0);
            if r <= 0.0 {
                out.extend_from_slice(&[p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h)]);
            } else {
                out.push(p(x + r, y));
                out.push(p(x + w - r, y));
                push_arc(out, p(x + w - r, y + r), r, -FRAC_PI_2, 0.0);
                out.push(p(x + w, y + h - r));
                push_arc(out, p(x + w - r, y + h - r), r, 0.0, FRAC_PI_2);
                out.push(p(x + r, y + h));
                push_arc(out, p(x + r, y + h - r), r, FRAC_PI_2, PI);
                out.push(p(x, y + r));
                push_arc(out, p(x + r, y + r), r, PI, PI + FRAC_PI_2);
                dedup_close(out);
            }
            true
        }
        Geo::Line { a, b } => {
            out.push(a);
            out.push(b);
            false
        }
        Geo::Path {
            start,
            s0,
            n,
            closed,
        } => {
            out.push(start);
            let mut cur = start;
            for sg in &segs[s0 as usize..(s0 + n) as usize] {
                match *sg {
                    Seg::Line(q) => out.push(q),
                    Seg::Arc { c, r, a0, a1 } => push_arc(out, c, r, a0, a1),
                    Seg::Quad(c, q) => push_quad(out, cur, c, q, 0),
                    Seg::Cubic(c1, c2, q) => push_cubic(out, cur, c1, c2, q, 0),
                }
                cur = sg.end();
            }
            if closed {
                dedup_close(out);
            }
            closed
        }
    }
}

fn dedup_close(out: &mut Vec<P>) {
    while out.len() > 1 {
        let (f, l) = (out[0], out[out.len() - 1]);
        if f.dist(l) < 1e-9 {
            out.pop();
        } else {
            break;
        }
    }
}

#[inline]
pub fn nseg(n: usize, closed: bool) -> usize {
    if n < 2 {
        0
    } else if closed {
        n
    } else {
        n - 1
    }
}

#[inline]
pub fn seg_at(pts: &[P], i: usize) -> (P, P) {
    let n = pts.len();
    (pts[i], pts[if i + 1 == n { 0 } else { i + 1 }])
}

/// Cajas de chunks de `CHUNK` segmentos.
pub fn make_chunks(pts: &[P], closed: bool, out: &mut Vec<Aabb>) {
    let ns = nseg(pts.len(), closed);
    let mut k = 0;
    while k < ns {
        let e = (k + CHUNK).min(ns);
        let mut b = Aabb::EMPTY;
        for i in k..e {
            let (a, c) = seg_at(pts, i);
            b.add(a);
            b.add(c);
        }
        out.push(b);
        k = e;
    }
}

/// Teselación + transformación al mundo + cajas. Se llama una vez al final de `compile`.
pub fn build(s: &mut Scene) {
    let mut tmp: Vec<P> = Vec::with_capacity(256);
    s.pts.clear();
    s.chunks.clear();
    let mut closed = false;
    for i in 0..s.shapes.len() {
        // Las copias (rad/mx/my) son consecutivas y comparten geometría local: se tesela una vez.
        if i == 0 || s.shapes[i].geo != s.shapes[i - 1].geo {
            tmp.clear();
            closed = tessellate(&s.segs, &s.shapes[i].geo, &mut tmp);
        }
        let m = s.shapes[i].m;
        let o0 = s.pts.len();
        let mut bb = Aabb::EMPTY;
        for &q in &tmp {
            let w = xf(&m, q);
            bb.add(w);
            s.pts.push(w);
        }
        let o1 = s.pts.len();
        let c0 = s.chunks.len();
        make_chunks(&s.pts[o0..o1], closed, &mut s.chunks);
        let c1 = s.chunks.len();
        let sh = &mut s.shapes[i];
        let finite = bb.finite() && s.pts[o0..o1].iter().all(|q| q.finite()) && sh.style.sw.is_finite();
        if !finite && sh.bad.is_none() {
            sh.bad = Some("non-finite coordinates (NaN/Inf)".into());
        }
        sh.o0 = o0 as u32;
        sh.o1 = o1 as u32;
        sh.c0 = c0 as u32;
        sh.c1 = c1 as u32;
        sh.closed = closed;
        sh.bb = bb;
        sh.ebb = bb.expand(sh.half_sw());
    }
}

/// Centro de la geometría local (pivote por defecto de `rot=`).
pub fn local_center(segs: &[Seg], g: &Geo) -> P {
    match *g {
        Geo::Circle { c, .. } | Geo::Ellipse { c, .. } => c,
        Geo::Rect { x, y, w, h, .. } => p(x + w * 0.5, y + h * 0.5),
        Geo::Line { a, b } => (a + b) * 0.5,
        Geo::Path { .. } => {
            let mut v = Vec::new();
            tessellate(segs, g, &mut v);
            let mut b = Aabb::EMPTY;
            for q in v {
                b.add(q);
            }
            b.center()
        }
    }
}

// ───────────────────────────── polígonos ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    Sharp,
    Fillet(f64),
    Chamfer(f64),
}

/// Área con signo (shoelace).
pub fn area(v: &[P]) -> f64 {
    let n = v.len();
    let mut a = 0.0;
    for i in 0..n {
        a += v[i].cross(v[(i + 1) % n]);
    }
    a * 0.5
}

/// ¿Algún par de aristas no adyacentes se corta o se toca?
pub fn self_intersects(v: &[P], closed: bool) -> bool {
    let n = v.len();
    let ns = nseg(n, closed);
    for i in 0..ns {
        for j in i + 1..ns {
            if j == i + 1 || (closed && i == 0 && j == ns - 1) {
                continue;
            }
            let (a0, a1) = seg_at(v, i);
            let (b0, b1) = seg_at(v, j);
            if seg_seg(a0, a1, b0, b1).0 < 1e-12 {
                return true;
            }
        }
    }
    false
}

/// Construye un path con esquinas redondeadas (arcos tangentes reales) o biseladas.
/// Devuelve el punto inicial y añade los segmentos a `segs`.
pub fn corner_path(v: &[P], closed: bool, corner: Corner, segs: &mut Vec<Seg>) -> Result<P, String> {
    let n = v.len();
    for i in 0..nseg(n, closed) {
        let (a, b) = seg_at(v, i);
        if a.dist(b) < 1e-12 {
            return Err(format!("duplicate vertex {}", (i + 1) % n));
        }
    }
    // Recorte (t) y segmento de esquina por vértice.
    let mut trim = vec![0.0f64; n];
    let mut seg_c: Vec<Option<(P, P, Seg)>> = vec![None; n];
    let amount = match corner {
        Corner::Sharp => 0.0,
        Corner::Fillet(r) | Corner::Chamfer(r) => r,
    };
    if amount < 0.0 || !amount.is_finite() {
        return Err("negative fillet/chamfer".into());
    }
    if amount > 0.0 {
        for i in 0..n {
            if !closed && (i == 0 || i == n - 1) {
                continue;
            }
            let pv = v[i];
            let u = (v[(i + n - 1) % n] - pv).norm();
            let w = (v[(i + 1) % n] - pv).norm();
            let th = u.dot(w).clamp(-1.0, 1.0).acos();
            if th < 1e-6 {
                return Err(format!("spike at vertex {i}"));
            }
            if PI - th < 1e-9 {
                continue; // colineal
            }
            let half = th * 0.5;
            let (t, sg, t1, t2) = match corner {
                Corner::Fillet(r) => {
                    let t = r / half.tan();
                    let t1 = pv + u * t;
                    let t2 = pv + w * t;
                    let c = pv + (u + w).norm() * (r / half.sin());
                    let a0 = (t1.y - c.y).atan2(t1.x - c.x);
                    let mut span = (t2.y - c.y).atan2(t2.x - c.x) - a0;
                    while span > PI {
                        span -= TAU;
                    }
                    while span <= -PI {
                        span += TAU;
                    }
                    (t, Seg::Arc { c, r, a0, a1: a0 + span }, t1, t2)
                }
                _ => {
                    let t1 = pv + u * amount;
                    let t2 = pv + w * amount;
                    (amount, Seg::Line(t2), t1, t2)
                }
            };
            trim[i] = t;
            seg_c[i] = Some((t1, t2, sg));
        }
        for i in 0..nseg(n, closed) {
            let j = (i + 1) % n;
            let len = v[i].dist(v[j]);
            if trim[i] + trim[j] > len + 1e-9 {
                let what = if matches!(corner, Corner::Fillet(_)) { "fillet" } else { "chamfer" };
                return Err(format!("{what} too large for edge {i}-{j} (needs {:.3} > {:.3})", trim[i] + trim[j], len));
            }
        }
    }
    let start;
    if closed {
        start = seg_c[0].map(|(_, t2, _)| t2).unwrap_or(v[0]);
        for k in 1..=n {
            let i = k % n;
            match seg_c[i] {
                Some((t1, _, sg)) => {
                    segs.push(Seg::Line(t1));
                    segs.push(sg);
                }
                None => {
                    if i != 0 {
                        segs.push(Seg::Line(v[i]));
                    }
                }
            }
        }
    } else {
        start = v[0];
        for i in 1..n {
            match seg_c[i] {
                Some((t1, _, sg)) => {
                    segs.push(Seg::Line(t1));
                    segs.push(sg);
                }
                None => segs.push(Seg::Line(v[i])),
            }
        }
    }
    Ok(start)
}

// ───────────────────────────── distancias ─────────────────────────────

#[inline]
pub fn closest_on_seg(q: P, a: P, b: P) -> P {
    let d = b - a;
    let l2 = d.dot(d);
    if l2 <= 0.0 {
        return a;
    }
    let t = ((q - a).dot(d) / l2).clamp(0.0, 1.0);
    a + d * t
}

/// Distancia mínima entre segmentos y puntos más cercanos `(d, en_a, en_b)`; 0 si se cortan.
pub fn seg_seg(a0: P, a1: P, b0: P, b1: P) -> (f64, P, P) {
    let r = a1 - a0;
    let q = b1 - b0;
    let den = r.cross(q);
    let w = b0 - a0;
    if den.abs() > 1e-18 {
        let t = w.cross(q) / den;
        let u = w.cross(r) / den;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            let x = a0 + r * t;
            return (0.0, x, x);
        }
    }
    let mut best = (f64::INFINITY, a0, b0);
    for (pt, s0, s1, on_a) in [(a0, b0, b1, true), (a1, b0, b1, true), (b0, a0, a1, false), (b1, a0, a1, false)] {
        let c = closest_on_seg(pt, s0, s1);
        let d = pt.dist(c);
        if d < best.0 {
            best = if on_a { (d, pt, c) } else { (d, c, pt) };
        }
    }
    best
}

/// Resultado de `effective_gap`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    /// Distancia tinta-a-tinta (centro-a-centro − sw/2 de cada lado). ≤ 0 = se tocan.
    pub gap: f64,
    pub pa: P,
    pub pb: P,
    /// Los contornos se cruzan (o tocan).
    pub cross: bool,
}

/// Distancia superficie-a-superficie entre las figuras `i` y `j`, descontando `sw/2`.
/// Devuelve `None` si el gap es `>= limit` (poda por AABB y chunks).
pub fn effective_gap(s: &Scene, i: usize, j: usize, limit: f64) -> Option<Gap> {
    let (a, b) = (&s.shapes[i], &s.shapes[j]);
    let (ha, hb) = (a.half_sw(), b.half_sw());
    let thr = limit + ha + hb;
    if a.bb.dist(b.bb) >= thr {
        return None;
    }
    let (pa, pb) = (s.outline(i), s.outline(j));
    let (ca, cb) = (s.chunks_of(i), s.chunks_of(j));
    let (na, nb) = (nseg(pa.len(), a.closed), nseg(pb.len(), b.closed));
    let fa: Vec<usize> = (0..ca.len()).filter(|&k| ca[k].dist(b.bb) < thr).collect();
    let fb: Vec<usize> = (0..cb.len()).filter(|&k| cb[k].dist(a.bb) < thr).collect();
    let mut best = thr;
    let mut res: Option<(P, P)> = None;
    for &ka in &fa {
        for &kb in &fb {
            if ca[ka].dist(cb[kb]) >= best {
                continue;
            }
            // Cota inferior con el círculo envolvente del chunk B (útil con aristas largas,
            // cuyas cajas no podan nada).
            let bc = cb[kb].center();
            let br = 0.5 * cb[kb].w().hypot(cb[kb].h());
            for sa in ka * CHUNK..((ka + 1) * CHUNK).min(na) {
                let (a0, a1) = seg_at(pa, sa);
                if closest_on_seg(bc, a0, a1).dist(bc) - br >= best {
                    continue;
                }
                for sb in kb * CHUNK..((kb + 1) * CHUNK).min(nb) {
                    let (b0, b1) = seg_at(pb, sb);
                    let mb = (b0 + b1) * 0.5;
                    if closest_on_seg(mb, a0, a1).dist(mb) - 0.5 * b0.dist(b1) >= best {
                        continue;
                    }
                    let (d, qa, qb) = seg_seg(a0, a1, b0, b1);
                    if d < best {
                        // Contacto (incl. error de redondeo en vértices compartidos).
                        if d <= 1e-9 {
                            return Some(Gap {
                                gap: -(ha + hb),
                                pa: qa,
                                pb: qb,
                                cross: true,
                            });
                        }
                        best = d;
                        res = Some((qa, qb));
                    }
                }
            }
        }
    }
    res.map(|(qa, qb)| Gap {
        gap: best - ha - hb,
        pa: qa,
        pb: qb,
        cross: false,
    })
}

/// ¿Está `q` a distancia `<= tol` de la polilínea?
pub fn near_poly(q: P, pts: &[P], closed: bool, chunks: &[Aabb], tol: f64) -> bool {
    let ns = nseg(pts.len(), closed);
    if ns == 0 {
        return pts.first().is_some_and(|&a| a.dist(q) <= tol);
    }
    for (k, c) in chunks.iter().enumerate() {
        if c.dist_pt(q) > tol {
            continue;
        }
        for si in k * CHUNK..((k + 1) * CHUNK).min(ns) {
            let (a, b) = seg_at(pts, si);
            if closest_on_seg(q, a, b).dist(q) <= tol {
                return true;
            }
        }
    }
    false
}

/// Distancia de Hausdorff (vértice-a-polilínea, ambos sentidos) `<= tol`.
pub fn hausdorff_le(a: (&[P], bool, &[Aabb]), b: (&[P], bool, &[Aabb]), tol: f64) -> bool {
    a.0.iter().all(|&q| near_poly(q, b.0, b.1, b.2, tol)) && b.0.iter().all(|&q| near_poly(q, a.0, a.1, a.2, tol))
}

/// Número de vueltas (winding number) de la polilínea cerrada alrededor de `q`.
pub fn winding(pts: &[P], q: P) -> i32 {
    let n = pts.len();
    let mut wn = 0;
    for i in 0..n {
        let (a, b) = seg_at(pts, i);
        let is_left = (b - a).cross(q - a);
        if a.y <= q.y {
            if b.y > q.y && is_left > 0.0 {
                wn += 1;
            }
        } else if b.y <= q.y && is_left < 0.0 {
            wn -= 1;
        }
    }
    wn
}

// ───────────────────────────── broad-phase ─────────────────────────────

/// Sweep-and-prune en X sobre los AABB efectivos expandidos por `margin`.
/// Devuelve pares `(i<j)` ordenados.
pub fn sweep_pairs(s: &Scene, idx: &[u32], margin: f64) -> Vec<(u32, u32)> {
    let eb = |i: u32| s.shapes[i as usize].ebb;
    let mut order = idx.to_vec();
    order.sort_by(|&a, &b| eb(a).x0.total_cmp(&eb(b).x0).then(a.cmp(&b)));
    let mut active: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    for &i in &order {
        let bi = eb(i);
        active.retain(|&a| eb(a).x1 + margin >= bi.x0);
        for &a in &active {
            let ba = eb(a);
            if ba.y0 <= bi.y1 + margin && bi.y0 <= ba.y1 + margin {
                out.push((a.min(i), a.max(i)));
            }
        }
        active.push(i);
    }
    out.sort_unstable();
    out
}

// ───────────────────────────── cobertura y métricas ─────────────────────────────

/// Rejilla de muestreo de celdas cuadradas (muestra en el centro de cada celda).
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub ox: f64,
    pub oy: f64,
    pub cell: f64,
    pub cols: usize,
    pub rows: usize,
}

impl Grid {
    fn span(lo: f64, hi: f64, o: f64, cell: f64, n: usize) -> Option<(usize, usize)> {
        // Celdas cuyo centro cae en [lo, hi].
        let a = ((lo - o) / cell - 0.5).ceil().max(0.0);
        let b = ((hi - o) / cell - 0.5).floor().min(n as f64 - 1.0);
        if a.is_nan() || b.is_nan() || a > b {
            None
        } else {
            Some((a as usize, b as usize))
        }
    }
    fn cells(&self, b: Aabb) -> Option<(usize, usize, usize, usize)> {
        let (c0, c1) = Self::span(b.x0, b.x1, self.ox, self.cell, self.cols)?;
        let (r0, r1) = Self::span(b.y0, b.y1, self.oy, self.cell, self.rows)?;
        Some((c0, c1, r0, r1))
    }
}

/// Diezma el contorno para muestrear: descarta vértices a menos de `d` del último
/// conservado (la sagita resultante es despreciable frente a la celda).
fn decimate<'a>(pts: &'a [P], d: f64, buf: &'a mut Vec<P>) -> &'a [P] {
    if pts.len() < 16 {
        return pts;
    }
    buf.clear();
    let d2 = d * d;
    let mut last = pts[0];
    buf.push(last);
    for &q in &pts[1..pts.len() - 1] {
        let v = q - last;
        if v.dot(v) >= d2 {
            buf.push(q);
            last = q;
        }
    }
    buf.push(pts[pts.len() - 1]);
    buf
}

fn mark_shape(s: &Scene, k: usize, g: &Grid, st: &mut [u32], val: u32, xs: &mut [Vec<(f64, i32)>], buf: &mut Vec<P>) {
    let sh = &s.shapes[k];
    let pts = decimate(s.outline(k), g.cell * 1.5, buf);
    let n = pts.len();
    if n < 2 {
        return;
    }
    if sh.style.fill.on() && n >= 3 {
        if let Some((_, _, r0, r1)) = g.cells(sh.bb) {
            for i in 0..n {
                let (a, b) = seg_at(pts, i);
                if a.y == b.y {
                    continue;
                }
                let (lo, hi, dir) = if a.y < b.y { (a, b, 1) } else { (b, a, -1) };
                // Filas cuyo centro yc ∈ [lo.y, hi.y).
                let ra = ((lo.y - g.oy) / g.cell - 0.5).ceil().max(r0 as f64);
                let rb = (((hi.y - g.oy) / g.cell - 0.5).ceil() - 1.0).min(r1 as f64);
                if ra.is_nan() || rb.is_nan() || ra > rb {
                    continue;
                }
                let k = (hi.x - lo.x) / (hi.y - lo.y);
                let (ra, rb) = (ra as usize, rb as usize);
                for (r, row) in xs.iter_mut().enumerate().take(rb + 1).skip(ra) {
                    let yc = g.oy + (r as f64 + 0.5) * g.cell;
                    row.push((lo.x + (yc - lo.y) * k, dir));
                }
            }
            for (r, row) in xs.iter_mut().enumerate().take(r1 + 1).skip(r0) {
                if row.is_empty() {
                    continue;
                }
                row.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut wn = 0;
                for t in 0..row.len() - 1 {
                    wn += row[t].1;
                    if wn != 0 {
                        if let Some((c0, c1)) = Grid::span(row[t].0, row[t + 1].0, g.ox, g.cell, g.cols) {
                            let base = r * g.cols;
                            for c in &mut st[base + c0..=base + c1] {
                                *c = val;
                            }
                        }
                    }
                }
                row.clear();
            }
        }
    }
    if sh.style.stroke.on() {
        let rad = (sh.style.sw * 0.5).max(g.cell * 0.5);
        let r2 = rad * rad;
        for i in 0..nseg(n, sh.closed) {
            let (a, b) = seg_at(pts, i);
            let mut bb = Aabb::EMPTY;
            bb.add(a);
            bb.add(b);
            let dv = b - a;
            let l = dv.len();
            // Normal unitaria: la franja |n·(q-a)| <= rad acota las columnas de cada fila.
            let (nx, ny) = if l > 0.0 { (-dv.y / l, dv.x / l) } else { (0.0, 0.0) };
            if let Some((c0, c1, r0, r1)) = g.cells(bb.expand(rad)) {
                for r in r0..=r1 {
                    let yc = g.oy + (r as f64 + 0.5) * g.cell;
                    let (mut ca, mut cb) = (c0, c1);
                    if nx.abs() > 1e-9 {
                        let k = ny * (yc - a.y);
                        let (x0, x1) = (a.x + (-rad - k) / nx, a.x + (rad - k) / nx);
                        match Grid::span(x0.min(x1), x0.max(x1), g.ox, g.cell, g.cols) {
                            Some((s0, s1)) => {
                                ca = ca.max(s0);
                                cb = cb.min(s1);
                            }
                            None => continue,
                        }
                    }
                    for c in ca..=cb {
                        let q = p(g.ox + (c as f64 + 0.5) * g.cell, yc);
                        let d = closest_on_seg(q, a, b) - q;
                        if d.dot(d) <= r2 {
                            st[r * g.cols + c] = val;
                        }
                    }
                }
            }
        }
    }
}

/// Bitmap de cobertura de tinta (1 = tinta) respetando `cut=`.
pub fn coverage(s: &Scene, g: &Grid) -> Vec<u8> {
    let n = g.cols * g.rows;
    let mut st = vec![0u32; n];
    let mut out = vec![0u8; n];
    let mut xs: Vec<Vec<(f64, i32)>> = vec![Vec::new(); g.rows];
    let mut used = vec![false; s.shapes.len()];
    for sh in &s.shapes {
        for &c in &sh.cuts {
            used[c as usize] = true;
        }
    }
    let mut cut_cells: Vec<Vec<u32>> = vec![Vec::new(); s.shapes.len()];
    let mut buf: Vec<P> = Vec::new();
    let mut val = 0u32;
    for (k, sh) in s.shapes.iter().enumerate() {
        if !used[k] || sh.bad.is_some() {
            continue;
        }
        val += 1;
        mark_shape(s, k, g, &mut st, val, &mut xs, &mut buf);
        if let Some((c0, c1, r0, r1)) = g.cells(sh.ebb.expand(g.cell)) {
            for r in r0..=r1 {
                for c in c0..=c1 {
                    let i = r * g.cols + c;
                    if st[i] == val {
                        cut_cells[k].push(i as u32);
                    }
                }
            }
        }
    }
    for (k, sh) in s.shapes.iter().enumerate() {
        if !sh.visible() || sh.bad.is_some() {
            continue;
        }
        val += 1;
        mark_shape(s, k, g, &mut st, val, &mut xs, &mut buf);
        for &c in &sh.cuts {
            for &i in &cut_cells[c as usize] {
                if st[i as usize] == val {
                    st[i as usize] = 0;
                }
            }
        }
        if let Some((c0, c1, r0, r1)) = g.cells(sh.ebb.expand(g.cell)) {
            for r in r0..=r1 {
                for c in c0..=c1 {
                    let i = r * g.cols + c;
                    if st[i] == val {
                        out[i] = 1;
                    }
                }
            }
        }
    }
    out
}

/// Métricas de calidad visual.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// % del área del viewBox cubierta por tinta visible.
    pub ink_pct: f64,
    /// Centroide de la tinta (coordenadas del mundo).
    pub centroid: P,
    /// Desplazamiento del centroide respecto al centro del viewBox.
    pub opt: P,
    /// Ancho/alto de la caja ocupada real.
    pub aspect: f64,
    pub ink_box: Aabb,
}

/// Resolución de la rejilla de métricas (celdas en el lado largo).
pub const METRIC_RES: f64 = 128.0;

pub fn metrics(s: &Scene) -> Metrics {
    let cell = s.w.max(s.h) / METRIC_RES;
    let g = Grid {
        ox: 0.0,
        oy: 0.0,
        cell,
        cols: (s.w / cell).ceil().max(1.0) as usize,
        rows: (s.h / cell).ceil().max(1.0) as usize,
    };
    let cov = coverage(s, &g);
    let (mut cnt, mut sx, mut sy) = (0usize, 0.0, 0.0);
    for r in 0..g.rows {
        for c in 0..g.cols {
            if cov[r * g.cols + c] != 0 {
                cnt += 1;
                sx += (c as f64 + 0.5) * cell;
                sy += (r as f64 + 0.5) * cell;
            }
        }
    }
    let mut ink_box = Aabb::EMPTY;
    for sh in &s.shapes {
        if sh.visible() && sh.bad.is_none() {
            ink_box = ink_box.union(sh.ebb);
        }
    }
    let ink_pct = (cnt as f64 * cell * cell / (s.w * s.h) * 100.0).min(100.0);
    let centre = p(s.w * 0.5, s.h * 0.5);
    let centroid = if cnt > 0 {
        p(sx / cnt as f64, sy / cnt as f64)
    } else {
        centre
    };
    let aspect = if ink_box.is_empty() || ink_box.h() <= 0.0 {
        0.0
    } else {
        ink_box.w() / ink_box.h()
    };
    Metrics {
        ink_pct,
        centroid,
        opt: centroid - centre,
        aspect,
        ink_box,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene_with(shapes: Vec<(Geo, Style)>) -> Scene {
        let mut s = Scene {
            w: 100.0,
            h: 100.0,
            ..Default::default()
        };
        for (i, (g, st)) in shapes.into_iter().enumerate() {
            s.shapes.push(Shape::new(format!("s{i}"), Kind::Circle, 1, i as u32, g, st));
        }
        build(&mut s);
        s
    }
    fn fill() -> Style {
        Style::default()
    }
    fn stroke(sw: f64) -> Style {
        Style {
            fill: Paint::None,
            stroke: Paint::Rgb(0),
            sw,
            ..Style::default()
        }
    }

    #[test]
    fn gap_discounts_half_stroke() {
        // Centros a 30, radios 10 → distancia de contornos 10; trazos sw=2 → gap 8.
        let s = scene_with(vec![
            (Geo::Circle { c: p(30.0, 50.0), r: 10.0 }, stroke(2.0)),
            (Geo::Circle { c: p(60.0, 50.0), r: 10.0 }, stroke(2.0)),
        ]);
        let g = effective_gap(&s, 0, 1, 20.0).unwrap();
        assert!((g.gap - 8.0).abs() < 2e-3, "{}", g.gap);
        assert!(!g.cross);
        assert!((g.pa.x - 40.0).abs() < 0.05 && (g.pb.x - 50.0).abs() < 0.05);
        assert!(effective_gap(&s, 0, 1, 5.0).is_none());
        // Relleno sin trazo: gap 10.
        let s = scene_with(vec![
            (Geo::Circle { c: p(30.0, 50.0), r: 10.0 }, fill()),
            (Geo::Rect { x: 50.0, y: 0.0, w: 10.0, h: 100.0, rx: 0.0 }, fill()),
        ]);
        let g = effective_gap(&s, 0, 1, 20.0).unwrap();
        assert!((g.gap - 10.0).abs() < 2e-3);
    }

    #[test]
    fn crossing_and_containment() {
        let s = scene_with(vec![
            (Geo::Circle { c: p(50.0, 50.0), r: 20.0 }, stroke(1.0)),
            (Geo::Line { a: p(0.0, 50.0), b: p(100.0, 50.0) }, stroke(1.0)),
            (Geo::Circle { c: p(50.0, 50.0), r: 15.0 }, fill()),
        ]);
        let g = effective_gap(&s, 0, 1, 1.0).unwrap();
        assert!(g.cross && g.gap <= 0.0);
        // Círculo r=15 dentro del anillo r=20 sw=1: gap 5 - 0.5 = 4.5 (contención limpia).
        let g = effective_gap(&s, 0, 2, 10.0).unwrap();
        assert!(!g.cross && (g.gap - 4.5).abs() < 2e-3, "{}", g.gap);
        assert_eq!(winding(s.outline(0), p(50.0, 50.0)).abs(), 1);
        assert_eq!(winding(s.outline(0), p(5.0, 5.0)), 0);
    }

    #[test]
    fn fillet_is_tangent_arc() {
        let sq = [p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)];
        let mut segs = Vec::new();
        let start = corner_path(&sq, true, Corner::Fillet(2.0), &mut segs).unwrap();
        assert!((start.x - 2.0).abs() < 1e-9 && start.y.abs() < 1e-9);
        let arcs: Vec<_> = segs.iter().filter(|s| matches!(s, Seg::Arc { .. })).collect();
        assert_eq!(arcs.len(), 4);
        if let Seg::Arc { c, r, a0, a1 } = *arcs[0] {
            assert!((c.x - 8.0).abs() < 1e-9 && (c.y - 2.0).abs() < 1e-9 && r == 2.0);
            assert!(((a1 - a0).abs() - FRAC_PI_2).abs() < 1e-9);
        }
        // Área del cuadrado redondeado: 100 - (4 - π)·r².
        let g = Geo::Path { start, s0: 0, n: segs.len() as u32, closed: true };
        let mut out = Vec::new();
        tessellate(&segs, &g, &mut out);
        let a = area(&out).abs();
        assert!((a - (100.0 - (4.0 - PI) * 4.0)).abs() < 0.01, "{a}");
        // Excesivo.
        let mut segs = Vec::new();
        assert!(corner_path(&sq, true, Corner::Fillet(6.0), &mut segs).is_err());
        // Chamfer.
        let mut segs = Vec::new();
        corner_path(&sq, true, Corner::Chamfer(1.0), &mut segs).unwrap();
        assert_eq!(segs.len(), 8);
    }

    #[test]
    fn self_intersection() {
        let bow = [p(0.0, 0.0), p(10.0, 10.0), p(10.0, 0.0), p(0.0, 10.0)];
        assert!(self_intersects(&bow, true));
        let sq = [p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)];
        assert!(!self_intersects(&sq, true));
    }

    #[test]
    fn tessellation_tolerance() {
        let mut out = Vec::new();
        tessellate(&[], &Geo::Circle { c: p(0.0, 0.0), r: 50.0 }, &mut out);
        // Sagita de cada cuerda <= TOL.
        let (a, b) = (out[0], out[1]);
        let mid = (a + b) * 0.5;
        assert!(50.0 - mid.len() <= TOL + 1e-12);
        let segs = [Seg::Cubic(p(0.0, 100.0), p(100.0, 100.0), p(100.0, 0.0))];
        let g = Geo::Path { start: p(0.0, 0.0), s0: 0, n: 1, closed: false };
        out.clear();
        tessellate(&segs, &g, &mut out);
        assert!(out.len() > 16);
        // Punto medio exacto de la cúbica: (50, 75).
        let near = out.iter().map(|q| q.dist(p(50.0, 75.0))).fold(f64::INFINITY, f64::min);
        assert!(near < 0.5);
    }

    #[test]
    fn ink_and_centroid() {
        // Círculo r=25 centrado: área π·625 / 10000 = 19.63 %.
        let s = scene_with(vec![(Geo::Circle { c: p(50.0, 50.0), r: 25.0 }, fill())]);
        let m = metrics(&s);
        assert!((m.ink_pct - 19.63).abs() < 0.5, "{}", m.ink_pct);
        assert!(m.opt.len() < 0.2);
        assert!((m.aspect - 1.0).abs() < 1e-6);
        // Rect a la derecha: centroide desplazado a +x.
        let s = scene_with(vec![(Geo::Rect { x: 60.0, y: 40.0, w: 20.0, h: 20.0, rx: 0.0 }, fill())]);
        let m = metrics(&s);
        assert!((m.opt.x - 20.0).abs() < 0.5 && m.opt.y.abs() < 0.5);
        assert!((m.ink_pct - 4.0).abs() < 0.3);
    }

    #[test]
    fn sweep_finds_neighbours_only() {
        let s = scene_with(vec![
            (Geo::Circle { c: p(10.0, 10.0), r: 5.0 }, fill()),
            (Geo::Circle { c: p(21.0, 10.0), r: 5.0 }, fill()),
            (Geo::Circle { c: p(80.0, 80.0), r: 5.0 }, fill()),
        ]);
        assert_eq!(sweep_pairs(&s, &[0, 1, 2], 2.0), vec![(0, 1)]);
    }

    #[test]
    fn hausdorff_mirror() {
        let s = scene_with(vec![(Geo::Circle { c: p(50.0, 30.0), r: 10.0 }, fill())]);
        let pts = s.outline(0);
        let mir: Vec<P> = pts.iter().map(|q| p(100.0 - q.x, q.y)).collect();
        let mut ch = Vec::new();
        make_chunks(&mir, true, &mut ch);
        assert!(hausdorff_le((&mir, true, &ch), (pts, true, s.chunks_of(0)), 0.05));
        let moved: Vec<P> = pts.iter().map(|q| p(q.x + 1.0, q.y)).collect();
        let mut ch2 = Vec::new();
        make_chunks(&moved, true, &mut ch2);
        assert!(!hausdorff_le((&moved, true, &ch2), (pts, true, s.chunks_of(0)), 0.05));
    }
}
