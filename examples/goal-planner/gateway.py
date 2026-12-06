#!/usr/bin/env python3
"""Cross-engine goal planner gateway (`achieve` stdio MCP tool) for Clipen, Forma, and Jolteon.

Follows the @wrong-nebula/forma goal-planner protocol:
- Works backward from `goals` using `${producer}` / `${producer:key}` references.
- Skips unrelated products and runs each shared prerequisite once.
- Caches matching inputs/definitions incrementally across revisions.
- Verifies file presence, nonzero size, SHA-256 digest, and optional `png_size`.
- Zero external Python dependencies (Python 3.10+ stdlib only).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

ENGINES = ("clipen", "forma", "jolteon", "hullyeah", "bonedry", "rootcause")
REF_RE = re.compile(r"\$\{([A-Za-z0-9_-]+)(?::([A-Za-z0-9_-]+))?\}")

EXAMPLE = {
    "goals": ["poster"],
    "products": {
        "poster": {
            "engine": "jolteon",
            "code": 'import("${solid}")\ncamera(fov=36) | frame(fill=0.65,az=32,el=28)\nenv("studio_3point")\nrender(engine="fast",res=(256,256),tone="agx")',
            "output": "poster.png",
            "png_size": [256, 256],
        },
        "solid": {
            "engine": "forma",
            "code_file": "${profile}",
            "output": "part.glb",
        },
        "profile": {
            "engine": "clipen",
            "code": 'artboard(w=120, h=80, units="mm"); coords("cad"); origin("center"); plate = rect_center(80, 50) | fillet(all, 8, shape="g2") | diff(circle(10), at=(0,0)) | fill("#38bdf8");',
            "output": "profile.forma",
        },
    },
}

TOOL_SCHEMA = {
    "name": "achieve",
    "description": (
        "Plan and execute named outputs backward across Clipen (2D/SVG/.ai/.forma), "
        "Forma (3D CAD), and Jolteon (OpenPBR render). Reference upstream outputs via "
        '"${producer}" or "${producer:key}". Set plan_only:true for a dry-run DAG, '
        'or send {"catalog":"clipen"|"forma"|"jolteon"|"planner"} for schemas.'
    ),
    "inputSchema": {
        "type": "object",
        "properties": {
            "catalog": {"type": "string", "enum": ["planner", *ENGINES]},
            "goals": {"type": "array", "minItems": 1, "items": {"type": "string"}},
            "products": {"type": "object"},
            "inputs": {"type": "object"},
            "plan_only": {"type": "boolean"},
            "revision": {"type": "integer", "minimum": 0},
        },
    },
}


def find_engine_cmd(engine: str) -> list[str] | None:
    """Resolve native release binary or sibling WASM CLI (`node bin/<engine>.mjs`)."""
    here = Path(__file__).resolve().parents[2]
    parent = Path(os.environ.get("STACK_REPOS", str(here.parent)))
    candidates = [
        here / "target" / "release" / engine,
        parent / engine / "target" / "release" / engine,
    ]
    for c in candidates:
        if c.is_file() and os.access(c, os.X_OK):
            return [str(c)]
    on_path = shutil.which(engine)
    if on_path:
        return [on_path]
    node = shutil.which("node")
    if node:
        for js in (here / "bin" / f"{engine}.mjs", parent / engine / "bin" / f"{engine}.mjs"):
            if js.is_file():
                return [node, str(js)]
    return None


def find_engine_binary(engine: str) -> str | None:
    """Backward-compatible helper returning the resolved executable path."""
    cmd = find_engine_cmd(engine)
    return " ".join(cmd) if cmd else None


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def read_png_size(path: Path) -> list[int] | None:
    data = path.read_bytes()
    if len(data) >= 24 and data[:8] == b"\x89PNG\r\n\x1a\n":
        w, h = struct.unpack(">II", data[16:24])
        return [w, h]
    return None


def extract_refs(obj: Any) -> list[tuple[str, str | None]]:
    refs: list[tuple[str, str | None]] = []
    if isinstance(obj, str):
        for m in REF_RE.finditer(obj):
            refs.append((m.group(1), m.group(2)))
    elif isinstance(obj, list):
        for item in obj:
            refs.extend(extract_refs(item))
    elif isinstance(obj, dict):
        for val in obj.values():
            refs.extend(extract_refs(val))
    return refs


def substitute_refs(obj: Any, resolved: dict[str, Any]) -> Any:
    if isinstance(obj, str):
        def repl(m: re.Match[str]) -> str:
            name, key = m.group(1), m.group(2)
            val = resolved[name]
            if key is not None:
                return str(val["outputs"][key]["path"])
            if isinstance(val, dict) and "path" in val:
                return str(val["path"])
            return str(val)
        return REF_RE.sub(repl, obj)
    if isinstance(obj, list):
        return [substitute_refs(x, resolved) for x in obj]
    if isinstance(obj, dict):
        return {k: substitute_refs(v, resolved) for k, v in obj.items()}
    return obj


def clipen_ext_flag(filename: str) -> tuple[str, str]:
    low = filename.lower()
    if low.endswith(".css.svg"):
        return ("svg_css", filename)
    if low.endswith(".min.svg"):
        return ("svg_compact", filename)
    if low.endswith(".svg"):
        return ("svg", filename)
    if low.endswith(".ai8.ai"):
        return ("ai8", filename)
    if low.endswith(".ai"):
        return ("ai", filename)
    if low.endswith(".pdf"):
        return ("pdf", filename)
    if low.endswith(".dxf"):
        return ("dxf", filename)
    if low.endswith(".forma"):
        return ("forma", filename)
    if low.endswith(".json"):
        return ("manifest", filename)
    if low.endswith("_audit.png") or low.endswith("audit.png"):
        return ("audit_png", filename)
    if low.endswith(".png"):
        return ("png", filename)
    raise ValueError(f"unsupported Clipen output extension for '{filename}'")


class GoalPlanner:
    """Stateful revisioned backward-chaining planner."""

    def __init__(self, out_root: Path):
        self.out_root = out_root.resolve()
        self.out_root.mkdir(parents=True, exist_ok=True)
        self.revision = 0
        self.products: dict[str, Any] = {}
        self.inputs: dict[str, str] = {}
        self.cache: dict[str, tuple[str, dict[str, Any]]] = {}

    def plan_order(
        self,
        goals: list[str],
        products: dict[str, Any],
        inputs: dict[str, str],
    ) -> list[str]:
        order: list[str] = []
        visiting: set[str] = set()
        visited: set[str] = set()

        def visit(name: str) -> None:
            if name in visited or name in inputs:
                return
            if name in visiting:
                raise ValueError(f"dependency cycle involving '{name}'")
            if name not in products:
                raise ValueError(f"unknown goal or producer '{name}'")
            visiting.add(name)
            spec = products[name]
            for dep, _ in extract_refs(spec):
                visit(dep)
            visiting.remove(name)
            visited.add(name)
            order.append(name)

        for g in goals:
            visit(g)
        return order

    def run_product(self, name: str, spec: dict[str, Any], work_dir: Path) -> dict[str, Any]:
        engine = spec.get("engine")
        if engine not in ENGINES:
            raise ValueError(f"product '{name}' has unsupported engine '{engine}'")
        cmd = find_engine_cmd(engine)
        if not cmd:
            raise RuntimeError(f"engine '{engine}' not found on PATH, target/release, or STACK_REPOS")

        work_dir.mkdir(parents=True, exist_ok=True)
        code = spec.get("code")
        if code is None and "code_file" in spec:
            code = Path(spec["code_file"]).read_text(encoding="utf-8")
        if not isinstance(code, str) and not (engine == "jolteon" and "input" in spec):
            raise ValueError(f"product '{name}' requires 'code' or 'code_file'")

        output = spec.get("output")
        png_size = spec.get("png_size")

        if engine == "clipen":
            args = [*cmd, "eval"]
            if spec.get("strict", False):
                args.append("--strict")
            if png_size and len(png_size) == 2:
                args.extend(["--size", f"{int(png_size[0])}x{int(png_size[1])}"])

            if isinstance(output, str):
                fmt, _ = clipen_ext_flag(output)
                out_path = work_dir / output
                flag_map = {
                    "svg": "--svg",
                    "ai": "--ai",
                    "ai8": "--ai8",
                    "pdf": "--pdf",
                    "dxf": "--dxf",
                    "forma": "--forma",
                    "png": "--png",
                    "audit_png": "--audit",
                }
                if fmt in flag_map:
                    args.extend([flag_map[fmt], str(out_path)])
                else:
                    args.extend(["--out", fmt, "--out-dir", str(work_dir)])
                proc = subprocess.run(args, input=code, capture_output=True, text=True, check=False)
                if proc.returncode != 0:
                    raise RuntimeError(f"clipen failed for '{name}': {(proc.stderr or proc.stdout).strip()}")
                if not out_path.is_file():
                    # Locate emitted file when --out was used
                    emitted = sorted(work_dir.iterdir())
                    if emitted:
                        emitted[0].rename(out_path)
                return self._file_receipt(out_path, png_size, proc.stdout.strip())

            if isinstance(output, dict):
                receipts: dict[str, Any] = {}
                for key, fname in output.items():
                    fmt, _ = clipen_ext_flag(fname)
                    sub_dir = work_dir / key
                    sub_dir.mkdir(parents=True, exist_ok=True)
                    sub_args = [*args, "--out", fmt, "--out-dir", str(sub_dir)]
                    proc = subprocess.run(sub_args, input=code, capture_output=True, text=True, check=False)
                    if proc.returncode != 0:
                        raise RuntimeError(f"clipen failed for '{name}:{key}': {(proc.stderr or proc.stdout).strip()}")
                    emitted = sorted(sub_dir.iterdir())
                    dst = work_dir / fname
                    emitted[0].rename(dst)
                    receipts[key] = self._file_receipt(dst, png_size if fname.endswith(".png") else None, "")
                return {"outputs": receipts}

            proc = subprocess.run(args, input=code, capture_output=True, text=True, check=False)
            if proc.returncode != 0:
                raise RuntimeError(f"clipen failed for '{name}': {(proc.stderr or proc.stdout).strip()}")
            return {"text": proc.stdout.strip()}

        # Forma / Jolteon CLI execution
        out_path = work_dir / output if isinstance(output, str) else None
        stdin_code = code
        if engine == "forma":
            args = [*cmd, "eval"]
            if spec.get("scene", True):
                args.append("--scene")
            if spec.get("strict", True):
                args.append("--strict")
            if out_path is not None:
                args.extend(["--out", str(out_path)])
        elif engine == "jolteon" and "input" in spec:
            args = [*cmd, "render", str(spec["input"])]
            for opt, flag in (
                ("mode", "--mode"),
                ("spp", "--spp"),
                ("env", "--env"),
                ("tone", "--tone"),
                ("az", "--az"),
                ("el", "--el"),
                ("ev", "--ev"),
                ("fill", "--fill"),
                ("lens", "--lens"),
            ):
                if opt in spec and spec[opt] is not None:
                    args.extend([flag, str(spec[opt])])
            if png_size and len(png_size) == 2:
                args.extend(["--res", f"{int(png_size[0])}x{int(png_size[1])}"])
            if out_path is not None:
                args.extend(["--out", str(out_path)])
            stdin_code = None
        else:
            args = [*cmd, "eval"]
            if out_path is not None:
                args.extend(["--out", str(out_path)])

        proc = subprocess.run(args, input=stdin_code, capture_output=True, text=True, cwd=str(work_dir), check=False)
        if proc.returncode != 0:
            raise RuntimeError(f"{engine} failed for '{name}': {(proc.stderr or proc.stdout).strip()}")
        if out_path is not None:
            return self._file_receipt(out_path, png_size, proc.stdout.strip())
        return {"text": proc.stdout.strip()}

    def _file_receipt(
        self,
        path: Path,
        expected_png_size: list[int] | None,
        log: str,
    ) -> dict[str, Any]:
        if not path.is_file() or path.stat().st_size == 0:
            raise RuntimeError(f"expected non-empty output file '{path}'")
        rec: dict[str, Any] = {
            "path": str(path.resolve()),
            "bytes": path.stat().st_size,
            "sha256": sha256_file(path),
        }
        if log:
            rec["log"] = log.splitlines()[0]
        if path.suffix.lower() == ".png":
            dims = read_png_size(path)
            rec["png_size"] = dims
            if expected_png_size and dims != list(expected_png_size):
                raise RuntimeError(f"PNG size mismatch for '{path.name}': got {dims}, expected {expected_png_size}")
        return rec

    def achieve(self, arguments: dict[str, Any]) -> dict[str, Any]:
        if "catalog" in arguments:
            cat = arguments["catalog"]
            if cat == "planner":
                return {"engines": list(ENGINES), "example": EXAMPLE}
            if cat not in ENGINES:
                raise ValueError(f"unknown catalog '{cat}'")
            binary = find_engine_binary(cat)
            return {
                "engine": cat,
                "available": binary is not None,
                "binary": binary,
            }

        if "revision" in arguments and arguments["revision"] != self.revision:
            raise ValueError(f"stale revision: expected {self.revision}, got {arguments['revision']}")

        goals = arguments.get("goals")
        if not isinstance(goals, list) or not goals:
            raise ValueError("achieve requires a non-empty 'goals' array")

        merged_products = {**self.products, **arguments.get("products", {})}
        merged_inputs = {**self.inputs, **arguments.get("inputs", {})}
        order = self.plan_order(goals, merged_products, merged_inputs)

        if arguments.get("plan_only"):
            deps = {
                name: [d for d, _ in extract_refs(merged_products[name])]
                for name in order
            }
            return {
                "plan_only": True,
                "revision": self.revision,
                "plan": order,
                "dependencies": deps,
            }

        next_rev = self.revision + 1
        rev_dir = self.out_root / f"r{next_rev}"
        resolved: dict[str, Any] = {}
        for k, v in merged_inputs.items():
            p = Path(v).resolve()
            resolved[k] = {"path": str(p), "sha256": sha256_file(p) if p.is_file() else ""}

        ran: list[str] = []
        new_cache = dict(self.cache)
        try:
            for name in order:
                raw_spec = merged_products[name]
                sub_spec = substitute_refs(raw_spec, resolved)
                dep_digests = {
                    d: resolved[d].get("sha256", json.dumps(resolved[d], sort_keys=True))
                    for d, _ in extract_refs(raw_spec)
                }
                cache_key = hashlib.sha256(
                    json.dumps({"spec": sub_spec, "deps": dep_digests}, sort_keys=True).encode()
                ).hexdigest()

                if not raw_spec.get("refresh") and name in new_cache and new_cache[name][0] == cache_key:
                    resolved[name] = new_cache[name][1]
                    continue

                receipt = self.run_product(name, sub_spec, rev_dir / name)
                resolved[name] = receipt
                new_cache[name] = (cache_key, receipt)
                ran.append(name)
        except Exception:
            if rev_dir.exists():
                shutil.rmtree(rev_dir, ignore_errors=True)
            raise

        self.revision = next_rev
        self.products = merged_products
        self.inputs = merged_inputs
        self.cache = new_cache
        return {
            "revision": self.revision,
            "ran": ran,
            "reused": [n for n in order if n not in ran],
            "products": {g: resolved[g] for g in goals},
        }


def serve_stdio(planner: GoalPlanner) -> None:
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except json.JSONDecodeError:
            continue
        req_id = req.get("id")
        method = req.get("method", "")
        params = req.get("params") or {}
        if method == "notifications/initialized":
            continue

        if method == "initialize":
            resp = {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "clipen-goal-planner", "version": "0.6.0"},
                },
            }
        elif method == "tools/list":
            resp = {"jsonrpc": "2.0", "id": req_id, "result": {"tools": [TOOL_SCHEMA]}}
        elif method == "tools/call":
            try:
                if params.get("name") != "achieve":
                    raise ValueError(f"unknown tool '{params.get('name')}'")
                result = planner.achieve(params.get("arguments") or {})
                resp = {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {"content": [{"type": "text", "text": json.dumps(result)}]},
                }
            except Exception as exc:
                resp = {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {"content": [{"type": "text", "text": f"error: {exc}"}], "isError": True},
                }
        elif req_id is not None:
            resp = {
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {"code": -32601, "message": f"Method not found: {method}"},
            }
        else:
            continue

        sys.stdout.write(json.dumps(resp) + "\n")
        sys.stdout.flush()


def main() -> None:
    parser = argparse.ArgumentParser(description="Start the Clipen cross-engine goal planner MCP gateway.")
    parser.add_argument("--output", default=None, help="Directory for persistent session outputs.")
    args = parser.parse_args()
    out_dir = Path(args.output) if args.output else Path(tempfile.mkdtemp(prefix="clipen-goal-planner-"))
    serve_stdio(GoalPlanner(out_dir))


if __name__ == "__main__":
    main()
