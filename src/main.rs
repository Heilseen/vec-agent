//! CLI de `vec-agent` (parser de argumentos propio, sin dependencias).
#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::process::ExitCode;
use std::time::Instant;

use vec_agent::json::{obj, s, Json};
use vec_agent::lint::{issue_line, status_line};
use vec_agent::{check, compile, emit_proof_svg, emit_svg, lint, mcp, render_braille, ProofOpts};

const USAGE: &str = "\
vec-agent — parametric SVG logo engine, geometric linter and visual proof studio

USAGE:
  vec-agent <INPUT.vec | -> [--out out.svg | -] [--png out.png] [--proof proof.png]
            [--proof-svg proof.svg] [--ascii] [--json] [--force]
  vec-agent --bench <INPUT.vec>     1000 in-memory runs (parse+geom+lint+svg): median/p99 µs
  vec-agent mcp                     MCP JSON-RPC 2.0 server on stdio

Exit codes: 0 OK (warnings allowed), 1 lint errors, 2 usage/parse/IO error.
--out/--png are skipped when lint errors remain unless --force; --proof/--ascii always run.";

#[derive(Default)]
struct Cli {
    input: Option<String>,
    out: Option<String>,
    png: Option<String>,
    proof: Option<String>,
    proof_svg: Option<String>,
    ascii: bool,
    json: bool,
    force: bool,
    bench: Option<String>,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(c) => ExitCode::from(c),
        Err(m) => {
            eprintln!("error: {m}");
            ExitCode::from(2)
        }
    }
}

fn parse_args(args: &[String]) -> Result<Option<Cli>, String> {
    let mut c = Cli::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "-V" | "--version" => {
                println!("vec-agent {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--out" | "-o" => c.out = Some(val(a)?),
            "--png" => c.png = Some(val(a)?),
            "--proof" => c.proof = Some(val(a)?),
            "--proof-svg" => c.proof_svg = Some(val(a)?),
            "--bench" => c.bench = Some(val(a)?),
            "--ascii" => c.ascii = true,
            "--json" => c.json = true,
            "--force" => c.force = true,
            x if x.starts_with("--") => return Err(format!("unknown flag {x}\n\n{USAGE}")),
            x => {
                if c.input.is_some() {
                    return Err(format!("unexpected argument {x}"));
                }
                c.input = Some(x.to_string());
            }
        }
    }
    Ok(Some(c))
}

fn read_input(path: &str) -> Result<String, String> {
    if path == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).map_err(|e| format!("stdin: {e}"))?;
        Ok(s)
    } else {
        std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
    }
}

fn write_file(path: &str, data: &[u8]) -> Result<(), String> {
    if path == "-" {
        let mut o = std::io::stdout().lock();
        o.write_all(data).and_then(|_| o.flush()).map_err(|e| format!("stdout: {e}"))
    } else {
        std::fs::write(path, data).map_err(|e| format!("{path}: {e}"))
    }
}

#[cfg(feature = "png")]
fn png(svg: &str, width: u32) -> Result<Vec<u8>, String> {
    vec_agent::render_png(svg, width)
}
#[cfg(not(feature = "png"))]
fn png(_svg: &str, _width: u32) -> Result<Vec<u8>, String> {
    Err("built without the `png` feature (rebuild with default features)".into())
}

fn run(args: &[String]) -> Result<u8, String> {
    if args.first().map(String::as_str) == Some("mcp") {
        mcp::serve().map_err(|e| format!("mcp: {e}"))?;
        return Ok(0);
    }
    let Some(cli) = parse_args(args)? else {
        if !args.iter().any(|a| a == "-V" || a == "--version") {
            println!("{USAGE}");
        }
        return Ok(0);
    };
    if let Some(path) = &cli.bench {
        return bench(path);
    }
    let Some(input) = &cli.input else {
        return Err(format!("missing input\n\n{USAGE}"));
    };
    let src = read_input(input)?;
    let c = match check(&src) {
        Ok(c) => c,
        Err(e) => {
            let name = if input == "-" { "<stdin>" } else { input };
            eprintln!("{name}:{e}");
            return Ok(2);
        }
    };
    let (scene, report) = (&c.scene, &c.report);
    let mut msg = String::new();
    if cli.json {
        let issues = report
            .issues
            .iter()
            .map(|i| {
                let mut v = vec![
                    ("sev", s(if i.rule.is_error() { "E" } else { "W" })),
                    ("rule", s(i.rule.name())),
                    ("ids", s(&i.ids)),
                    ("msg", s(&i.msg)),
                ];
                if let Some(a) = i.at {
                    v.push(("at", Json::Arr(vec![Json::Num(r2(a.x)), Json::Num(r2(a.y))])));
                }
                obj(v)
            })
            .collect();
        let j = obj(vec![
            ("ok", Json::Bool(report.ok())),
            ("errors", Json::Num(report.errors as f64)),
            ("warnings", Json::Num(report.warnings as f64)),
            ("ink_pct", Json::Num(r2(report.ink_pct))),
            ("optical_offset", Json::Arr(vec![Json::Num(r2(report.opt.x)), Json::Num(r2(report.opt.y))])),
            ("aspect", Json::Num(r2(report.aspect))),
            ("shapes", Json::Num(report.shapes as f64)),
            ("us", Json::Num(c.micros as f64)),
            ("issues", Json::Arr(issues)),
        ]);
        msg.push_str(&j.to_json());
    } else {
        msg.push_str(&status_line(report));
        for i in &report.issues {
            msg.push('\n');
            msg.push_str(&issue_line(i));
        }
    }
    if cli.ascii {
        msg.push('\n');
        msg.push_str(render_braille(scene, 40).trim_end_matches('\n'));
    }
    // El estado va a stderr si el SVG sale por stdout.
    if cli.out.as_deref() == Some("-") {
        eprintln!("{msg}");
    } else {
        println!("{msg}");
    }

    let export = report.ok() || cli.force;
    let svg = emit_svg(scene);
    if let Some(o) = &cli.out {
        if export {
            write_file(o, svg.as_bytes())?;
        } else {
            eprintln!("skipped {o}: lint errors (use --force)");
        }
    }
    if let Some(o) = &cli.png {
        if export {
            write_file(o, &png(&svg, 1024)?)?;
        } else {
            eprintln!("skipped {o}: lint errors (use --force)");
        }
    }
    if cli.proof.is_some() || cli.proof_svg.is_some() {
        let opts = ProofOpts::default();
        let proof = emit_proof_svg(scene, report, &opts);
        if let Some(o) = &cli.proof_svg {
            write_file(o, proof.as_bytes())?;
        }
        if let Some(o) = &cli.proof {
            write_file(o, &png(&proof, opts.width)?)?;
        }
    }
    Ok(if report.ok() { 0 } else { 1 })
}

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn bench(path: &str) -> Result<u8, String> {
    let src = read_input(path)?;
    let sc = compile(&src).map_err(|e| format!("{path}:{e}"))?;
    let shapes = sc.shapes.len();
    let svg_len = emit_svg(&sc).len();
    const N: usize = 1000;
    let mut t = Vec::with_capacity(N);
    for k in 0..N + 50 {
        let t0 = Instant::now();
        let sc = compile(&src).map_err(|e| e.to_string())?;
        let r = lint(&sc);
        let svg = emit_svg(&sc);
        std::hint::black_box((r.errors, svg.len()));
        if k >= 50 {
            t.push(t0.elapsed().as_nanos() as f64 / 1000.0);
        }
    }
    t.sort_by(f64::total_cmp);
    println!(
        "bench n={N} shapes={shapes} svg={svg_len}B median={:.1}us p99={:.1}us min={:.1}us max={:.1}us",
        t[N / 2],
        t[N * 99 / 100],
        t[0],
        t[N - 1]
    );
    Ok(0)
}
