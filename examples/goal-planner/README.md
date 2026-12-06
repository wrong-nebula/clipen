# Goal planner (`Clipen → Forma → Jolteon`)

Use one stdio MCP tool, `achieve`, to plan work across **Clipen** (2D NURBS / SVG / `.ai` / `.forma` profiles), **Forma** (3D watertight CAD), and **Jolteon** (OpenPBR real-time & path-traced rendering), plus optional Hullyeah, BoneDry, and RootCause engines.

Ask for the outputs you need and supply the native operations that produce them. Following the [Forma goal planner convention](https://github.com/wrong-nebula/forma/blob/main/examples/goal-planner/README.md), the planner works backward from `goals`, resolves `${producer}` references into a minimal dependency order, runs each shared prerequisite once, skips unrelated products, and returns verified file receipts with SHA-256 digests and PNG dimensions.

## Start the gateway

Use Python 3.10 or newer. Build native release binaries for the engines your job uses in sibling checkouts or on `PATH`. Set `STACK_REPOS` to point at a different parent directory.

```sh
python3 examples/goal-planner/gateway.py --output /tmp/clipen-goal-planner
```

Each connection owns one revision history with persistent outputs. Send `{"catalog":"clipen"}` (or `"forma"`, `"jolteon"`, `"planner"`) to `achieve` to inspect native tool schemas or examples.

## Example: 2D profile (Clipen) → 3D CAD (Forma) → Studio render (Jolteon)

The `${profile}` reference tells the planner to run **Clipen** first and export a `.forma` extrusion script; `${solid}` tells it to extrude/bevel the 3D mesh in **Forma**; then **Jolteon** renders the final OpenPBR studio PNG. Only the engines required by `goals` are started.

```json
{
  "goals": ["poster", "ai_artwork"],
  "products": {
    "poster": {
      "engine": "jolteon",
      "code": "import(\"${solid}\")\ncamera(fov=36) | frame(fill=0.65,az=32,el=28)\nenv(\"studio_3point\")\nrender(engine=\"fast\",res=(512,512),tone=\"agx\")",
      "output": "poster.png",
      "png_size": [512, 512]
    },
    "solid": {
      "engine": "forma",
      "code_file": "${profile}",
      "output": "caliber.glb"
    },
    "profile": {
      "engine": "clipen",
      "code": "artboard(w=120, h=80, units=\"mm\");\ncoords(\"cad\"); origin(\"center\");\nplate = rect_center(90, 54) | fillet(all, 10, shape=\"g2\") | diff(circle(12), at=(0,0)) | fill(\"#38bdf8\");",
      "output": "profile.forma"
    },
    "ai_artwork": {
      "engine": "clipen",
      "code": "artboard(w=120, h=80, units=\"mm\", bg=\"#0d1322\");\nplate = rect(90, 54, at=(15, 13)) | fillet(all, 10, shape=\"g2\") | diff(circle(12), at=(60, 40)) | fill(linear((15,13),(105,67),\"#38bdf8\",\"#7c3aed\"));",
      "output": "plate.ai"
    }
  }
}
```

Add `"plan_only": true` to inspect the selected dependency graph (`plan`) without executing anything. On execution, `ran` lists only the products rebuilt in that revision (unchanged products are reused from the cache), and every file product returns `{ "path", "bytes", "sha256" }` (plus `"png_size": [w, h]` for PNGs).

## Run the tests

```sh
python3 -m unittest discover -s examples/goal-planner -v
```
