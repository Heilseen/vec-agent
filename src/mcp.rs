//! Servidor MCP (JSON-RPC 2.0 sobre stdio, un mensaje JSON por línea) diseñado para que el
//! agente **mire y mejore** sus logos: `check_vec`, `preview_vec` (imagen PNG nativa),
//! `compile_vec` y el prompt `design_logo`.

use std::io::{self, BufRead, Write};

use crate::json::{base64_encode, obj, s, Json};
use crate::lint::{fmt_s, format_report, Report};

pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Chuleta del DSL (compartida por instrucciones y prompt).
pub const CHEATSHEET: &str = "\
DSL — one directive per line; '#' starts a comment; every number accepts an expression
(w/2, r/phi, px(cx,r,deg), py(cy,r,deg), sin/cos/tan in radians, rad(), deg(), sqrt, abs, min, max).
Write expressions without spaces (spaces are allowed only inside parentheses).
  vb W H                                  viewBox, required first (defines w, h)
  let name=expr                           immutable variable
  grad id lin x1 y1 x2 y2 #c@0 #c@1 ...   linear gradient  -> f=url(#id) / s=url(#id)
  grad id rad cx cy r #c@0 #c@1 ...       radial gradient
  rule min_s=1 min_g=1 sym_x sym_y opt_bal=2 ink_min=10 ink_max=60 prec=2
  c id cx cy r            e id cx cy rx ry        r id x y w h [rx=]     l id x1 y1 x2 y2
  p id x,y x,y ... [open] [fillet=r | chamfer=d]  polygon with REAL rounded / bevelled corners
  reg id cx cy r n [rot=deg] [fillet=|chamfer=]   regular n-gon (rot=0 -> vertex up)
  star id cx cy r_out r_in n [rot=] [fillet=]     n-point star / diamond
  a id cx cy r a0 a1        arc in degrees (0 = +x, clockwise, y down)
  q id x0,y0 cx,cy x1,y1    b id x0,y0 c1x,c1y c2x,c2y x1,y1
Flags: f=#hex|url(#g)|none  s=...  sw=  cap=b|r|s  join=m|r|b  dash=a,b  op=0..1
       rot=deg[@px,py]  mx | my | mxy (mirror copies id_mx, id_my, id_mxy across w/2, h/2)
       rad=n[@px,py] (radial array id_r1.. around the centre)
       cut=<id>|all  -> NEGATIVE SPACE: this shape becomes a subtractive mask on the target(s)
       allow=id,...  -> intended overlap (allow=<own id> lets its own copies overlap)
Defaults: closed shapes fill #000; open shapes stroke #000 sw=1.
Lint: E degenerate, out-of-bounds, thin-stroke, min-gap, broken-sym-x/y; W unintended-overlap,
unclosed-fill, duplicate-shape, optical-imbalance. Line format: <E|W> <rule> <ids> <detail> [@x,y].";

const WORKFLOW: &str = "\
Creative loop — follow it, the tools are built for it:
1. IDEA FIRST: pick one concept and its proportions; encode them with `let` variables (phi, px/py);
   build with fillet=/chamfer= corners and cut= negative space rather than loose rigid primitives.
2. STRUCTURE: iterate with check_vec (cheap, text only; ascii=true adds a Braille thumbnail) until it says OK.
3. LOOK: ALWAYS call preview_vec and inspect the 4-panel Logo Proof Sheet before you consider a logo done.
4. CRITIQUE what you see: is the 1-bit silhouette iconic? does it read at 16 px? does the negative space
   breathe (also on dark)? is the weight balanced (green cross vs centre)? is there tension, or is it generic?
5. REFINE the DSL at least once after looking, preview_vec again, and only then call compile_vec.";

fn instructions() -> String {
    format!(
        "vec-agent: parametric SVG logo engine + geometric linter + visual proof studio.\n{WORKFLOW}\n\n{CHEATSHEET}"
    )
}

/// Bucle stdio: una petición JSON por línea, una respuesta por línea.
pub fn serve() -> io::Result<()> {
    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(r) = handle_line(&line) {
            out.write_all(r.as_bytes())?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Procesa una línea JSON-RPC; `None` para notificaciones.
pub fn handle_line(line: &str) -> Option<String> {
    match Json::parse(line) {
        Err(e) => Some(error(Json::Null, -32700, &format!("parse error: {e}")).to_json()),
        Ok(Json::Arr(items)) => {
            if items.is_empty() {
                return Some(error(Json::Null, -32600, "empty batch").to_json());
            }
            let r: Vec<Json> = items.iter().filter_map(handle).collect();
            if r.is_empty() {
                None
            } else {
                Some(Json::Arr(r).to_json())
            }
        }
        Ok(v) => handle(&v).map(|r| r.to_json()),
    }
}

fn error(id: Json, code: i64, msg: &str) -> Json {
    obj(vec![
        ("jsonrpc", s("2.0")),
        ("id", id),
        ("error", obj(vec![("code", Json::Num(code as f64)), ("message", s(msg))])),
    ])
}

fn handle(req: &Json) -> Option<Json> {
    let id = req.get("id").cloned();
    let Some(method) = req.get("method").and_then(Json::as_str) else {
        return id.map(|id| error(id, -32600, "invalid request"));
    };
    // Notificaciones (sin id): no se responden.
    let id = id?;
    let empty = Json::Obj(Vec::new());
    let params = req.get("params").unwrap_or(&empty);
    let res = match method {
        "initialize" => Ok(initialize(params)),
        "ping" => Ok(Json::Obj(Vec::new())),
        "tools/list" => Ok(tools_list()),
        "tools/call" => tools_call(params),
        "prompts/list" => Ok(prompts_list()),
        "prompts/get" => prompts_get(params),
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match res {
        Ok(r) => obj(vec![("jsonrpc", s("2.0")), ("id", id), ("result", r)]),
        Err((c, m)) => error(id, c, &m),
    })
}

fn initialize(params: &Json) -> Json {
    let ver = params
        .get("protocolVersion")
        .and_then(Json::as_str)
        .unwrap_or(PROTOCOL_VERSION);
    obj(vec![
        ("protocolVersion", s(ver)),
        (
            "capabilities",
            obj(vec![
                ("tools", obj(vec![("listChanged", Json::Bool(false))])),
                ("prompts", obj(vec![("listChanged", Json::Bool(false))])),
            ]),
        ),
        (
            "serverInfo",
            obj(vec![("name", s("vec-agent")), ("version", s(env!("CARGO_PKG_VERSION")))]),
        ),
        ("instructions", Json::Str(instructions())),
    ])
}

fn prop(ty: &str, desc: &str, default: Option<Json>) -> Json {
    let mut v = vec![("type", s(ty)), ("description", s(desc))];
    if let Some(d) = default {
        v.push(("default", d));
    }
    obj(v)
}

fn tool(name: &str, desc: &str, props: Vec<(&str, Json)>, required: &[&str]) -> Json {
    obj(vec![
        ("name", s(name)),
        ("description", s(desc)),
        (
            "inputSchema",
            obj(vec![
                ("type", s("object")),
                ("properties", obj(props)),
                ("required", Json::Arr(required.iter().map(|r| s(r)).collect())),
            ]),
        ),
    ])
}

const SRC_DESC: &str = "vec-agent DSL source (see server instructions / prompt design_logo for the cheat-sheet).";

fn tools_list() -> Json {
    Json::Obj(vec![(
        "tools".into(),
        Json::Arr(vec![
            tool(
                "check_vec",
                "Fast structural check (sub-millisecond, text only, almost no tokens). Compiles the DSL and runs the 10 geometric/manufacturability lint rules, returning `OK ink=..% opt=dx,dy` or `FAIL <n>e <m>w` plus one dense line per issue with coordinates, metrics (ink_pct, optical_offset, aspect) and microseconds. Use it to iterate the STRUCTURE until it says OK; set ascii=true for a Unicode-Braille thumbnail. It cannot judge beauty: once OK, you MUST call preview_vec and look at the proof sheet.",
                vec![
                    ("source", prop("string", SRC_DESC, None)),
                    ("ascii", prop("boolean", "Append a 40x20 Unicode Braille silhouette thumbnail.", Some(Json::Bool(false)))),
                ],
                &["source"],
            ),
            tool(
                "preview_vec",
                "SEE your design. Returns the lint report, ink/balance metrics and a short visual self-critique checklist, PLUS a PNG image of the 4-panel Logo Proof Sheet: (1) light + construction grid with optical-centroid cross and red error markers, (2) dark mode, (3) 1-bit silhouette, (4) real-size 64/32/16 px micro-scale on light and dark. Always call this before declaring a logo finished, critique what you actually see (silhouette, 16 px legibility, negative space, balance, originality), refine the DSL at least once and preview again.",
                vec![
                    ("source", prop("string", SRC_DESC, None)),
                    ("width", prop("integer", "Proof sheet width in px (height = 3/4). 800 renders micro-scale at true pixel size.", Some(Json::Num(800.0)))),
                    ("show_grid", prop("boolean", "Draw the construction grid, centroid cross and lint markers on panel 1.", Some(Json::Bool(true)))),
                ],
                &["source"],
            ),
            tool(
                "compile_vec",
                "Final export once the design is OK and has been reviewed with preview_vec. Writes the minified deterministic SVG (out_svg), an optional PNG render (out_png) and an optional proof sheet PNG (proof_png). Refuses to export when lint errors remain unless force=true. Without out_svg the SVG is returned inline.",
                vec![
                    ("source", prop("string", SRC_DESC, None)),
                    ("out_svg", prop("string", "Path for the final SVG.", None)),
                    ("out_png", prop("string", "Path for a 1024 px wide PNG render.", None)),
                    ("proof_png", prop("string", "Path for the 4-panel proof sheet PNG.", None)),
                    ("force", prop("boolean", "Export even with lint errors.", Some(Json::Bool(false)))),
                ],
                &["source"],
            ),
        ]),
    )])
}

fn text(t: String) -> Json {
    obj(vec![("type", s("text")), ("text", Json::Str(t))])
}

fn metrics_line(r: &Report, us: u128) -> String {
    format!(
        "metrics ink_pct={:.1} optical_offset={},{} aspect={:.2} shapes={} us={us}",
        r.ink_pct,
        fmt_s(r.opt.x),
        fmt_s(r.opt.y),
        r.aspect,
        r.shapes
    )
}

fn critique(r: &Report) -> String {
    let mut t = String::from(
        "SELF-CRITIQUE — look at the image and answer honestly before compile_vec:\n\
         1. Panel 3 (1-bit): is the silhouette iconic and recognisable with no colour or gradient?\n\
         2. Panel 4 (16 px): do strokes clog, do gaps close, does the core idea still read?\n\
         3. Negative space: do the cut= shapes breathe, and do they survive on dark (panel 2)?\n\
         4. Balance: green cross vs centre, visual weight distribution, consistent stroke rhythm.\n\
         5. Originality/tension: one memorable idea, or generic clip-art? Push proportions (phi) and contrast.\n",
    );
    if r.ink_pct < 12.0 {
        t.push_str("hint: low ink — the mark may vanish at 16 px; consider heavier weights.\n");
    } else if r.ink_pct > 60.0 {
        t.push_str("hint: heavy ink — open up counters / negative space so it does not read as a blob.\n");
    }
    if r.opt.len() > 2.0 {
        t.push_str("hint: optical centroid is off-centre; rebalance or make the asymmetry deliberate.\n");
    }
    t.push_str("Refine the DSL at least once after looking, then preview_vec again.");
    t
}

type ToolOut = Result<(Vec<Json>, bool), (i64, String)>;

fn tools_call(params: &Json) -> Result<Json, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Json::as_str)
        .ok_or((-32602, "missing tool name".to_string()))?;
    let empty = Json::Obj(Vec::new());
    let args = params.get("arguments").unwrap_or(&empty);
    let out: ToolOut = match name {
        "check_vec" => check_vec(args),
        "preview_vec" => preview_vec(args),
        "compile_vec" => compile_vec(args),
        _ => return Err((-32602, format!("unknown tool: {name}"))),
    };
    let (content, is_err) = out?;
    Ok(obj(vec![("content", Json::Arr(content)), ("isError", Json::Bool(is_err))]))
}

fn source(args: &Json) -> Result<&str, (i64, String)> {
    args.get("source")
        .and_then(Json::as_str)
        .ok_or((-32602, "missing required argument 'source'".to_string()))
}

fn dsl_fail(e: crate::DslError) -> ToolOut {
    Ok((vec![text(format!("DSL ERROR {e}"))], true))
}

fn check_vec(args: &Json) -> ToolOut {
    let src = source(args)?;
    let c = match crate::check(src) {
        Ok(c) => c,
        Err(e) => return dsl_fail(e),
    };
    let mut t = format_report(&c.report);
    t.push('\n');
    t.push_str(&metrics_line(&c.report, c.micros));
    if args.get("ascii").and_then(Json::as_bool).unwrap_or(false) {
        t.push('\n');
        t.push_str(&crate::render_braille(&c.scene, 40));
    }
    t.push_str(if c.report.ok() {
        "\nnext: call preview_vec to SEE the proof sheet before calling it done."
    } else {
        "\nnext: fix the E lines (coordinates given as @x,y) and check_vec again."
    });
    Ok((vec![text(t)], false))
}

fn preview_vec(args: &Json) -> ToolOut {
    let src = source(args)?;
    let c = match crate::check(src) {
        Ok(c) => c,
        Err(e) => return dsl_fail(e),
    };
    let width = args.get("width").and_then(Json::as_f64).unwrap_or(800.0).clamp(400.0, 2000.0) as u32;
    let opts = crate::ProofOpts {
        width,
        show_grid: args.get("show_grid").and_then(Json::as_bool).unwrap_or(true),
    };
    let t = format!(
        "{}\n{}\n{}",
        format_report(&c.report),
        metrics_line(&c.report, c.micros),
        critique(&c.report)
    );
    #[cfg(feature = "png")]
    {
        match crate::render_proof_png(&c.scene, &c.report, &opts) {
            Ok(png) => Ok((
                vec![
                    text(t),
                    obj(vec![
                        ("type", s("image")),
                        ("mimeType", s("image/png")),
                        ("data", Json::Str(base64_encode(&png))),
                    ]),
                ],
                false,
            )),
            Err(e) => Ok((vec![text(format!("{t}\nPNG render failed: {e}"))], true)),
        }
    }
    #[cfg(not(feature = "png"))]
    {
        let _ = (base64_encode, opts);
        Ok((
            vec![text(format!(
                "{t}\n(built without the `png` feature: no image; Braille preview instead)\n{}",
                crate::render_braille(&c.scene, 40)
            ))],
            false,
        ))
    }
}

fn compile_vec(args: &Json) -> ToolOut {
    let src = source(args)?;
    let c = match crate::check(src) {
        Ok(c) => c,
        Err(e) => return dsl_fail(e),
    };
    let force = args.get("force").and_then(Json::as_bool).unwrap_or(false);
    let report = format_report(&c.report);
    if !c.report.ok() && !force {
        return Ok((
            vec![text(format!("{report}\nrefusing to export: fix the errors (or pass force=true)."))],
            true,
        ));
    }
    let svg = crate::emit_svg(&c.scene);
    let mut t = report;
    let path = |k: &str| args.get(k).and_then(Json::as_str).filter(|p| !p.is_empty());
    let mut fail = false;
    let write = |p: &str, data: &[u8], t: &mut String, fail: &mut bool| match std::fs::write(p, data) {
        Ok(()) => t.push_str(&format!("\nwrote {p} ({} bytes)", data.len())),
        Err(e) => {
            *fail = true;
            t.push_str(&format!("\nERROR writing {p}: {e}"));
        }
    };
    match path("out_svg") {
        Some(p) => write(p, svg.as_bytes(), &mut t, &mut fail),
        None => {
            t.push('\n');
            t.push_str(&svg);
        }
    }
    for (key, proof) in [("out_png", false), ("proof_png", true)] {
        let Some(p) = path(key) else { continue };
        #[cfg(feature = "png")]
        {
            let png = if proof {
                crate::render_proof_png(&c.scene, &c.report, &crate::ProofOpts::default())
            } else {
                crate::render_png(&svg, 1024)
            };
            match png {
                Ok(png) => write(p, &png, &mut t, &mut fail),
                Err(e) => {
                    fail = true;
                    t.push_str(&format!("\nERROR rendering {p}: {e}"));
                }
            }
        }
        #[cfg(not(feature = "png"))]
        {
            let _ = proof;
            fail = true;
            t.push_str(&format!("\nERROR {p}: built without the `png` feature"));
        }
    }
    Ok((vec![text(t)], fail))
}

fn prompts_list() -> Json {
    Json::Obj(vec![(
        "prompts".into(),
        Json::Arr(vec![obj(vec![
            ("name", s("design_logo")),
            ("description", s("Guided, vision-in-the-loop workflow to design a professional logo, emblem, monogram or icon with vec-agent.")),
            (
                "arguments",
                Json::Arr(vec![
                    obj(vec![("name", s("brief")), ("description", s("What the mark is for: name, values, audience, mood.")), ("required", Json::Bool(true))]),
                    obj(vec![("name", s("style")), ("description", s("Optional style direction (geometric, monoline, heraldic, playful...).")), ("required", Json::Bool(false))]),
                ]),
            ),
        ])]),
    )])
}

fn prompts_get(params: &Json) -> Result<Json, (i64, String)> {
    let name = params.get("name").and_then(Json::as_str).unwrap_or("");
    if name != "design_logo" {
        return Err((-32602, format!("unknown prompt: {name}")));
    }
    let args = params.get("arguments");
    let brief = args.and_then(|a| a.get("brief")).and_then(Json::as_str).unwrap_or("(no brief given)");
    let style = args.and_then(|a| a.get("style")).and_then(Json::as_str).unwrap_or("your call — justify it");
    let body = format!(
        "Design a professional, original mark with the vec-agent tools.\n\nBRIEF: {brief}\nSTYLE: {style}\n\n{WORKFLOW}\n\n\
         Quality bar: a single strong idea, a silhouette that works in 1-bit and at 16 px, deliberate negative space \
         (cut=), consistent stroke weights (>= min_s) and gaps (>= min_g), proportions derived from variables \
         (phi, px/py) instead of magic numbers. Avoid generic clip-art.\n\nStart by writing 2-3 sentences on the concept, \
         then the DSL.\n\n{CHEATSHEET}"
    );
    Ok(obj(vec![
        ("description", s("vec-agent logo design workflow")),
        (
            "messages",
            Json::Arr(vec![obj(vec![("role", s("user")), ("content", text(body))])]),
        ),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(line: &str) -> Json {
        Json::parse(&handle_line(line).expect("response")).unwrap()
    }

    #[test]
    fn initialize_and_lists() {
        let r = call(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#);
        let res = r.get("result").unwrap();
        assert_eq!(res.get("protocolVersion").unwrap().as_str(), Some("2025-03-26"));
        assert!(res.get("instructions").unwrap().as_str().unwrap().contains("ALWAYS call preview_vec"));
        assert!(handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        let r = call(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let tools = r.get("result").unwrap().get("tools").unwrap().as_arr().unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t.get("name").unwrap().as_str().unwrap()).collect();
        assert_eq!(names, ["check_vec", "preview_vec", "compile_vec"]);
        let r = call(r#"{"jsonrpc":"2.0","id":3,"method":"prompts/list"}"#);
        assert!(r.to_json().contains("design_logo"));
        let r = call(r#"{"jsonrpc":"2.0","id":4,"method":"prompts/get","params":{"name":"design_logo","arguments":{"brief":"owl cafe"}}}"#);
        assert!(r.to_json().contains("owl cafe"));
    }

    #[test]
    fn errors() {
        let r = call("{nope");
        assert_eq!(r.get("error").unwrap().get("code").unwrap().as_f64(), Some(-32700.0));
        let r = call(r#"{"jsonrpc":"2.0","id":5,"method":"nope"}"#);
        assert_eq!(r.get("error").unwrap().get("code").unwrap().as_f64(), Some(-32601.0));
        let r = call(r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"check_vec","arguments":{"source":"vb 10 10\nc a 5 5 zz"}}}"#);
        let res = r.get("result").unwrap();
        assert_eq!(res.get("isError").unwrap().as_bool(), Some(true));
        assert!(res.to_json().contains("DSL ERROR 2:9"));
        let r = call(r#"[{"jsonrpc":"2.0","id":7,"method":"ping"},{"jsonrpc":"2.0","method":"x"}]"#);
        assert_eq!(r.as_arr().unwrap().len(), 1);
    }

    #[test]
    fn check_vec_reports() {
        let r = call(r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"check_vec","arguments":{"source":"vb 100 100\nc a 50 50 30","ascii":true}}}"#);
        let t = r.get("result").unwrap().get("content").unwrap().as_arr().unwrap()[0].get("text").unwrap().as_str().unwrap().to_string();
        assert!(t.starts_with("OK ink="), "{t}");
        assert!(t.contains("optical_offset=") && t.contains("us="));
        assert!(t.contains('\u{28FF}'));
    }

    #[test]
    fn preview_returns_image() {
        let r = call(r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"preview_vec","arguments":{"source":"vb 100 100\nc a 50 50 30\nc h 50 50 10 cut=a"}}}"#);
        let content = r.get("result").unwrap().get("content").unwrap().as_arr().unwrap();
        assert_eq!(content[0].get("type").unwrap().as_str(), Some("text"));
        assert!(content[0].get("text").unwrap().as_str().unwrap().contains("SELF-CRITIQUE"));
        #[cfg(feature = "png")]
        {
            assert_eq!(content.len(), 2);
            assert_eq!(content[1].get("type").unwrap().as_str(), Some("image"));
            assert_eq!(content[1].get("mimeType").unwrap().as_str(), Some("image/png"));
            let png = crate::json::base64_decode(content[1].get("data").unwrap().as_str().unwrap()).unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        }
    }

    #[test]
    fn compile_refuses_errors() {
        let r = call(r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"compile_vec","arguments":{"source":"vb 10 10\nc a 9 5 4"}}}"#);
        assert_eq!(r.get("result").unwrap().get("isError").unwrap().as_bool(), Some(true));
        let r = call(r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"compile_vec","arguments":{"source":"vb 10 10\nc a 5 5 4"}}}"#);
        let res = r.get("result").unwrap();
        assert_eq!(res.get("isError").unwrap().as_bool(), Some(false));
        assert!(res.to_json().contains("<svg"));
    }
}
