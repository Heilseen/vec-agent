//! Tests de integración: fixtures, CLI (códigos de salida) y servidor MCP por stdio.

use std::io::Write;
use std::process::{Command, Stdio};

use vec_agent::lint::Rule;
use vec_agent::{compile, emit_proof_svg, emit_svg, lint, ProofOpts};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn broken_fixture_triggers_main_rules() {
    let s = compile(&fixture("broken.vec")).unwrap();
    let r = lint(&s);
    for rule in [
        Rule::Degenerate,
        Rule::OutOfBounds,
        Rule::ThinStroke,
        Rule::MinGap,
        Rule::UnintendedOverlap,
        Rule::UnclosedFill,
        Rule::BrokenSymX,
        Rule::DuplicateShape,
        Rule::OpticalImbalance,
    ] {
        assert!(r.issues.iter().any(|i| i.rule == rule), "missing {}", rule.name());
    }
    assert!(!r.ok());
}

#[test]
fn emblem_fixture_is_clean() {
    let s = compile(&fixture("emblem.vec")).unwrap();
    let r = lint(&s);
    assert!(r.ok() && r.warnings == 0, "{}", vec_agent::format_report(&r));
    let svg = emit_svg(&s);
    assert!(svg.contains("<mask") && svg.contains("linearGradient") && !svg.contains("transform"));
    // Determinismo byte a byte (SVG y Proof Sheet).
    let s2 = compile(&fixture("emblem.vec")).unwrap();
    assert_eq!(svg, emit_svg(&s2));
    assert_eq!(emit_proof_svg(&s, &r, &ProofOpts::default()), emit_proof_svg(&s2, &lint(&s2), &ProofOpts::default()));
}

#[test]
fn stress_fixture_has_about_120_shapes() {
    let s = compile(&fixture("stress.vec")).unwrap();
    assert!((110..=130).contains(&s.shapes.len()), "{}", s.shapes.len());
    assert!(lint(&s).ok());
}

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vec-agent"))
}

#[test]
fn cli_exit_codes_and_outputs() {
    let dir = std::env::temp_dir().join(format!("vec-agent-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = |n: &str| format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"));
    let out = dir.join("e.svg");
    let o = bin().args([&f("emblem.vec"), "--out", out.to_str().unwrap(), "--ascii"]).output().unwrap();
    assert_eq!(o.status.code(), Some(0));
    let text = String::from_utf8(o.stdout).unwrap();
    assert!(text.starts_with("OK ink="), "{text}");
    assert!(text.contains('\u{28FF}'));
    assert!(std::fs::read_to_string(&out).unwrap().starts_with("<svg"));

    let bad = dir.join("b.svg");
    let o = bin().args([&f("broken.vec"), "--out", bad.to_str().unwrap()]).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8(o.stdout).unwrap().starts_with("FAIL "));
    assert!(!bad.exists(), "no export without --force");
    let o = bin().args([&f("broken.vec"), "--out", bad.to_str().unwrap(), "--force"]).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(bad.exists());

    // stdin + error de parse → código 2 con linea:col.
    let mut c = bin().arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(b"vb 10 10\nc a 5 5 nope\n").unwrap();
    let o = c.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8(o.stderr).unwrap().contains("<stdin>:2:9:"));

    let o = bin().args([&f("emblem.vec"), "--json"]).output().unwrap();
    let j = vec_agent::json::Json::parse(String::from_utf8(o.stdout).unwrap().trim()).unwrap();
    assert_eq!(j.get("ok").unwrap().as_bool(), Some(true));

    let o = bin().args(["--bench", &f("stress.vec")]).output().unwrap();
    assert!(String::from_utf8(o.stdout).unwrap().contains("median="));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "png")]
#[test]
fn cli_proof_png() {
    let dir = std::env::temp_dir().join(format!("vec-agent-png-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let proof = dir.join("p.png");
    let o = bin()
        .args([
            &format!("{}/tests/fixtures/broken.vec", env!("CARGO_MANIFEST_DIR")),
            "--proof",
            proof.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(&std::fs::read(&proof).unwrap()[..4], b"\x89PNG");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mcp_over_stdio() {
    let mut c = bin().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let src = fixture("emblem.vec");
    let mut esc = String::new();
    vec_agent::json::escape_into(&mut esc, &src);
    let reqs = format!(
        "{}\n{}\n{}\n{}\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        format_args!(r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"preview_vec","arguments":{{"source":{esc}}}}}}}"#),
    );
    c.stdin.take().unwrap().write_all(reqs.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    let out = String::from_utf8(o.stdout).unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "one response per request, none for the notification");
    let prev = vec_agent::json::Json::parse(lines[2]).unwrap();
    let content = prev.get("result").unwrap().get("content").unwrap().as_arr().unwrap();
    assert!(content[0].get("text").unwrap().as_str().unwrap().starts_with("OK ink="));
    #[cfg(feature = "png")]
    {
        assert_eq!(content[1].get("type").unwrap().as_str(), Some("image"));
        let png = vec_agent::json::base64_decode(content[1].get("data").unwrap().as_str().unwrap()).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
