# vec-agent

Motor vectorial SVG paramétrico, linter geométrico de fabricabilidad y estudio visual en
Rust puro, pensado para que **agentes de IA** diseñen logos, emblemas, monogramas e iconos
de nivel profesional:

- **Rápido:** parse + geometría + lint + SVG en ~0,34 ms (mediana) para 120 figuras.
- **Barato en tokens:** un micro-DSL de una directiva por línea, con expresiones (`w/2`,
  `R/phi`, `px(cx,r,45)`), en lugar de JSON o SVG a mano.
- **Con visión real:** un *Logo Proof Sheet* de 4 paneles (claro + retícula, oscuro, silueta
  1-bit, micro-escala 64/32/16 px) que el agente recibe como imagen vía MCP, para iterar sobre
  la estética y no solo sobre las matemáticas.

![Proof Sheet de tests/fixtures/emblem.vec](tests/fixtures/emblem_proof.png)

## Instalación

Requiere Rust estable (edición 2021).

```bash
cargo build --release
```

El binario queda en `target/release/vec-agent`. La feature `png` (activa por defecto) añade
`resvg`, 100 % Rust, para rasterizar a PNG. Sin ella se obtiene un micro-core **sin ninguna
dependencia** (sin PNG; el resto funciona igual, incluido el Braille):

```bash
cargo build --release --no-default-features
```

## Inicio rápido

`insignia.vec`:

```
# Insignia mínima: disco con anillo tallado y estrella
vb 100 100
let cx=w/2
let cy=h/2
let R=44
c disc cx cy R f=#1d2b53
c ring cx cy R/phi s=#000 sw=2 f=none cut=disc
star mark cx cy R/phi-5 (R/phi-5)/3 5 f=#f4b84a
```

```bash
vec-agent insignia.vec --ascii --proof proof.png --out insignia.svg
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

| Opción | Efecto |
|---|---|
| `-` como entrada | Lee el DSL de stdin. |
| `--out F` | SVG final minificado (`-` = stdout; el estado pasa a stderr). |
| `--png F` | PNG de 1024 px de ancho (requiere la feature `png`). |
| `--proof F` / `--proof-svg F` | Logo Proof Sheet en PNG / SVG. |
| `--ascii` | Miniatura Unicode Braille de 40×20 caracteres (80×80 subpíxeles). |
| `--json` | Informe en JSON (`ok`, `errors`, `warnings`, `ink_pct`, `optical_offset`, `aspect`, `shapes`, `us`, `issues`). |
| `--force` | Exporta `--out`/`--png` aunque haya errores de lint. |
| `--bench F` | 1.000 iteraciones en memoria; imprime mediana y p99 en µs. |

La salida por defecto es una sola línea (`OK ink=28.4% opt=+0.0,-0.2`, con `Nw` si hay
warnings) o `FAIL <n>e <m>w` seguido de una línea densa por issue:

```
E min-gap near1|near2 gap=1<2 @75.0,100.0
W unintended-overlap box|hit edges cross @145.0,160.0
```

**Códigos de salida:** `0` OK (warnings permitidos), `1` errores de lint, `2` error de
uso, parse o E/S (`archivo:linea:col: mensaje`). Con errores de lint no se escriben `--out`
ni `--png` salvo con `--force`; `--proof` y `--ascii` se generan siempre porque son
diagnóstico.

## El micro-DSL

Una directiva por línea; `#` al inicio de línea o seguido de espacio es un comentario; las
líneas vacías se ignoran. Todo número admite una expresión **sin espacios** (los espacios
solo se permiten dentro de paréntesis: `px(cx, r, 45)`).

### Expresiones

`+ - * / ^ ( )`, menos unario, `^` asociativo a la derecha (`-2^2 = -4`). Dividir por cero
es un error.

| Nombre | Significado |
|---|---|
| `w`, `h` | Tamaño del viewBox (definidos por `vb`). |
| `pi`, `tau`, `phi` | π, 2π, proporción áurea. |
| `sin cos tan` | En **radianes**. |
| `sqrt abs min max` | `min`/`max` aceptan uno o más argumentos. |
| `rad(deg)`, `deg(rad)` | Conversión de ángulos. |
| `px(cx,r,deg)`, `py(cy,r,deg)` | Coordenadas polares: `cx+r·cos`, `cy+r·sin` (grados). |

**Convenciones:** `y` hacia abajo; 0° = +X; los ángulos positivos giran en sentido
**horario**.

### Escena, variables y recursos

| Directiva | Descripción |
|---|---|
| `vb <w> <h>` | ViewBox, obligatorio antes de cualquier figura. Define `w` y `h`. |
| `let <name>=<expr>` | Variable inmutable (no puede redefinirse ni usar nombres reservados). |
| `grad <id> lin <x1> <y1> <x2> <y2> <#c@pos> <#c@pos> […]` | Gradiente lineal → `f=url(#id)` o `s=url(#id)`. |
| `grad <id> rad <cx> <cy> <r> <#c@pos> <#c@pos> […]` | Gradiente radial. |
| `rule [min_s=] [min_g=] [sym_x] [sym_y] [opt_bal=] [ink_min=] [ink_max=] [prec=]` | Reglas del linter. Por defecto `min_s=1`, `min_g=1`, `prec=2`. |

Los gradientes usan coordenadas del viewBox (`gradientUnits="userSpaceOnUse"`), también en
las copias rotadas o reflejadas.

### Primitivas

| Directiva | Figura |
|---|---|
| `c <id> <cx> <cy> <r>` | Círculo. |
| `e <id> <cx> <cy> <rx> <ry>` | Elipse. |
| `r <id> <x> <y> <w> <h> [rx=]` | Rectángulo, opcionalmente con esquinas redondeadas. |
| `l <id> <x1> <y1> <x2> <y2>` | Segmento. |
| `p <id> <x,y> <x,y> … [open] [fillet=r \| chamfer=d]` | Polígono (o polilínea con `open`). |
| `reg <id> <cx> <cy> <r> <n> [rot=] [fillet= \| chamfer=]` | Polígono regular; con `rot=0` el primer vértice apunta arriba. |
| `star <id> <cx> <cy> <r_out> <r_in> <n> [rot=] [fillet=]` | Estrella de `n` puntas. |
| `a <id> <cx> <cy> <r> <a0> <a1>` | Arco circular en grados, de `a0` a `a1`. |
| `q <id> <x0,y0> <cx,cy> <x1,y1>` | Bézier cuadrática. |
| `b <id> <x0,y0> <c1x,c1y> <c2x,c2y> <x1,y1>` | Bézier cúbica. |

`fillet` genera arcos tangentes reales y `chamfer` biseles rectos. Un valor demasiado
grande para la arista se marca como `degenerate`.

**Estilo por defecto:** las figuras cerradas se rellenan de negro; si solo se indica `s=`,
quedan sin relleno. Las abiertas (`l`, `a`, `q`, `b`, `p … open`) usan trazo negro `sw=1`.

### Flags

| Flag | Efecto |
|---|---|
| `f=#hex\|url(#g)\|none` | Relleno (`#rgb` o `#rrggbb`). |
| `s=…`, `sw=<f>` | Trazo y grosor. |
| `cap=b\|r\|s`, `join=m\|r\|b` | Remate y unión del trazo. |
| `dash=<a>,<b>`, `op=<0..1>` | Discontinuo y opacidad. |
| `rot=<deg>` o `rot=<deg>@<px>,<py>` | Rotación (por defecto alrededor del centro de la figura). |
| `mx`, `my`, `mxy` | Copias espejo `<id>_mx` (en `x=w/2`), `<id>_my` (en `y=h/2`) y, con `mxy`, también `<id>_mxy`. |
| `rad=<n>` o `rad=<n>@<px>,<py>` | Array radial: copias `<id>_r1 … <id>_r(n-1)` cada `360/n` grados (por defecto alrededor del centro del viewBox). |
| `cut=<id>\|all` | **Espacio negativo**: la figura se convierte en una máscara sustractiva sobre `<id>` (y sus copias) o sobre todas las figuras anteriores. |
| `allow=<id>,…` | Solapamiento intencionado. `allow=<propio id>` permite que las copias de una figura se solapen entre sí. |

`cut=` se emite como `<mask>` real, así que los huecos funcionan igual sobre fondo claro y
oscuro.

## Linter: 10 reglas

| Regla | Sev. | Dispara cuando… |
|---|---|---|
| `degenerate` | E | Radio, longitud o área ≤ 0, `n < 3`, polígono auto-intersectante, `fillet`/`chamfer` excesivo, NaN/Inf. |
| `out-of-bounds` | E | La caja efectiva (con `sw/2`) sale de `[0,w]×[0,h]`; indica borde y exceso. |
| `thin-stroke` | E | Trazo visible con `sw < min_s`. |
| `min-gap` | E | `0 < gap < min_g` entre superficies (descontando `sw/2`), incluidas las paredes que deja un `cut=`; da la coordenada `@x,y`. |
| `unintended-overlap` | W | Los bordes se cruzan o los trazos se tocan, sin `allow=` ni `cut=`. |
| `unclosed-fill` | W | Relleno visible en una figura abierta. |
| `broken-sym-x` / `broken-sym-y` | E | Con `sym_x`/`sym_y`, falta el espejo en `x=w/2` / `y=h/2` (tolerancia 0,05). |
| `duplicate-shape` | W | Dos ids con geometría prácticamente idéntica (tolerancia 0,05). |
| `optical-imbalance` | W | Con `opt_bal=<tol>`, el centroide se aleja más de `tol` del centro; o `ink_pct` fuera de `[ink_min, ink_max]`. |

Una figura contenida en un anillo de solo trazo es contención limpia, no un cruce. Dentro de
una figura rellena, el gap medido es el ancho de la lámina visible (*sliver*).

**Métricas:**
- `ink_pct`: % del viewBox con tinta visible, respetando los `cut=`.
- `optical_offset`: desplazamiento del centroide de la tinta respecto al centro, en
  unidades del viewBox.
- `aspect`: ancho/alto de la caja realmente ocupada.

## Logo Proof Sheet

SVG de 800×600 (escalable) rasterizado con `resvg`. Las etiquetas usan una fuente de trazos
propia, sin fuentes del sistema.

1. **Light + Grid:** fondo blanco con ejes, tercios, círculo inscrito y círculo `r/phi`. Una
   cruz verde marca el centroide óptico; las cajas y cotas rojas, los issues del linter.
2. **Dark Mode:** fondo `#0F0F12`, para ver si colores y cortes sobreviven.
3. **1-bit Silhouette:** todo en `#111111` sobre blanco, respetando `cut=`.
4. **Micro-Scale:** 64, 32 y 16 px reales (con ancho 800), sobre claro y sobre oscuro.

## Servidor MCP

`vec-agent mcp` habla JSON-RPC 2.0 por stdio (un mensaje por línea). Implementa
`initialize` (con `instructions` que guían el flujo creativo), `ping`, `tools/list`,
`tools/call`, `prompts/list` y `prompts/get`.

Para Claude Code:

```bash
claude mcp add vec-agent -- /ruta/absoluta/vec-agent mcp
```

Para clientes con configuración JSON (por ejemplo, Claude Desktop):

```json
{ "mcpServers": { "vec-agent": { "command": "/ruta/absoluta/vec-agent", "args": ["mcp"] } } }
```

| Tool | Argumentos | Devuelve |
|---|---|---|
| `check_vec` | `source`, `ascii=false` | Lint compacto, métricas, µs y Braille opcional. Barato, para iterar la estructura. |
| `preview_vec` | `source`, `width=800`, `show_grid=true` | Texto (lint, métricas y checklist de auto-crítica) **+ imagen `image/png`** del Proof Sheet. |
| `compile_vec` | `source`, `out_svg`, `out_png`, `proof_png`, `force=false` | Escribe los archivos; se niega si hay errores salvo con `force`. Sin `out_svg` devuelve el SVG en línea. |

El prompt `design_logo` (argumentos `brief` y `style`) fija el flujo de trabajo:

1. Idea y proporciones con variables (`let`, `phi`, `px`/`py`), usando `fillet`/`chamfer`
   y `cut=`.
2. `check_vec` hasta obtener `OK`.
3. `preview_vec` **siempre** antes de dar un logo por bueno.
4. Criticar los 4 paneles: silueta, legibilidad a 16 px, espacio negativo, equilibrio y
   originalidad.
5. Refinar al menos una vez, volver a `preview_vec` y solo entonces `compile_vec`.

## Rendimiento y determinismo

Medido con `vec-agent --bench tests/fixtures/stress.vec` (120 figuras, build release) en el
entorno de desarrollo:

| Binario | Mediana | p99 | Tamaño |
|---|---|---|---|
| con `png` | ~340 µs | ~450 µs | ~1,7 MiB |
| micro-core (`--no-default-features`) | ~335 µs | ~430 µs | ~610 KiB |

Las cifras varían según la máquina. El SVG y el Proof Sheet son deterministas **byte a
byte**: números con `prec` decimales, sin ceros sobrantes (`.5`, nunca `-0`), sin atributos
`transform` (la geometría se hornea) y sin `HashMap` en rutas que afecten a la salida.

## Arquitectura

```
src/lib.rs      API pública: compile, lint, check, emit_svg, emit_proof_svg, render_png, render_braille
src/main.rs     CLI (parser de argumentos propio)
src/expr.rs     Evaluador de expresiones de una pasada
src/dsl.rs      Parser del DSL con errores linea:col
src/geom.rs     Modelo de escena, teselación adaptativa (TOL 1e-3), fillet/chamfer, distancias,
                winding number, sweep-and-prune, cobertura de tinta y métricas
src/lint.rs     Las 10 reglas y el formato de informe
src/svg.rs      Emisor SVG, Proof Sheet, fuente vectorial y PNG (resvg)
src/braille.rs  Previsualización Unicode Braille
src/json.rs     JSON RFC 8259 + Base64
src/mcp.rs      Servidor MCP
tests/          Integración (fixtures, CLI, MCP por stdio) y fixtures:
                broken.vec, emblem.vec (+ emblem_proof.png), stress.vec
```

Las invariantes de arquitectura, rendimiento y calidad visual están en
[`CLAUDE.md`](CLAUDE.md).

## Desarrollo

```bash
cargo test
cargo test --no-default-features
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
cargo build --release
./target/release/vec-agent --bench tests/fixtures/stress.vec
```
