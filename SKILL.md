---
name: clipen
description: Create, edit, audit, import, and export exact 2D/SVG/AI vector illustrations and CAD profiles in milliseconds using Clipen (a zero-dependency pure-Rust headless 2D engine combining MoI3D NURBS/conics/fillets/booleans/flow with Adobe Illustrator vector design). Supports native modern PDF-AI and classic AI8 .ai import & export, clean/compact/CSS-styled SVGOMG SVG, native PDF 1.7, CAD DXF R2000, Forma 2D extrusion scripts, and zero-GPU 4-panel visual audit PNGs.
---

# Clipen — Headless 2D/SVG/AI Vector CAD & Illustration Skill

Clipen evaluates a compact declarative pipe DSL (`Clipen-Pipe`) into exact 2D NURBS, rational conics, and cubic Bézier geometry in milliseconds with zero GPU and zero external dependencies.

## 1. Interface

### Option A — 4-Tool Stdio MCP Server
Run `clipen mcp` to expose 4 compact tools (~450 tokens):
- `eval` — Evaluate `Clipen-Pipe` transactionally (`strict: true` auto-rolls back on fatal lint errors) and return a ~100-token spatial diff (`SI`, `OPEN_FILL`, `SLIVER`, `OOB`, exact `bbox`/`area`/`perim`).
- `inspect` — Read artboard invariants and JSON manifest without mutating state.
- `tx` — O(1) Copy-on-Write session control: `checkpoint`, `rollback`, `undo`, `redo`, `reset`, `status`.
- `export` — Export to `svg`, `svg_compact`, `svg_css`, `ai` (modern Illustrator PDF-AI with `/OCG` layers & XMP), `ai8` (classic AI8 PostScript for MoI3D/Rhino/Blender), `pdf`, `dxf`, `dxf_poly`, `forma`, `png`, `audit_png`, or `manifest`.

### Option B — Native CLI
```bash
clipen spec                         # Compact ~550-token language reference
clipen spec --gbnf                  # GBNF grammar for constrained decoding
clipen import input.ai --out svg,png,audit_png --out-dir ./out
clipen eval --strict \
  --out svg,svg_css,ai,ai8,pdf,dxf,forma,png,audit_png \
  --out-dir ./out <<'EOF'
artboard(w=240, h=160, units="mm", bleed=3, bg="#0f172a");
swatch("accent", "#38bdf8");
plate = rect(140, 90, at=(50, 35))
      | fillet(all, 14, shape="inverted")
      | diff(circle(10), at=[(80, 80), (160, 80)])
      | fill(freeform((60,45,"#1e293b"), (180,115,"#0f172a"), (120,80,"#1d4ed8")))
      | stroke("$accent", width=1.4, arrow_end="stealth")
      | add_stroke("#ffffff", width=0.5, dash=[4, 3])
EOF
```

## 2. Coordinate Conventions
- **Default:** Illustrator / SVG (**Y-down**, origin top-left).
- **CAD Mode:** Add `coords("cad"); origin("center");` for Y-up MoI3D/Forma coordinates.

## 3. Core MoI3D × Adobe Illustrator Capabilities
- **Exact Primitives & `.ai` Import:** `line(bothsides=)`, `polyline`, `curve_cp(corners=)`, `curve_through(corners=)`, `sketch`, `conic(p0, p1, apex, rho)`, `rect`, `rect_center`, `rect_3pt`, `squircle`, `poly(inscribed|circumscribed)`, `poly_edge`, `star`, `circle(r|d|circumf)`, `circle_3pt`, `circle_tan`, `arc(elliptical, angle|sweep|length)`, `arc_3pt`, `arc_cont`, `ellipse`, `spiral`, `gear`, `text(outlines=)`, `text_on_path(rigid=)`, `dim_linear`, `load("file.ai")`.
- **MoI3D Edits & 10-Mode Pathfinder:** `union`, `diff`, `minus_back`, `intersect`, `xor`, `merge` (divide/atomic regions), `crop`, `outline_edges`, `fillet(sel, r, shape=circular|const_dist|g1|g2|g3|inverted, bulge=)`, `chamfer(sel, d1, d2)`, `blend(cont=g1|g2|g3)`, `offset(join, trim, bothsides, capends)`, `inset`, `expand_stroke`, `trim`, `extend(dist|mutual)`, `join`, `separate`, `rebuild(tol|points|break_angle)`, `flow(base, target, stretch, rigid)`, `array_grid`, `array_dir`, `array_circular(radial_step=)`, `array_curve`.
- **Illustrator Warps, Repeats, Brushes & Strokes:** `warp(type=arc|arc_lower|arc_upper|arch|bulge|shell_lower|shell_upper|flag|wave|fish|rise|fisheye|inflate|squeeze|twist, bend=, h=, v=)`, `repeat_grid(cols=, rows=, dx=, dy=, pattern=grid|brick_row|brick_col|hex_row|hex_col, flip=none|x|y|xy)`, `symmetry(x=|y=, clip=true)`, `stroke_profile([(t, left, right), ...])`, `dash_corners(dash, gap)`, `brush_calligraphic(angle=, roundness=, size=)`, `brush_art(profile, stretch_start=, stretch_end=)`, `brush_scatter(stamp, spacing=, jitter=, rot=, scale=)`, `scribble(angle=, spacing=, variation=, curviness=)`, `transform_each(dx=, dy=, scale=, rot=, jitter=)`, `tweak(amount=, detail=)`, `align(x=|y=, target=artboard|selection)`.
- **Appearance Stack, Color, Gradients & Masks:** `swatch(name, color)` (`$name` tokens + CSS `:root` export), `fill(...)`, `add_fill(...)`, `stroke(..., arrow_start=, arrow_end=, arrow_scale=)` (6 arrowhead styles: `triangle`, `open`, `stealth`, `diamond`, `circle`, `bar`), `add_stroke(...)`, `blend_mode(...)` (all 16 W3C/PDF/Illustrator modes), `mask(path, invert=)`, `clip`, `linear(..., interp="perceptual", midpoint=)`, `radial(..., focal=(fx,fy), interp="perceptual")`, `freeform((x,y,color), ...)`, `oklch(l,c,h)`, `hatch`, `blend_steps`, `simplify`, `smooth`, `pucker_bloat`, `zig_zag`, `roughen`, `clearance(a, b)`, `contrast(c1, c2)`.
