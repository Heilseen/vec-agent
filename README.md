# vec-agent

A parametric SVG vector engine, geometric manufacturability linter and visual proof studio
in pure Rust, built so **AI agents** can design professional-grade logos, emblems, monograms
and icons:

- **Fast:** parse + geometry + lint + SVG in ~0.34 ms (median) for 120 shapes.
- **Token-cheap:** a one-directive-per-line micro-DSL with expressions (`w/2`, `R/phi`,
  `px(cx,r,45)`) instead of hand-written JSON or SVG.
- **Real vision:** a 4-panel *Logo Proof Sheet* (light + grid, dark, 1-bit silhouette,
  64/32/16 px micro-scale) that the agent receives as an image over MCP, so it iterates on
  aesthetics, not just on the maths.

![Proof Sheet for tests/fixtures/emblem.vec](tests/fixtures/emblem_proof.png)

## Installation

Requires stable Rust (2021 edition).

```bash
cargo build --release
```

The binary is written to `target/release/vec-agent`. The `png` feature (on by default) adds
`resvg`, which is 100% Rust, to rasterize to PNG. Without it you get a micro-core with **zero
dependencies** (no PNG; everything else works the same, Braille included):

```bash
cargo build --release --no-default-features
```

## Quick start

`badge.vec`:

```
# Minimal badge: disc with a carved ring and a star
vb 100 100
let cx=w/2
let cy=h/2
let R=44
c disc cx cy R f=#1d2b53
c ring cx cy R/phi s=#000 sw=2 f=none cut=disc
star mark cx cy R/phi-5 (R/phi-5)/3 5 f=#f4b84a
```

```bash
vec-agent badge.vec --ascii --proof proof.png --out badge.svg
```

```
OK ink=57.4% opt=+0.0,+0.0
⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⣀⣠⣤⣴⣶⣶⣶⣶⣶⣶⣦⣤⣄⡀⠀⠀⠀ …
```

## CLI

```
vec-agent <INPUT.vec | -> [--out out.svg | -] [--png out.png] [--proof proof.png]
          [--proof-svg proof.svg] [--ascii] [--json] [--force]
vec-agent --bench <INPUT.vec>
vec-agent mcp
```

| Option | Effect |
|---|---|
| `-` as input | Read the DSL from stdin. |
| `--out F` | Final minified SVG (`-` = stdout; the status line then goes to stderr). |
| `--png F` | 1024 px wide PNG (requires the `png` feature). |
| `--proof F` / `--proof-svg F` | Logo Proof Sheet as PNG / SVG. |
| `--ascii` | 40×20-character Unicode Braille thumbnail (80×80 sub-pixels). |
| `--json` | JSON report (`ok`, `errors`, `warnings`, `ink_pct`, `optical_offset`, `aspect`, `shapes`, `us`, `issues`). |
| `--force` | Write `--out`/`--png` even when lint errors remain. |
| `--bench F` | 1,000 in-memory iterations; prints median and p99 in µs. |

The default output is a single line (`OK ink=28.4% opt=+0.0,-0.2`, plus `Nw` when there are
warnings) or `FAIL <n>e <m>w` followed by one dense line per issue:

```
E min-gap near1|near2 gap=1<2 @75.0,100.0
W unintended-overlap box|hit edges cross @145.0,160.0
```

**Exit codes:** `0` OK (warnings allowed), `1` lint errors, `2` usage, parse or I/O error
(`file:line:col: message`). With lint errors, `--out` and `--png` are not written unless
`--force` is given; `--proof` and `--ascii` are always produced because they are
diagnostics.

## The micro-DSL

One directive per line. `#` at the start of a line, or followed by a space, starts a
comment; blank lines are ignored. Every number accepts an expression **without spaces**
(spaces are allowed only inside parentheses: `px(cx, r, 45)`).

### Expressions

`+ - * / ^ ( )`, unary minus, `^` is right-associative (`-2^2 = -4`). Division by zero is
an error.

| Name | Meaning |
|---|---|
| `w`, `h` | ViewBox size (set by `vb`). |
| `pi`, `tau`, `phi` | π, 2π, the golden ratio. |
| `sin cos tan` | In **radians**. |
| `sqrt abs min max` | `min`/`max` take one or more arguments. |
| `rad(deg)`, `deg(rad)` | Angle conversion. |
| `px(cx,r,deg)`, `py(cy,r,deg)` | Polar coordinates: `cx+r·cos`, `cy+r·sin` (degrees). |

**Conventions:** `y` points down; 0° = +X; positive angles turn **clockwise**.

### Scene, variables and resources

| Directive | Description |
|---|---|
| `vb <w> <h>` | ViewBox; required before any shape. Defines `w` and `h`. |
| `let <name>=<expr>` | Immutable variable (cannot be redefined or use reserved names). |
| `grad <id> lin <x1> <y1> <x2> <y2> <#c@pos> <#c@pos> […]` | Linear gradient → `f=url(#id)` or `s=url(#id)`. |
| `grad <id> rad <cx> <cy> <r> <#c@pos> <#c@pos> […]` | Radial gradient. |
| `rule [min_s=] [min_g=] [sym_x] [sym_y] [opt_bal=] [ink_min=] [ink_max=] [prec=]` | Linter rules. Defaults: `min_s=1`, `min_g=1`, `prec=2`. |

Gradients use viewBox coordinates (`gradientUnits="userSpaceOnUse"`), including on rotated
or mirrored copies.

### Primitives

| Directive | Shape |
|---|---|
| `c <id> <cx> <cy> <r>` | Circle. |
| `e <id> <cx> <cy> <rx> <ry>` | Ellipse. |
| `r <id> <x> <y> <w> <h> [rx=]` | Rectangle, optionally with rounded corners. |
| `l <id> <x1> <y1> <x2> <y2>` | Line segment. |
| `p <id> <x,y> <x,y> … [open] [fillet=r \| chamfer=d]` | Polygon (or polyline with `open`). |
| `reg <id> <cx> <cy> <r> <n> [rot=] [fillet= \| chamfer=]` | Regular polygon; with `rot=0` the first vertex points up. |
| `star <id> <cx> <cy> <r_out> <r_in> <n> [rot=] [fillet=]` | `n`-pointed star. |
| `a <id> <cx> <cy> <r> <a0> <a1>` | Circular arc in degrees, from `a0` to `a1`. |
| `q <id> <x0,y0> <cx,cy> <x1,y1>` | Quadratic Bézier. |
| `b <id> <x0,y0> <c1x,c1y> <c2x,c2y> <x1,y1>` | Cubic Bézier. |

`fillet` produces true tangent arcs and `chamfer` straight bevels. A value too large for the
edge is reported as `degenerate`.

**Default style:** closed shapes are filled black; if only `s=` is given they are left
unfilled. Open shapes (`l`, `a`, `q`, `b`, `p … open`) get a black stroke with `sw=1`.

### Flags

| Flag | Effect |
|---|---|
| `f=#hex\|url(#g)\|none` | Fill (`#rgb` or `#rrggbb`). |
| `s=…`, `sw=<f>` | Stroke and stroke width. |
| `cap=b\|r\|s`, `join=m\|r\|b` | Stroke cap and join. |
| `dash=<a>,<b>`, `op=<0..1>` | Dash pattern and opacity. |
| `rot=<deg>` or `rot=<deg>@<px>,<py>` | Rotation (around the shape's own centre by default). |
| `mx`, `my`, `mxy` | Mirror copies `<id>_mx` (across `x=w/2`), `<id>_my` (across `y=h/2`) and, with `mxy`, also `<id>_mxy`. |
| `rad=<n>` or `rad=<n>@<px>,<py>` | Radial array: copies `<id>_r1 … <id>_r(n-1)` every `360/n` degrees (around the viewBox centre by default). |
| `cut=<id>\|all` | **Negative space**: the shape becomes a subtractive mask on `<id>` (and its copies) or on every earlier shape. |
| `allow=<id>,…` | Intended overlap. `allow=<own id>` lets a shape's copies overlap each other. |

`cut=` is emitted as a real `<mask>`, so the holes behave the same on light and dark
backgrounds.

## Linter: 10 rules

| Rule | Sev. | Fires when… |
|---|---|---|
| `degenerate` | E | Radius, length or area ≤ 0, `n < 3`, self-intersecting polygon, excessive `fillet`/`chamfer`, NaN/Inf. |
| `out-of-bounds` | E | The effective box (including `sw/2`) leaves `[0,w]×[0,h]`; reports the edge and the excess. |
| `thin-stroke` | E | Visible stroke with `sw < min_s`. |
| `min-gap` | E | `0 < gap < min_g` between surfaces (after subtracting `sw/2`), including walls left by a `cut=`; reports the `@x,y` coordinate. |
| `unintended-overlap` | W | Edges cross or strokes touch, without `allow=` or `cut=`. |
| `unclosed-fill` | W | Visible fill on an open shape. |
| `broken-sym-x` / `broken-sym-y` | E | With `sym_x`/`sym_y`, a shape has no mirror across `x=w/2` / `y=h/2` (tolerance 0.05). |
| `duplicate-shape` | W | Two ids with practically identical geometry (tolerance 0.05). |
| `optical-imbalance` | W | With `opt_bal=<tol>`, the centroid is more than `tol` from the centre; or `ink_pct` is outside `[ink_min, ink_max]`. |

A shape inside a stroke-only ring counts as clean containment, not a crossing. Inside a
filled shape, the measured gap is the width of the visible sliver.

**Metrics:**
- `ink_pct`: % of the viewBox covered by visible ink, with `cut=` holes subtracted.
- `optical_offset`: offset of the ink centroid from the centre, in viewBox units.
- `aspect`: width/height of the box the ink actually occupies.

## Logo Proof Sheet

An 800×600 SVG (scalable) rasterized with `resvg`. Labels use a built-in stroke font, with no
system fonts.

1. **Light + Grid:** white background with axes, thirds, the inscribed circle and an `r/phi`
   circle. A green cross marks the optical centroid; red boxes and dimension lines mark lint
   issues.
2. **Dark Mode:** `#0F0F12` background, to check that colours and cuts survive.
3. **1-bit Silhouette:** everything in `#111111` on white, with `cut=` respected.
4. **Micro-Scale:** 64, 32 and 16 real pixels (at width 800), on light and on dark.

## Claude Code plugin

This repository is also a Claude Code plugin marketplace. Install the binary first, so
`vec-agent` is on your `PATH`:

```bash
cargo install --git https://github.com/Heilseen/vec-agent
```

Then add the plugin, which registers the MCP server:

```
/plugin install vec-agent --marketplace Heilseen/vec-agent
```

Or, from a shell:

```bash
claude plugin marketplace add Heilseen/vec-agent
```

```bash
claude plugin install vec-agent@heilseen
```

## MCP server

`vec-agent mcp` speaks JSON-RPC 2.0 over stdio (one message per line). It implements
`initialize` (with `instructions` that guide the creative loop), `ping`, `tools/list`,
`tools/call`, `prompts/list` and `prompts/get`.

For Claude Code:

```bash
claude mcp add vec-agent -- /absolute/path/to/vec-agent mcp
```

For clients configured with JSON (for example Claude Desktop):

```json
{ "mcpServers": { "vec-agent": { "command": "/absolute/path/to/vec-agent", "args": ["mcp"] } } }
```

| Tool | Arguments | Returns |
|---|---|---|
| `check_vec` | `source`, `ascii=false` | Compact lint, metrics, µs and an optional Braille thumbnail. Cheap, for iterating on structure. |
| `preview_vec` | `source`, `width=800`, `show_grid=true` | Text (lint, metrics and a self-critique checklist) **plus an `image/png`** of the Proof Sheet. |
| `compile_vec` | `source`, `out_svg`, `out_png`, `proof_png`, `force=false` | Writes the files; refuses when errors remain unless `force` is set. Without `out_svg` it returns the SVG inline. |

The `design_logo` prompt (arguments `brief` and `style`) sets the workflow:

1. Idea and proportions as variables (`let`, `phi`, `px`/`py`), using `fillet`/`chamfer`
   and `cut=`.
2. `check_vec` until it reports `OK`.
3. **Always** `preview_vec` before calling a logo done.
4. Critique the 4 panels: silhouette, legibility at 16 px, negative space, balance and
   originality.
5. Refine at least once, `preview_vec` again, and only then `compile_vec`.

## Performance and determinism

Measured with `vec-agent --bench tests/fixtures/stress.vec` (120 shapes, release build) in
the development environment:

| Binary | Median | p99 | Size |
|---|---|---|---|
| with `png` | ~340 µs | ~450 µs | ~1.7 MiB |
| micro-core (`--no-default-features`) | ~335 µs | ~430 µs | ~610 KiB |

Figures vary by machine. The SVG and the Proof Sheet are deterministic **byte for byte**:
numbers use `prec` decimals with no trailing zeros (`.5`, never `-0`), there are no
`transform` attributes (geometry is baked in), and no `HashMap` is used on any path that
affects output.

## Architecture

```
src/lib.rs      Public API: compile, lint, check, emit_svg, emit_proof_svg, render_png, render_braille
src/main.rs     CLI (hand-written argument parser)
src/expr.rs     Single-pass expression evaluator
src/dsl.rs      DSL parser with line:col errors
src/geom.rs     Scene model, adaptive tessellation (TOL 1e-3), fillet/chamfer, distances,
                winding number, sweep-and-prune, ink coverage and metrics
src/lint.rs     The 10 rules and the report format
src/svg.rs      SVG emitter, Proof Sheet, stroke font and PNG (resvg)
src/braille.rs  Unicode Braille preview
src/json.rs     RFC 8259 JSON + Base64
src/mcp.rs      MCP server
tests/          Integration tests (fixtures, CLI, MCP over stdio) and fixtures:
                broken.vec, emblem.vec (+ emblem_proof.png), stress.vec
```

The architecture, performance and visual-quality invariants are in [`CLAUDE.md`](CLAUDE.md).

## Development

```bash
cargo test
cargo test --no-default-features
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
cargo build --release
./target/release/vec-agent --bench tests/fixtures/stress.vec
```

## License

[MIT](LICENSE)
