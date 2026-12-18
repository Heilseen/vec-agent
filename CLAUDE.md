# CLAUDE.md — invariantes de `vec-agent`

`vec-agent` es un motor vectorial SVG paramétrico + linter geométrico de fabricabilidad +
estudio visual (Proof Sheet / Braille) en Rust puro, pensado para que agentes de IA diseñen
logos, emblemas, monogramas e iconos profesionales con coste mínimo de tokens.

Estas reglas son **invariantes**: cualquier cambio que rompa una de ellas es un bug.

## 1. Lenguaje, seguridad y calidad de código

- Rust 2021. `#![forbid(unsafe_code)]` en `lib.rs` y `main.rs`.
- Cero warnings: `cargo clippy --all-targets -- -D warnings` y también con `--no-default-features`.
- Sin `unwrap()`/`expect()` sobre entrada del usuario: todo error de usuario es un `Result`
  con mensaje accionable (`linea:col: mensaje` en el DSL).
- Sin pánicos por entrada hostil: NaN/Inf, radios negativos, `n` enormes, JSON malformado,
  fillets imposibles → error o issue `degenerate`, nunca `panic!`.

## 2. Dependencias

- **Core con 0 dependencias**: CLI, `expr`, `dsl`, `geom`, `lint`, `svg` (emisión), `braille`,
  `json` (RFC 8259 + Base64) y `mcp` (JSON-RPC 2.0 sobre stdio) usan solo `std`.
  Prohibido: `clap`, `serde`, `regex`, `tokio`, `anyhow`, bindings C, etc.
- La única dependencia permitida es `resvg` (Rust puro, `default-features = false`, sin texto
  ni fuentes del sistema) detrás de la feature `png`, activa por defecto.
- `cargo build --no-default-features` debe producir el binario micro-core sin dependencias y
  `cargo test --no-default-features` debe pasar. Todo código que use `resvg` va bajo
  `#[cfg(feature = "png")]`.

## 3. Rendimiento

- Objetivo: parse + geometría + lint + emisión SVG **< 1 ms** (mediana) en escenas de ~120
  figuras (`tests/fixtures/stress.vec`, medido con `--bench`, build release).
- Memoria plana: `Vec` contiguos; nada de `Box<dyn Shape>`. Las figuras son un `enum` en un
  `Vec<Shape>`; segmentos de path, contornos teselados y cajas de chunks viven en *pools*
  (`Scene::segs`, `Scene::pts`, `Scene::chunks`) referenciados por rangos `u32`.
- Las copias generadas (`rad`, `mx`, `my`, `mxy`) comparten geometría local y solo cambian
  la matriz afín.
- Broad-phase *sweep-and-prune* en X antes de cualquier par O(n²); dentro del par, poda por
  chunks de 8 segmentos con AABB.
- Buffers `String` preasignados; el formateo numérico reutiliza un buffer temporal.

## 4. Determinismo

- Misma entrada ⇒ misma salida **byte a byte** (SVG, Proof Sheet, JSON, Braille, informes).
- Nada de `HashMap`/`HashSet` en rutas que afecten a la salida: usar `BTreeMap` o índices
  ordenados. Pares de broad-phase ordenados. Orden de issues = orden de reglas, luego orden
  de declaración.
- Números formateados con `prec` decimales (por defecto 2), sin ceros sobrantes, `-0` → `0`,
  `0.5` → `.5`. NaN/Inf nunca llegan al SVG (se emiten como `0` y el lint marca `degenerate`).

## 5. Geometría (convenciones)

- Coordenadas SVG: `y` hacia abajo. Ángulos en grados, 0° = +X, positivo = **horario**.
  `px(cx,r,deg)=cx+r·cos(deg)`, `py(cy,r,deg)=cy+r·sin(deg)`. `sin/cos/tan` usan radianes.
- `reg`/`star`: con `rot=0` el primer vértice apunta hacia arriba.
- Teselación adaptativa con tolerancia absoluta `TOL = 1e-3` unidades del viewBox (arcos por
  sagita, Bézier por De Casteljau con cota de planitud).
- `effective_gap(a,b)` = distancia mínima entre contornos − `sw_a/2` − `sw_b/2` (solo si el
  trazo es visible). Cruce de contornos ⇒ gap 0 (`cross`). Dentro de una figura rellena el
  gap medido es el ancho de la "lámina" (*sliver*) que queda visible.
- Transformaciones solo rígidas (rotación/reflexión), por lo que `sw` no cambia con la matriz.
- El SVG emitido **no usa atributos `transform`**: la geometría se hornea (círculos → centro,
  paths → puntos y `sweep` invertido si `det<0`, rect/elipse rotados → `path`). Los
  gradientes viven en espacio de usuario del viewBox.
- `cut=` se emite como `<mask>` (rect blanco + formas de corte en negro) y la figura destino
  se envuelve en `<g mask=…>`; nunca se "pinta de blanco encima".

## 6. Lint (10 reglas, nombres estables)

`degenerate`(E) `out-of-bounds`(E) `thin-stroke`(E) `min-gap`(E) `unintended-overlap`(W)
`unclosed-fill`(W) `broken-sym-x`(E) `broken-sym-y`(E) `duplicate-shape`(W)
`optical-imbalance`(W). Los nombres y el formato de línea
`<E|W> <regla> <ids> <detalle> [@x,y]` son API pública para agentes: no cambiarlos.

## 7. Calidad visual (Proof Sheet)

- Hoja de 4 paneles (por defecto 800×600): 1) claro + retícula constructiva (ejes, tercios,
  círculo inscrito, cruz verde en el centroide óptico, cotas/cajas rojas en errores);
  2) modo oscuro `#0F0F12`; 3) silueta 1-bit `#111111` respetando `cut=`; 4) micro-escala a
  64/32/16 px reales sobre claro y oscuro.
- Etiquetas con una fuente de trazos vectorial propia (sin fuentes del sistema).
- Todo fixture de diseño (`emblem.vec`) debe pasar `OK` sin warnings y revisarse **mirando**
  el PNG del Proof Sheet antes de darlo por bueno.

## 8. Interfaz para agentes

- CLI: salida mínima de 1 línea (`OK ink=…% opt=…`) o `FAIL <n>e <m>w` + 1 línea por issue.
  Códigos de salida: `0` OK (warnings permitidos), `1` errores de lint, `2` uso/parse/IO.
- Con errores de lint no se escriben `--out`/`--png` salvo `--force`; `--proof`/`--ascii`
  siempre se generan (son diagnóstico).
- MCP: `check_vec`, `preview_vec` (texto + `image/png` base64), `compile_vec`, prompt
  `design_logo`. Las descripciones empujan el bucle: estructura → `check_vec` OK →
  `preview_vec` → crítica → refinar → `preview_vec` → `compile_vec`.

## 9. Verificación antes de terminar cualquier cambio

```
cargo test
cargo test --no-default-features
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
cargo build --release
./target/release/vec-agent --bench tests/fixtures/stress.vec
```
