#!/usr/bin/env python3
"""Live end-to-end Clipen -> Forma -> Jolteon goal-planner demo with r1 -> r2 incremental caching.

Runs the exact GoalPlanner (`examples/goal-planner/gateway.py`) across:
- Revision 1 (`r1`): executes all 3 engines (Clipen 2D `.forma` -> Forma 3D `.glb` -> Jolteon Metal PT render).
- Revision 2 (`r2`): tweaks the Jolteon studio lighting & camera elevation; proves `faceplate_2d`
  and `faceplate_3d` are REUSED from cache without re-running Clipen or Forma.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
from gateway import GoalPlanner


def run_demo(out_dir: Path, spp: int = 48) -> dict:
    repo_root = Path(__file__).resolve().parents[2]
    src_clipen = (repo_root / "examples" / "09_anodized_faceplate.clipen").read_text(encoding="utf-8")

    planner = GoalPlanner(out_dir)

    # Revision 1: Full 3-engine execution (Clipen -> Forma -> Jolteon)
    r1 = planner.achieve(
        {
            "goals": ["hero_render"],
            "products": {
                "faceplate_2d": {
                    "engine": "clipen",
                    "strict": True,
                    "code": src_clipen,
                    "output": "faceplate.forma",
                },
                "faceplate_3d": {
                    "engine": "forma",
                    "scene": True,
                    "strict": True,
                    "code_file": "${faceplate_2d}",
                    "output": "faceplate.glb",
                },
                "hero_render": {
                    "engine": "jolteon",
                    "input": "${faceplate_3d}",
                    "mode": "pt",
                    "spp": spp,
                    "env": "product_dark_rim",
                    "az": 26,
                    "el": 42,
                    "ev": 0.40,
                    "fill": 0.90,
                    "png_size": [960, 640],
                    "output": "faceplate_r1.png",
                },
            },
        }
    )

    # Revision 2: Camera & lighting look-dev tweak only -> upstream Clipen & Forma MUST be reused!
    r2 = planner.achieve(
        {
            "revision": r1["revision"],
            "goals": ["hero_render"],
            "products": {
                "hero_render": {
                    "engine": "jolteon",
                    "input": "${faceplate_3d}",
                    "mode": "pt",
                    "spp": spp,
                    "env": "studio_3point",
                    "az": -24,
                    "el": 36,
                    "ev": 0.25,
                    "fill": 0.92,
                    "png_size": [960, 640],
                    "output": "faceplate_r2.png",
                },
            },
        }
    )

    assert r1["ran"] == ["faceplate_2d", "faceplate_3d", "hero_render"], r1
    assert r2["ran"] == ["hero_render"], r2
    assert r2["reused"] == ["faceplate_2d", "faceplate_3d"], r2

    summary = {"r1": r1, "r2": r2}
    (out_dir / "demo_receipts.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary


def main() -> None:
    ap = argparse.ArgumentParser(description="Run live Clipen -> Forma -> Jolteon r1/r2 goal-planner demo.")
    ap.add_argument("--out", default="/tmp/clipen-faceplate-demo", help="Output directory for r1/r2 artifacts.")
    ap.add_argument("--spp", type=int, default=48, help="Jolteon path-trace samples per pixel.")
    args = ap.parse_args()
    summary = run_demo(Path(args.out), spp=args.spp)
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
