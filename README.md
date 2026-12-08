# Clipen

**A ~1.1 MB native / 705 KB WASM pure-Rust headless 2D / SVG / `.ai` / PNG-trace vector CAD & illustration engine built for AI agents — CLI, WASM, Browser Studio, and MCP server with zero external dependencies.**

> **[Try Clipen Live in Browser →](https://wrong-nebula.github.io/clipen/)** — edit all 10 examples, drop `.ai`/`.svg`/`.png` files to import or trace to Bezier vectors, run `--fix` auto-repair, and export 11 formats client-side via WebAssembly.

<p align="center">
  <img src="assets/readme_hero.png" alt="Clipen — 637 KB Pure-Rust Headless 2D / SVG / .AI Engine for AI Agents" width="100%" />
</p>

Clipen fuses **MoI3D's exact 2D NURBS, rational conic, and curvature-continuous CAD precision** with **Adobe Illustrator's vector illustration stack** in a single zero-dependency Rust binary — replacing 2.4 GB desktop GUI scripting and brittle hand-coded SVG path strings with a declarative pipe language (`Clipen-Pipe`), deterministic self-intersection & curvature lint, O(1) Copy-on-Write transactional snapshots, native modern & classic `.ai` I/O, and a zero-GPU 4×4 SSAA renderer.

| Metric | Desktop Illustrator / Raw SVG Scripting | **Clipen v0.6.0** | Improvement |
|---|---:|---:|---:|
| **Token Budget (10-Task Suite)** | 87,383 raw SVG tokens | **6,719 Clipen-Pipe tokens** | **13.0× fewer tokens** (peak **31.9×**) |
| **Eval Latency (Native / WASM)** | GUI launch / ExtendScript COM | **24.3 ms** CLI / **24.3 ms** WASM | Instant headless loop |
| **Binary / Install Footprint** | ~2.4 GB desktop suite | **~1.1 MB** native (**705 KB** WASM) | **~2,200× smaller** |
| **External Rust Dependencies** | — | **0 crates** (100% pure Rust) | Zero supply-chain bloat |
| **Native == WASM Parity** | — | **11 / 11 formats** SHA-256 bit-exact | Deterministic everywhere |
| **MCP Tool Schema Budget** | — | **4 tools** (`eval`, `inspect`, `tx`, `export`) | Full `import`/`trace`/`repair` parity |
| **Native `.ai`, `.svg` & PNG Trace** | Proprietary desktop app | **Read + Write + `trace` + `repair`** | Pure-Rust `FlateDecode`, Form XObjects, PNG→Bezier tracer |

---

## Features

- **Exact 2D NURBS, Rational Conics & CNC Drafting (`clipen-geom`, `clipen-topo`):** Circles, circular & elliptical arcs, rational `conic(rho)`, `curve_cp` / `curve_through` with per-point sharp `corners`, `sketch`, `squircle`, `star`, `spiral`, involute `gear`, obround CNC `slot(p0, p1, w)`, analytic `tangent_line(c1, r1, c2, r2, side=)`, ISO `centermark`, engineering `callout`, and parametric `dim_linear` / `dim_radial` / `dim_diameter` / `dim_angle`.
- **Pure-Rust Raster-to-Vector Tracer (`clipen trace`):** Zero-dependency 8-bit PNG decoder + deterministic color quantization + marching squares + Ramer-Douglas-Peucker simplification + corner-preserving cubic Bezier fitting — available in CLI (`clipen trace`), DSL (`trace("logo.png")`), WASM (`tracePng()`), MCP, and browser drag-and-drop.
- **MoI3D × Adobe Illustrator Geometry Suite (`clipen-topo`):**
  - All **5 MoI3D fillet shapes** (`circular`, `const_dist`, `g1`, `g2`, `g3` + `bulge`) **+ Illustrator `inverted` concave corners**, asymmetric `chamfer`, and `g1`/`g2`/`g3` `blend`.
  - Full **10-mode Pathfinder** (`union`, `diff`, `minus_back`, `intersect`, `xor`, `merge`/`divide`, `crop`, `outline_edges`), `offset` (`sharp`/`round`, self-intersection `trim`, `bothsides` + `capends`), `inset`, `expand_stroke`, `trim`, mutual `extend`, `join`, `separate`, 3-mode `rebuild`, `flow` (`warp` & `rigid`), and vector `hatch`.
  - All **15 Illustrator Envelope Warps** (`arc`, `arc_lower`, `arc_upper`, `arch`, `bulge`, `shell_lower`, `shell_upper`, `flag`, `wave`, `fish`, `rise`, `fisheye`, `inflate`, `squeeze`, `twist`), **Repeats** (`repeat_grid` brick/hex/flip & `symmetry` with centerline clip), **Variable-Width Stroke Profiles** (`stroke_profile`), **Corner-Aligned Dashes** (`dash_corners`), **6 Vector Arrowheads**, **3 Vector Brushes** (`brush_calligraphic`, `brush_art` with 9-slice guides, `brush_scatter`), `scribble`, `transform_each`, `tweak`, `align`, and CAD `dim_linear`.
- **Appearance Stack, Color & Typography (`clipen-scene`, `clipen-text`):**
  - Illustrator/SVG Y-down top-left default + optional `coords("cad"); origin("center");` for Y-up CAD.
  - Multi-fill & multi-stroke Appearance Stack (`add_fill`, `add_stroke`), all **16 W3C/PDF/Illustrator blend modes**, opacity masks (`mask`), named global `swatch` tokens (`$name`), **OKLab perceptual gradients**, **focal radial gradients**, **Freeform Point Gradients** (`freeform`), OKLCH & WCAG `contrast(a, b)`, built-in zero-dep geometric vector font (`text`, `text_on_path`, `outlines=true`) + pure-Rust `.ttf` outline loader, and O(1) Copy-on-Write transactional `Session`.
- **Native `.ai` & `.svg` I/O + Production Exporters (`clipen-export`, `clipen-render`):**
  - **Modern `.ai` (`%PDF-1.6` + XMP + `/OCG` named layers + `/ExtGState` blend modes + native `/ShadingType 2/3` vector gradients + multi-artboard pages + `/BleedBox` & CMYK registration crop marks, crosshair targets, and process color bar)** & **Classic AI8 `.ai`** (CAD / Rhino / Blender / C4D).
  - Pure-Rust **`.ai` importer** (RFC 1950/1951 `/FlateDecode`, CMYK, `W n` clipping stack, PDF Form XObjects `/FmN Do` under `/Matrix`, and `/ShadingType 2/3` axial/radial gradient round-trip) and pure-Rust **SVG 1.1 importer** (`<path>` incl. elliptical arcs, primitives, nested transforms, `<style>` classes, `<linearGradient>`/`<radialGradient>` + `url(#id)`, `<clipPath>`, `<mask>`, `<symbol>` + `viewBox`, `<use href="#id">`, `rgba()`, `fill-rule="evenodd"`, and `<text>` outlines) via `clipen import`, `clipen repair` (`--fix`), and DSL `load("artwork.ai" | "icon.svg")`.
  - Clean, compact, and **SVGOMG `<style>` CSS-deduped SVG** (`svg`, `svg_compact`, `svg_css` with `:root` swatch tokens), press-ready multi-page vector **PDF 1.7** (with true axial/radial vector shadings, `/BleedBox`/`/TrimBox`, CMYK registration marks & process bar, `cmyk(c,m,y,k)`), CAD **DXF R2000**, multi-material **Forma 2D→3D CAD bridge** (`extrude2d(..., holes=[...]) | mat(...)`), JSON manifest, and zero-GPU 4×4 SSAA **PNG + 4-Panel Visual Audit Sheet**.
- **Multi-Artboard & TrueType Typography (`clipen-scene`, `clipen-text`):** Repeat `artboard("name", w=, h=, at=)` for multi-page `.pdf`/`.ai` layouts, load external `.ttf` fonts via `font("path.ttf")` with automatic **`kern` table pair kerning**, curved `.ttf` **`text_on_path`**, and wrapped multi-line **`text_box(...)`**.

<p align="center">
  <img src="assets/readme_audit_views.png" alt="Clipen Built-In 4-Panel Visual Audit Sheet and Transactional Guard" width="100%" />
</p>

---

## Quickstart

### One-Line Native Install (macOS & Linux)

```bash
curl -fsSL https://raw.githubusercontent.com/wrong-nebula/clipen/main/install.sh | sh
# Or via Homebrew tap:
brew install wrong-nebula/tap/clipen
```

Prebuilt archives for **macOS (Apple Silicon & Intel)**, **Linux static `musl` (`x86_64` & `aarch64`)**, **Windows (`x86_64`)**, air-gapped Python sandbox zips, and `SHA256SUMS.txt` are published on [GitHub Releases](https://github.com/wrong-nebula/clipen/releases).

### Build from Source (Zero External Crates)

```bash
git clone https://github.com/wrong-nebula/clipen.git
cd clipen
cargo build --release -p clipen-cli

./target/release/clipen eval --strict \
  --out svg,svg_css,ai,ai8,pdf,dxf,forma,png,audit_png \
  --out-dir ./out <<'EOF'
artboard(w=220, h=160, units="mm", bleed=5, bg="#0d1322");
swatch("mint", "#76e891");

plate = rect(162, 102, at=(29, 29))
      | fillet(all, 18, shape="g2")
      | diff(circle(18), at=(110, 80))
      | diff(circle(7.5), at=[(54, 54), (166, 54), (54, 106), (166, 106)])
      | fill(linear((29, 29), (191, 131), "#253b60", "#16243d", interp="perceptual"))
      | stroke("$mint", width=1.6);

gear_hub = gear(16, module=1.6, pressure=20, at=(110, 80))
         | diff(circle(7.0), at=(110, 80))
         | fill("#6be2f5");

dim_top = dim_linear((29, 29), (191, 29), offset=-13, arrow=3.2, size=5.5)
        | stroke("#94a3b8", width=0.65);
EOF
```

### Run Any Showcase Example

All 10 canonical examples live in [`examples/`](examples/) and export directly to `.svg`, `.ai`, `.ai8`, `.pdf`, `.dxf`, `.forma`, and `.png` with `SI=0 OPEN_FILL=0 SLIVER=0`:

| Example | Highlights | Command |
|---|---|---|
| [`examples/01_swiss_poster.clipen`](examples/01_swiss_poster.clipen) | Inverted-round frame, sliced boolean sun, freeform sky, flag-warped headline | `clipen eval examples/01_swiss_poster.clipen --out svg_css,ai,png --out-dir ./out` |
| [`examples/02_watch_caliber.clipen`](examples/02_watch_caliber.clipen) | G2 fillets, 3 meshing involute gears, ruby focal jewels, Forma 3D bridge | `clipen eval examples/02_watch_caliber.clipen --out ai,dxf,forma,audit_png --out-dir ./out` |
| [`examples/03_botanical_crest.clipen`](examples/03_botanical_crest.clipen) | 12-fold circular petal array, screen layering, corner-aligned dashes, scribble gilt | `clipen eval examples/03_botanical_crest.clipen --out svg_css,ai,png --out-dir ./out` |
| [`examples/04_kinetic_ribbons.clipen`](examples/04_kinetic_ribbons.clipen) | Asymmetric variable-width `stroke_profile`, calligraphic brush, arrowheads | `clipen eval examples/04_kinetic_ribbons.clipen --out svg_css,ai,png --out-dir ./out` |
| [`examples/05_escher_tessellation.clipen`](examples/05_escher_tessellation.clipen) | Isometric `hex_row` cube tessellation + 12-fold luminous spirograph | `clipen eval examples/05_escher_tessellation.clipen --out svg_css,ai,png --out-dir ./out` |
| [`examples/06_airfoil_blueprint.clipen`](examples/06_airfoil_blueprint.clipen) | Rational conic streamlines, closed NURBS airfoil, lightening holes, chord dim | `clipen eval examples/06_airfoil_blueprint.clipen --out dxf,pdf,ai,png --out-dir ./out` |
| [`examples/07_multi_artboard_brand.clipen`](examples/07_multi_artboard_brand.clipen) | Multi-artboard brand mark + business card, inverted corners, hex tile grid | `clipen eval examples/07_multi_artboard_brand.clipen --out svg_css,ai,pdf,png --out-dir ./out` |
| [`examples/08_isometric_badge.clipen`](examples/08_isometric_badge.clipen) | Arched envelope warp banner, corner-aligned 12-gon dashes, focal radial glow | `clipen eval examples/08_isometric_badge.clipen --out svg_css,ai,png --out-dir ./out` |
| [`examples/09_anodized_faceplate.clipen`](examples/09_anodized_faceplate.clipen) | CNC anodized synth faceplate, OLED bezel, 4 knobs, 6 hex jacks, `r1→r2` 3D demo | `clipen eval examples/09_anodized_faceplate.clipen --out ai,forma,png --out-dir ./out` |
| [`examples/10_cnc_bracket_blueprint.clipen`](examples/10_cnc_bracket_blueprint.clipen) | Obround CNC `slot()`, analytic `tangent_line()`, radial/diameter/angle dims, callout | `clipen eval examples/10_cnc_bracket_blueprint.clipen --out dxf,pdf,ai,png --out-dir ./out` |

### Import, Auto-Repair & Trace Existing Files (`.ai`, `.svg`, `.png`)

```bash
clipen import artwork.ai --out svg,svg_css,dxf,forma,png,audit_png --out-dir ./out
clipen repair messy_export.svg --svg clean.svg --ai clean.ai --png preview.png
clipen trace logo.png --colors 4 --svg traced.svg --ai traced.ai --forma traced.forma
```

<p align="center">
  <img src="assets/readme_drafting_trace_v06.png" alt="Clipen v0.6.0 Parametric CNC Drafting Blueprint and Pure-Rust PNG-to-Bezier Vector Tracer" width="100%" />
</p>

---

## 11-Format Bit-Exact Native == WASM Parity

Every single export format — including PNG rasterization, 4-panel audit sheets, modern `.ai`, AI8 `.ai`, SVGOMG CSS, PDF, DXF, and Forma 2D scripts — produces **bit-identical SHA-256 hashes** between the native CLI and the 705 KB zero-import WebAssembly module (which also includes `.svg`/`.ai` import, PNG tracing, and auto-repair).

<p align="center">
  <img src="assets/readme_formats_parity.png" alt="Clipen 11-Format Native vs WASM Bit-Exact SHA-256 Parity Matrix" width="100%" />
</p>

---

## Live 3-Engine Pipeline (`Clipen → Forma → Jolteon`)

Clipen exports multi-part, multi-material 2D profiles directly to **Forma** (`extrude2d(..., holes=[...]) | mat(...)`) for watertight 3D CAD extrusion (`--scene --strict`) and **Jolteon** OpenPBR studio path-tracing — zero manual edits between stages:

<p align="center">
  <img src="assets/readme_pipeline_3d.png" alt="Live 3-Engine Pipeline: Clipen 2D Vector to Forma Watertight 3D CAD to Jolteon OpenPBR Render" width="100%" />
</p>

Following Forma's [`examples/goal-planner`](https://github.com/wrong-nebula/forma/blob/main/examples/goal-planner/README.md) convention, Clipen ships a zero-dependency stdio MCP gateway ([`examples/goal-planner/gateway.py`](examples/goal-planner/gateway.py)) exposing `achieve` to plan and execute the entire `Clipen → Forma → Jolteon` DAG in one call with SHA-256 & PNG-dimension receipts and incremental revision caching. Run [`examples/goal-planner/run_faceplate_demo.py`](examples/goal-planner/run_faceplate_demo.py) to execute `r1` (all 3 engines) and `r2` (look-dev lighting tweak reusing cached Clipen + Forma outputs):

<p align="center">
  <img src="assets/readme_goal_planner_r1_r2.png" alt="Clipen Goal Planner r1 to r2 Incremental Cache Reuse across Clipen, Forma, and Jolteon" width="100%" />
</p>

---

## Benchmarks (10 Canonical Tasks)

Measured directly via `node bench/run_bench.mjs` ([`bench/results.json`](bench/results.json)) — comparing Clipen-Pipe token density against emitted raw SVG, Native CLI vs. 705 KB WASM latency, SVG-CSS savings, and strict oracle compliance:

<p align="center">
  <img src="assets/readme_benchmarks.png" alt="Clipen v0.6.0 Empirical Benchmarks across 10 Canonical Vector Tasks" width="100%" />
</p>

```bash
# Build WASM and verify 11-format SHA-256 parity
cargo build --target wasm32-unknown-unknown --profile release-wasm -p clipen-wasm
cp target/wasm32-unknown-unknown/release-wasm/clipen_wasm.wasm pkg/clipen_wasm.wasm
node scripts/verify_parity.mjs
```

---

## For AI Agents

Clipen is designed for drop-in agent use via **MCP**, **CLI**, **Agent Skills**, **WASM**, or **GBNF constrained decoding**:

- **LLM Agent Skill:** [`SKILL.md`](SKILL.md) (also packaged at [`plugin/skills/clipen/SKILL.md`](plugin/skills/clipen/SKILL.md))
- **Machine-readable index:** [`llms.txt`](llms.txt)
- **Constrained-decoding grammar:** [`grammar/clipen_pipe.gbnf`](grammar/clipen_pipe.gbnf) (`clipen spec --gbnf`)

### MCP Server (`clipen mcp`)

Exposes 4 compact stdio MCP tools (`eval`, `inspect`, `tx`, `export` — ~450 tokens total) with strict auto-rollback on fatal lint errors (`SI`, `OPEN_FILL`, `SLIVER`, `OOB`) and compact ~100-token spatial diffs:

```json
{
  "mcpServers": {
    "clipen": {
      "command": "clipen",
      "args": ["mcp"]
    }
  }
}
```

### JavaScript / TypeScript / Edge WASM (`pkg/`)

`pkg/clipen_wasm.wasm` has zero WASI or `node:*` imports and runs directly in Node.js, browsers, and Cloudflare Workers (`pkg/clipen-worker.mjs`):

```js
import { ClipenEngine } from "./pkg/clipen.mjs";

const engine = await ClipenEngine.init();
const diff = engine.eval(`
  artboard(w=200, h=120, units="mm", bg="#0d1322");
  badge = rect(140, 80, at=(30, 20))
        | fillet(all, 14, shape="inverted")
        | fill("#1d4ed8")
        | stroke("#6be2f5", width=1.5);
`, { strict: true });

const svg = engine.exportText("svg_css");
const ai  = engine.exportBytes("ai");
const png = engine.exportBytes("png");
```

---

### Interactive Browser Playground, Prebuilt Releases & Air-Gapped Sandbox

- **Prebuilt Binaries & Sandbox Kits:** Download static Linux `musl` binaries (`x86_64`, `aarch64`) and self-contained `clipen-sandbox-linux-*.zip` kits from [GitHub Releases](https://github.com/wrong-nebula/clipen/releases).
- **Live Browser WASM Studio:** Open [**wrong-nebula.github.io/clipen**](https://wrong-nebula.github.io/clipen/) (or serve locally via `python3 -m http.server` -> [`docs/index.html`](docs/index.html)) for live editing across all 10 examples, drag-and-drop `.ai`/`.svg`/`.png` import & tracing, 4-panel audit rendering, and 1-click downloads.
- **Reproducible Benchmarks:** Run `node bench/run_bench.mjs` to measure Native CLI & WASM eval latency, token compression (`Clipen-Pipe` vs. raw SVG), and output sizes across all 8 canonical examples (saved to [`bench/results.json`](bench/results.json)).
- **Zero-Install npm CLI & MCP:** `npx -y @wrong-nebula/clipen eval ...` and `npx -y -p @wrong-nebula/clipen clipen-mcp` (see [`bin/clipen.mjs`](bin/clipen.mjs) and [`bin/clipen-mcp.mjs`](bin/clipen-mcp.mjs)).
- **Air-Gapped Python Sandbox Kit:** Bundle the static `musl` binary with [`sandbox/clipen.py`](sandbox/clipen.py) and `SKILL.md` for ChatGPT VM, AWS Lambda, Modal, or offline containers (built automatically by [`.github/workflows/release.yml`](.github/workflows/release.yml)).

## Ecosystem (`@wrong-nebula`)

Clipen pairs natively with the `@wrong-nebula` pure-Rust agent engine suite:

- [**Forma**](https://github.com/wrong-nebula/forma) — Headless 3D polyhedral CAD engine (Clipen exports native `.forma` `extrude2d` + hole `cut` scripts directly)
- [**Hullyeah**](https://github.com/wrong-nebula/hullyeah) — Mesh conditioning and convex collision hulls
- [**BoneDry**](https://github.com/wrong-nebula/bonedry) — Skeletal rigging and animation
- [**Jolteon**](https://github.com/wrong-nebula/jolteon) — Pure-Rust OpenPBR real-time & path-traced renderer
- [**RootCause**](https://github.com/wrong-nebula/rootcause) — Procedural environment generation

---

## Development & Verification

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p clipen-cli
cargo build --target wasm32-unknown-unknown --profile release-wasm -p clipen-wasm
cp target/wasm32-unknown-unknown/release-wasm/clipen_wasm.wasm pkg/clipen_wasm.wasm
node scripts/verify_parity.mjs
python3 scripts/check_local_paths.py
```

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
