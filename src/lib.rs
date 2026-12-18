//! `vec-agent`: motor vectorial SVG paramétrico, linter geométrico de fabricabilidad y
//! estudio visual (Logo Proof Sheet + Braille) para agentes de IA. Ver `CLAUDE.md`.
#![forbid(unsafe_code)]

pub mod braille;
pub mod dsl;
pub mod expr;
pub mod geom;
pub mod json;
pub mod lint;
pub mod mcp;
pub mod svg;

pub use braille::render_braille;
pub use dsl::DslError;
pub use geom::Scene;
pub use lint::{format_report, Report};
#[cfg(feature = "png")]
pub use svg::render_png;
pub use svg::{emit_proof_svg, emit_svg, ProofOpts};

/// Parsea el DSL y construye la geometría (teselación incluida).
pub fn compile(src: &str) -> Result<Scene, DslError> {
    dsl::parse(src)
}

/// Ejecuta las 10 reglas de lint y calcula las métricas visuales.
pub fn lint(scene: &Scene) -> Report {
    lint::lint(scene)
}

/// Resultado de `check`: escena, informe y microsegundos (parse + geometría + lint).
pub struct Checked {
    pub scene: Scene,
    pub report: Report,
    pub micros: u128,
}

/// Compila + lint midiendo el tiempo.
pub fn check(src: &str) -> Result<Checked, DslError> {
    let t = std::time::Instant::now();
    let scene = compile(src)?;
    let report = lint(&scene);
    Ok(Checked {
        micros: t.elapsed().as_micros(),
        scene,
        report,
    })
}

/// Rasteriza el Proof Sheet (atajo).
#[cfg(feature = "png")]
pub fn render_proof_png(scene: &Scene, report: &Report, opts: &ProofOpts) -> Result<Vec<u8>, String> {
    render_png(&emit_proof_svg(scene, report, opts), opts.width)
}
