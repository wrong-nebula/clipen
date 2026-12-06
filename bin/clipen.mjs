#!/usr/bin/env node
// Zero-install cross-platform Clipen CLI powered by pkg/clipen_wasm.wasm
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ClipenWasm } from "../pkg/clipen.mjs";

const VERSION = "0.6.0";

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
  console.log(`clipen ${VERSION} (WASM CLI) — Headless pure-Rust 2D / SVG / .ai / PNG-trace vector engine

USAGE:
  clipen eval [FLAGS] [-e CODE | FILE]   Evaluate Clipen-Pipe and export
  clipen import FILE.ai|svg [FLAGS]      Import .ai or .svg and export
  clipen trace FILE.png [FLAGS]          Trace PNG bitmap into Bezier vectors
  clipen repair FILE [FLAGS]             Auto-repair open fills, slivers & degenerate segs
  clipen --version                       Print version

FLAGS:
  --strict                               Fail on fatal lint errors
  --fix                                  Auto-repair geometry after eval/import
  --colors N                             Quantized colors for trace (default 4)
  --tol F                                Simplification tolerance for trace (default 1.4)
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
  const cmd = args[0];
  if (!["eval", "import", "repair", "trace"].includes(cmd)) {
    console.error(`Unknown subcommand '${cmd}'. Run 'clipen --help'.`);
    process.exit(2);
  }

  let strict = false;
  let autoFix = cmd === "repair";
  let colors = 4;
  let tol = 1.4;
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
    else if (a === "--fix") autoFix = true;
    else if (a === "--colors") colors = Number(args[++i]) || 4;
    else if (a === "--tol") tol = Number(args[++i]) || 1.4;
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

  const engine = await ClipenWasm.init();
  let diff = "";
  if (cmd === "eval") {
    const script = expr !== null ? expr : inputFile ? readFileSync(inputFile, "utf8") : await readStdin();
    diff = engine.eval(script, { strict: strict && !autoFix });
  } else {
    if (!inputFile) {
      console.error(`'${cmd}' requires an input file path.`);
      process.exit(2);
    }
    const raw = readFileSync(inputFile);
    const low = inputFile.toLowerCase();
    const isPng = cmd === "trace" || low.endsWith(".png") || (raw[0] === 0x89 && raw[1] === 0x50);
    const isClipen = low.endsWith(".clipen");
    const isSvg = low.endsWith(".svg") || raw.subarray(0, 512).toString("utf8").includes("<svg");
    if (isPng) {
      diff = engine.tracePng(raw, { colors, tol });
    } else if (isClipen) {
      diff = engine.eval(raw.toString("utf8"), { strict: false });
    } else if (isSvg) {
      diff = engine.importSvg(raw.toString("utf8"));
    } else {
      diff = engine.importAi(raw);
    }
  }
  if (autoFix) {
    diff = engine.repair();
  }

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
