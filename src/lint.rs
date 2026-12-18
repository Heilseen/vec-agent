//! Las 10 reglas geométricas y de fabricabilidad + métricas de calidad visual.

use std::fmt::Write as _;

use crate::geom::{self, effective_gap, hausdorff_le, make_chunks, p, sweep_pairs, winding, Aabb, Scene, P};

/// Tolerancia de simetría y duplicados.
pub const SYM_TOL: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    Degenerate,
    OutOfBounds,
    ThinStroke,
    MinGap,
    UnintendedOverlap,
    UnclosedFill,
    BrokenSymX,
    BrokenSymY,
    DuplicateShape,
    OpticalImbalance,
}

impl Rule {
    pub const ALL: [Rule; 10] = [
        Rule::Degenerate,
        Rule::OutOfBounds,
        Rule::ThinStroke,
        Rule::MinGap,
        Rule::UnintendedOverlap,
        Rule::UnclosedFill,
        Rule::BrokenSymX,
        Rule::BrokenSymY,
        Rule::DuplicateShape,
        Rule::OpticalImbalance,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Rule::Degenerate => "degenerate",
            Rule::OutOfBounds => "out-of-bounds",
            Rule::ThinStroke => "thin-stroke",
            Rule::MinGap => "min-gap",
            Rule::UnintendedOverlap => "unintended-overlap",
            Rule::UnclosedFill => "unclosed-fill",
            Rule::BrokenSymX => "broken-sym-x",
            Rule::BrokenSymY => "broken-sym-y",
            Rule::DuplicateShape => "duplicate-shape",
            Rule::OpticalImbalance => "optical-imbalance",
        }
    }
    pub fn is_error(self) -> bool {
        !matches!(
            self,
            Rule::UnintendedOverlap | Rule::UnclosedFill | Rule::DuplicateShape | Rule::OpticalImbalance
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub rule: Rule,
    /// `a` o `a|b`.
    pub ids: String,
    pub msg: String,
    /// Punto de referencia (`@x,y`).
    pub at: Option<P>,
    /// Segundo punto de la cota (par más cercano).
    pub at2: Option<P>,
    /// Caja a resaltar en el Proof Sheet.
    pub bbox: Option<Aabb>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub issues: Vec<Issue>,
    pub errors: usize,
    pub warnings: usize,
    pub ink_pct: f64,
    pub centroid: P,
    pub opt: P,
    pub aspect: f64,
    pub shapes: usize,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.errors == 0
    }
}

fn push(v: &mut Vec<Issue>, rule: Rule, ids: String, msg: String, at: Option<P>, at2: Option<P>, bbox: Option<Aabb>) {
    v.push(Issue { rule, ids, msg, at, at2, bbox });
}

fn allowed(s: &Scene, i: usize, j: usize) -> bool {
    let (a, b) = (&s.shapes[i], &s.shapes[j]);
    let base_a = &s.shapes[a.base as usize].id;
    let base_b = &s.shapes[b.base as usize].id;
    a.allow.iter().any(|x| x == &b.id || x == base_b) || b.allow.iter().any(|x| x == &a.id || x == base_a)
}

/// Ejecuta las 10 reglas y calcula las métricas.
pub fn lint(s: &Scene) -> Report {
    let mut v: Vec<Issue> = Vec::new();
    let r = &s.rules;
    let n = s.shapes.len();
    let good = |i: usize| s.shapes[i].bad.is_none();

    // 1. degenerate
    for sh in &s.shapes {
        if let Some(why) = &sh.bad {
            let bb = if sh.bb.finite() { Some(sh.bb) } else { None };
            push(&mut v, Rule::Degenerate, sh.id.clone(), why.clone(), None, None, bb);
        }
    }
    // 2. out-of-bounds (solo tinta visible)
    for (i, sh) in s.shapes.iter().enumerate() {
        if !good(i) || !sh.visible() {
            continue;
        }
        let e = sh.ebb;
        let mut msg = String::new();
        for (name, ex) in [("left", -e.x0), ("top", -e.y0), ("right", e.x1 - s.w), ("bottom", e.y1 - s.h)] {
            if ex > 1e-6 {
                if !msg.is_empty() {
                    msg.push(' ');
                }
                let _ = write!(msg, "{name}+{}", fmt_g(ex));
            }
        }
        if !msg.is_empty() {
            push(&mut v, Rule::OutOfBounds, sh.id.clone(), msg, None, None, Some(e));
        }
    }
    // 3. thin-stroke
    for (i, sh) in s.shapes.iter().enumerate() {
        if good(i) && sh.style.stroke.on() && sh.style.op > 0.0 && sh.style.sw < r.min_s {
            push(
                &mut v,
                Rule::ThinStroke,
                sh.id.clone(),
                format!("sw={}<{}", fmt_g(sh.style.sw), fmt_g(r.min_s)),
                None,
                None,
                Some(sh.ebb),
            );
        }
    }
    // 4/5. min-gap + unintended-overlap (+ candidatos para 9)
    let cand: Vec<u32> = (0..n)
        .filter(|&i| good(i) && (s.shapes[i].visible() || s.shapes[i].is_cut()))
        .map(|i| i as u32)
        .collect();
    let pairs = sweep_pairs(s, &cand, r.min_g.max(SYM_TOL));
    let mut overlaps = Vec::new();
    for &(i, j) in &pairs {
        let (i, j) = (i as usize, j as usize);
        let (a, b) = (&s.shapes[i], &s.shapes[j]);
        let (ca, cb) = (a.is_cut(), b.is_cut());
        if ca && cb {
            continue;
        }
        if ca || cb {
            // Corte vs destino: grosor de pared restante.
            let (c, t) = if ca { (i, j) } else { (j, i) };
            if !s.shapes[t].cuts.contains(&(c as u32)) {
                continue;
            }
            if let Some(g) = effective_gap(s, t, c, r.min_g) {
                if !g.cross && g.gap > 0.0 && g.gap < r.min_g {
                    push(
                        &mut v,
                        Rule::MinGap,
                        format!("{}|{}", s.shapes[t].id, s.shapes[c].id),
                        format!("wall={}<{}", fmt_g(g.gap), fmt_g(r.min_g)),
                        Some(g.pa),
                        Some(g.pb),
                        None,
                    );
                }
            }
            continue;
        }
        let Some(g) = effective_gap(s, i, j, r.min_g) else {
            continue;
        };
        let ids = format!("{}|{}", a.id, b.id);
        if g.cross || g.gap <= 0.0 {
            if !allowed(s, i, j) {
                overlaps.push(Issue {
                    rule: Rule::UnintendedOverlap,
                    ids,
                    msg: if g.cross { "edges cross".into() } else { "strokes touch".into() },
                    at: Some(g.pa),
                    at2: None,
                    bbox: None,
                });
            }
        } else if g.gap < r.min_g {
            // ¿Lámina dentro de una figura rellena?
            let inside = (b.closed && b.style.fill.on() && winding(s.outline(j), g.pa) != 0)
                || (a.closed && a.style.fill.on() && winding(s.outline(i), g.pb) != 0);
            let what = if inside { "sliver" } else { "gap" };
            push(
                &mut v,
                Rule::MinGap,
                ids,
                format!("{what}={}<{}", fmt_g(g.gap), fmt_g(r.min_g)),
                Some(g.pa),
                Some(g.pb),
                None,
            );
        }
    }
    v.extend(overlaps);
    // 6. unclosed-fill
    for (i, sh) in s.shapes.iter().enumerate() {
        if good(i) && sh.is_open_kind() && sh.style.fill.on() && !sh.is_cut() && sh.style.op > 0.0 {
            push(
                &mut v,
                Rule::UnclosedFill,
                sh.id.clone(),
                format!("fill on open {}", sh.kind.tag()),
                None,
                None,
                Some(sh.ebb),
            );
        }
    }
    // 7/8. simetrías
    for (axis, on, rule) in [(0, r.sym_x, Rule::BrokenSymX), (1, r.sym_y, Rule::BrokenSymY)] {
        if !on {
            continue;
        }
        let mut mir: Vec<P> = Vec::new();
        let mut ch: Vec<Aabb> = Vec::new();
        for &i in &cand {
            let i = i as usize;
            let a = &s.shapes[i];
            mir.clear();
            ch.clear();
            let f = |q: P| if axis == 0 { p(s.w - q.x, q.y) } else { p(q.x, s.h - q.y) };
            mir.extend(s.outline(i).iter().map(|&q| f(q)));
            make_chunks(&mir, a.closed, &mut ch);
            let bb = if axis == 0 {
                Aabb { x0: s.w - a.bb.x1, x1: s.w - a.bb.x0, ..a.bb }
            } else {
                Aabb { y0: s.h - a.bb.y1, y1: s.h - a.bb.y0, ..a.bb }
            };
            let found = cand.iter().any(|&j| {
                let j = j as usize;
                let b = &s.shapes[j];
                b.is_cut() == a.is_cut()
                    && bb.near(b.bb, SYM_TOL)
                    && hausdorff_le((&mir, a.closed, &ch), (s.outline(j), b.closed, s.chunks_of(j)), SYM_TOL)
            });
            if !found {
                let axis_s = if axis == 0 { "x=w/2" } else { "y=h/2" };
                push(&mut v, rule, a.id.clone(), format!("no mirror across {axis_s}"), None, None, Some(a.ebb));
            }
        }
    }
    // 9. duplicate-shape
    for &(i, j) in &pairs {
        let (i, j) = (i as usize, j as usize);
        let (a, b) = (&s.shapes[i], &s.shapes[j]);
        if a.is_cut() == b.is_cut()
            && a.bb.near(b.bb, SYM_TOL)
            && hausdorff_le(
                (s.outline(i), a.closed, s.chunks_of(i)),
                (s.outline(j), b.closed, s.chunks_of(j)),
                SYM_TOL,
            )
        {
            push(
                &mut v,
                Rule::DuplicateShape,
                format!("{}|{}", a.id, b.id),
                "same geometry".into(),
                Some(a.bb.center()),
                None,
                Some(a.ebb),
            );
        }
    }
    // 10. optical-imbalance + rango de tinta
    let m = geom::metrics(s);
    if let Some(tol) = r.opt_bal {
        let d = m.opt.len();
        if d > tol {
            push(
                &mut v,
                Rule::OpticalImbalance,
                "-".into(),
                format!("opt={},{} |{}|>{}", fmt_s(m.opt.x), fmt_s(m.opt.y), fmt_g(d), fmt_g(tol)),
                Some(m.centroid),
                Some(p(s.w * 0.5, s.h * 0.5)),
                None,
            );
        }
    }
    if let Some(lo) = r.ink_min {
        if m.ink_pct < lo {
            push(&mut v, Rule::OpticalImbalance, "-".into(), format!("ink={:.1}%<{}%", m.ink_pct, fmt_g(lo)), None, None, None);
        }
    }
    if let Some(hi) = r.ink_max {
        if m.ink_pct > hi {
            push(&mut v, Rule::OpticalImbalance, "-".into(), format!("ink={:.1}%>{}%", m.ink_pct, fmt_g(hi)), None, None, None);
        }
    }
    let errors = v.iter().filter(|x| x.rule.is_error()).count();
    Report {
        warnings: v.len() - errors,
        errors,
        issues: v,
        ink_pct: m.ink_pct,
        centroid: m.centroid,
        opt: m.opt,
        aspect: m.aspect,
        shapes: n,
    }
}

/// Número compacto (hasta 2 decimales, sin ceros sobrantes).
pub fn fmt_g(x: f64) -> String {
    let mut s = format!("{x:.2}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

/// Número con signo explícito y 1 decimal (`+0.0`).
pub fn fmt_s(x: f64) -> String {
    let x = if x.abs() < 0.05 { 0.0 } else { x };
    format!("{x:+.1}")
}

/// Línea de estado: `OK ink=28.4% opt=+0.0,-0.2` o `FAIL 2e 1w`.
pub fn status_line(r: &Report) -> String {
    if r.ok() {
        let mut s = format!("OK ink={:.1}% opt={},{}", r.ink_pct, fmt_s(r.opt.x), fmt_s(r.opt.y));
        if r.warnings > 0 {
            let _ = write!(s, " {}w", r.warnings);
        }
        s
    } else {
        format!("FAIL {}e {}w", r.errors, r.warnings)
    }
}

/// Una línea densa por issue: `E min-gap a|b gap=0.4<1 @12.3,45.6`.
pub fn issue_line(i: &Issue) -> String {
    let mut s = format!("{} {} {} {}", if i.rule.is_error() { 'E' } else { 'W' }, i.rule.name(), i.ids, i.msg);
    if let Some(a) = i.at {
        let _ = write!(s, " @{:.1},{:.1}", a.x, a.y);
    }
    s
}

/// Informe completo compacto (estado + issues).
pub fn format_report(r: &Report) -> String {
    let mut s = status_line(r);
    for i in &r.issues {
        s.push('\n');
        s.push_str(&issue_line(i));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::parse;

    fn rules(src: &str) -> Vec<(Rule, String)> {
        let s = parse(src).unwrap_or_else(|e| panic!("{e}"));
        lint(&s).issues.into_iter().map(|i| (i.rule, i.ids)).collect()
    }
    fn has(src: &str, r: Rule) -> bool {
        rules(src).iter().any(|x| x.0 == r)
    }

    #[test]
    fn r1_degenerate() {
        assert!(has("vb 100 100\nc a 50 50 0", Rule::Degenerate));
        assert!(has("vb 100 100\np a 0,0 10,10 10,0 0,10", Rule::Degenerate));
        assert!(has("vb 100 100\nreg a 50 50 10 6 fillet=50", Rule::Degenerate));
        assert!(!has("vb 100 100\nreg a 50 50 10 6 fillet=2", Rule::Degenerate));
    }

    #[test]
    fn r2_out_of_bounds() {
        let s = parse("vb 100 100\nc a 95 50 10").unwrap();
        let r = lint(&s);
        assert_eq!(r.issues[0].rule, Rule::OutOfBounds);
        assert_eq!(r.issues[0].msg, "right+5");
        // El trazo cuenta: r=49, sw=4 → excede 1.
        assert!(has("vb 100 100\nc a 50 50 49 s=#000 sw=4", Rule::OutOfBounds));
        assert!(!has("vb 100 100\nc a 50 50 49", Rule::OutOfBounds));
        // Los cortes no cuentan.
        assert!(!has("vb 100 100\nc a 50 50 40\nc k 100 50 10 cut=a", Rule::OutOfBounds));
    }

    #[test]
    fn r3_thin_stroke() {
        assert!(has("vb 100 100\nl a 10 10 90 90 sw=.5", Rule::ThinStroke));
        assert!(!has("vb 100 100\nl a 10 10 90 90 sw=1", Rule::ThinStroke));
        assert!(!has("rule min_s=.2\nvb 100 100\nl a 10 10 90 90 sw=.5", Rule::ThinStroke));
    }

    #[test]
    fn r4_min_gap() {
        let s = parse("vb 100 100\nc a 30 50 10\nc b 50.5 50 10").unwrap();
        let r = lint(&s);
        let i = &r.issues[0];
        assert_eq!(i.rule, Rule::MinGap);
        assert_eq!(i.ids, "a|b");
        assert!(i.msg.starts_with("gap=0.5"), "{}", i.msg);
        let at = i.at.unwrap();
        assert!((at.x - 40.0).abs() < 0.01 && (at.y - 50.0).abs() < 0.01);
        assert!(!has("vb 100 100\nc a 30 50 10\nc b 51.5 50 10", Rule::MinGap));
        // Pared de un corte demasiado fina.
        assert!(has("vb 100 100\nc a 50 50 20\nc h 50 50 19.5 cut=a", Rule::MinGap));
        assert!(!has("vb 100 100\nc a 50 50 20\nc h 50 50 15 cut=a", Rule::MinGap));
        // Lámina dentro de figura rellena.
        let s = parse("vb 100 100\nc a 50 50 20\nc b 50 50 19.6 f=#f00").unwrap();
        assert!(lint(&s).issues[0].msg.starts_with("sliver"));
    }

    #[test]
    fn r5_overlap() {
        assert!(has("vb 100 100\nc a 40 50 10\nc b 50 50 10", Rule::UnintendedOverlap));
        assert!(!has("vb 100 100\nc a 40 50 10 allow=b\nc b 50 50 10", Rule::UnintendedOverlap));
        assert!(!has("vb 100 100\nc a 40 50 10\nc b 50 50 10 cut=a", Rule::UnintendedOverlap));
        // Contención limpia dentro de anillo de trazo: ni overlap ni gap.
        assert!(rules("vb 100 100\nc ring 50 50 30 s=#000 sw=2 f=none\nc dot 50 50 10").is_empty());
        // allow por id base cubre copias radiales.
        assert!(!has("vb 100 100\nr p 45 5 10 30 rad=8 allow=p", Rule::UnintendedOverlap));
    }

    #[test]
    fn r6_unclosed_fill() {
        assert!(has("vb 100 100\np a 10,10 90,10 50,80 open f=#000", Rule::UnclosedFill));
        assert!(has("vb 100 100\na a 50 50 20 0 180 f=#f00", Rule::UnclosedFill));
        assert!(!has("vb 100 100\na a 50 50 20 0 180", Rule::UnclosedFill));
    }

    #[test]
    fn r7_r8_symmetry() {
        assert!(has("rule sym_x\nvb 100 100\nc a 30 50 5", Rule::BrokenSymX));
        assert!(!has("rule sym_x\nvb 100 100\nc a 30 50 5 mx", Rule::BrokenSymX));
        assert!(!has("rule sym_x\nvb 100 100\nc a 50 30 5", Rule::BrokenSymX));
        assert!(has("rule sym_y\nvb 100 100\nc a 50 30 5", Rule::BrokenSymY));
        assert!(!has("rule sym_x sym_y\nvb 100 100\nc a 30 30 5 mxy", Rule::BrokenSymY));
        assert!(!has("rule sym_x\nvb 100 100\nc a 30 50 5\nc b 70.02 50 5", Rule::BrokenSymX));
        assert!(has("rule sym_x\nvb 100 100\nc a 30 50 5\nc b 70.2 50 5", Rule::BrokenSymX));
    }

    #[test]
    fn r9_duplicate() {
        let r = rules("vb 100 100\nc a 50 50 10\nc b 50.01 50 10 allow=a");
        assert!(r.contains(&(Rule::DuplicateShape, "a|b".into())));
        assert!(!has("vb 100 100\nc a 50 50 10\nc b 50.2 50 10 allow=a", Rule::DuplicateShape));
    }

    #[test]
    fn r10_optical() {
        assert!(has("rule opt_bal=1\nvb 100 100\nc a 70 50 10", Rule::OpticalImbalance));
        assert!(!has("rule opt_bal=1\nvb 100 100\nc a 50 50 10", Rule::OpticalImbalance));
        assert!(has("rule ink_min=50\nvb 100 100\nc a 50 50 10", Rule::OpticalImbalance));
        assert!(has("rule ink_max=1\nvb 100 100\nc a 50 50 10", Rule::OpticalImbalance));
    }

    #[test]
    fn report_format() {
        let s = parse("vb 100 100\nc a 50 50 20").unwrap();
        let r = lint(&s);
        assert!(r.ok());
        // π·20²/100² = 12.57 % (la rejilla de muestreo da ±0.2).
        assert!((r.ink_pct - 12.57).abs() < 0.2, "{}", r.ink_pct);
        assert_eq!(status_line(&r), format!("OK ink={:.1}% opt=+0.0,+0.0", r.ink_pct));
        let s = parse("vb 100 100\nc a 95 50 10\nc b 0 0 0").unwrap();
        let r = lint(&s);
        assert_eq!(status_line(&r), "FAIL 2e 0w");
        assert_eq!(issue_line(&r.issues[0]), "E degenerate b radius <= 0");
        assert_eq!(issue_line(&r.issues[1]), "E out-of-bounds a right+5");
    }
}
