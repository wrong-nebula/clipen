#!/usr/bin/env node
// Zero-install cross-platform Clipen CLI powered by pkg/clipen_wasm.wasm
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ClipenWasm } from "../pkg/clipen.mjs";

const VERSION = "0.4.0";

const FMT_FILENAMES = {
  svg: "output.svg",
  svg_compact: "output.min.svg",
  svg_css: "output.css.svg",
  ai: "output.ai",
  ai8: "output.ai8.ai",
  pdf: "output.pdf",
  dxf: "output.dxf",
  dxf_poly: "output_poly.dxf",
  forma: "output.forma",
  manifest: "clipen_manifest.json",
  png: "preview.png",
  audit_png: "audit_sheet.png",
};

function printHelp() {
  console.log(`clipen ${VERSION} (WASM CLI) — Headless pure-Rust 2D / SVG / .ai vector engine

USAGE:
  clipen eval [FLAGS] [-e CODE | FILE]   Evaluate Clipen-Pipe and export
  clipen --version                       Print version

FLAGS:
  --strict                               Fail on fatal lint errors
  --out svg,svg_css,ai,ai8,pdf,dxf,forma,png,audit_png,manifest
  --out-dir DIR                          Output directory for --out
  --svg | --ai | --ai8 | --pdf | --dxf | --forma | --png | --audit PATH
  --size WxH                             Raster size (default 800x600)`);
}

async function readStdin() {
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  return Buffer.concat(chunks).toString("utf8");
}

async function main() {
  const args = process.argv.slice(2);
  if (args.length === 0 || args[0] === "-h" || args[0] === "--help") {
    printHelp();
    return;
  }
  if (args[0] === "-V" || args[0] === "--version") {
    console.log(`clipen ${VERSION} (wasm)`);
    return;
  }
  if (args[0] !== "eval") {
    console.error(`Unknown subcommand '${args[0]}'. Use 'eval' or run the native binary for 'spec'/'import'/'mcp'.`);
    process.exit(2);
  }

  let strict = false;
  let expr = null;
  let inputFile = null;
  let outDir = ".";
  const outFormats = [];
  const direct = [];
  let width = 800;
  let height = 600;

  for (let i = 1; i < args.length; i++) {
    const a = args[i];
    if (a === "--strict") strict = true;
    else if (a === "-e" || a === "--expr") expr = args[++i];
    else if (a === "--out") outFormats.push(...args[++i].split(",").map((s) => s.trim()).filter(Boolean));
    else if (a === "--out-dir") outDir = args[++i];
    else if (a === "--svg") direct.push(["svg", args[++i]]);
    else if (a === "--svg-css") direct.push(["svg_css", args[++i]]);
    else if (a === "--ai") direct.push(["ai", args[++i]]);
    else if (a === "--ai8") direct.push(["ai8", args[++i]]);
    else if (a === "--pdf") direct.push(["pdf", args[++i]]);
    else if (a === "--dxf") direct.push(["dxf", args[++i]]);
    else if (a === "--forma") direct.push(["forma", args[++i]]);
    else if (a === "--png") direct.push(["png", args[++i]]);
    else if (a === "--audit") direct.push(["audit_png", args[++i]]);
    else if (a === "--size") {
      const [w, h] = args[++i].split("x").map(Number);
      if (w > 0 && h > 0) { width = w; height = h; }
    } else if (!a.startsWith("-")) {
      inputFile = a;
    } else {
      console.error(`Unknown flag '${a}'`);
      process.exit(2);
    }
  }

  const script = expr !== null ? expr : inputFile ? readFileSync(inputFile, "utf8") : await readStdin();
  const engine = await ClipenWasm.init();
  const diff = engine.eval(script, { strict });

  if (outFormats.length > 0) {
    mkdirSync(outDir, { recursive: true });
    for (const fmt of outFormats) {
      const fname = FMT_FILENAMES[fmt];
      if (!fname) {
        console.error(`Unknown --out format '${fmt}'`);
        process.exit(2);
      }
      writeFileSync(join(outDir, fname), engine.exportBytes(fmt, { width, height }));
    }
  }
  for (const [fmt, path] of direct) {
    writeFileSync(path, engine.exportBytes(fmt, { width, height }));
  }

  process.stdout.write(diff);
}

main().catch((err) => {
  console.error(err.message ?? String(err));
  process.exit(1);
});
