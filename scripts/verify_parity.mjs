#!/usr/bin/env node
// Verifies bit-exact SHA-256 parity between Native CLI (`target/release/clipen`)
// and zero-dependency WebAssembly (`pkg/clipen_wasm.wasm`) across SVG, PDF, DXF, Forma, Manifest, and PNG.

import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ClipenWasm } from "../pkg/clipen.mjs";

const sha256 = (buf) => createHash("sha256").update(buf).digest("hex");

const SCRIPT = `
artboard(w=320, h=200, units="mm", bleed=2, bg="#0f172a");
seed(42);
plate = rect(140, 90, at=(25, 25))
      | fillet(all, 14, shape="g2")
      | diff(circle(10), at=[(55, 70), (135, 70)])
      | fill("#1e293b")
      | stroke("#38bdf8", width=1.2)
arc_c = conic((190, 100), (295, 100), (242, 20), rho=0.5) | stroke("#fbbf24", width=1.4)
ribbon = curve_through([(25, 155), (75, 130), (125, 175), (175, 145)])
       | offset(4, join="round", bothsides=true, capends=true)
       | fill("#34d399")
lbl = text("CLIPEN", size=12, at=(200, 165), outlines=true) | fill("#f8fafc") | no_stroke()
`;

const tmp = mkdtempSync(join(tmpdir(), "clipen-parity-"));
try {
  const t0 = performance.now();
  execFileSync(
    "./target/release/clipen",
    [
      "eval",
      "-e",
      SCRIPT,
      "--out",
      "svg,svg_compact,svg_css,ai,ai8,pdf,dxf,forma,manifest,png,audit_png",
      "--out-dir",
      tmp,
      "--size",
      "320x200",
    ],
    { stdio: "pipe" }
  );
  const nativeMs = performance.now() - t0;

  const wasm = await ClipenWasm.init();
  const t1 = performance.now();
  wasm.eval(SCRIPT);
  const wasmMs = performance.now() - t1;

  const checks = [
    ["svg", "output.svg"],
    ["svg_compact", "output.min.svg"],
    ["svg_css", "output.css.svg"],
    ["ai", "output.ai"],
    ["ai8", "output.ai8.ai"],
    ["pdf", "output.pdf"],
    ["dxf", "output.dxf"],
    ["forma", "output.forma"],
    ["manifest", "clipen_manifest.json"],
    ["png", "preview.png"],
    ["audit_png", "audit_sheet.png"],
  ];

  let allOk = true;
  for (const [fmt, file] of checks) {
    const natBytes = readFileSync(join(tmp, file));
    const wasmBytes = wasm.exportBytes(fmt, { width: 320, height: 200 });
    const hNat = sha256(natBytes);
    const hWasm = sha256(wasmBytes);
    const match = hNat === hWasm;
    console.log(
      `${match ? "PASS" : "FAIL"}  ${fmt.padEnd(12)}  ${String(natBytes.length).padStart(7)}B  sha256=${hNat.slice(0, 16)}`
    );
    if (!match) {
      allOk = false;
      console.error(`  native=${hNat}\n  wasm  =${hWasm}`);
    }
  }
  console.log(`\nTiming: native(all 8 exports)=${nativeMs.toFixed(2)}ms  wasm(eval)=${wasmMs.toFixed(2)}ms`);
  if (!allOk) process.exit(1);
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
