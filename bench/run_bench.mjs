#!/usr/bin/env node
// Reproducible Clipen benchmark: measures WASM eval latency, token compression
// (Clipen-Pipe vs emitted SVG), and output byte sizes across all 6 showcase examples.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { performance } from "node:perf_hooks";
import { ClipenWasm } from "../pkg/clipen.mjs";

const approxTokens = (text) => Math.ceil(text.length / 4);

const engine = await ClipenWasm.init();
const files = readdirSync("examples")
  .filter((f) => f.endsWith(".clipen"))
  .sort();

const rows = [];
for (const file of files) {
  const src = readFileSync(join("examples", file), "utf8");
  engine.reset();
  const t0 = performance.now();
  const diff = engine.eval(src);
  const evalMs = performance.now() - t0;

  const svg = engine.exportText("svg");
  const svgCss = engine.exportText("svg_css");
  const ai = engine.exportBytes("ai");
  const pdf = engine.exportBytes("pdf");
  const dxf = engine.exportBytes("dxf");
  const forma = engine.exportBytes("forma");

  const pipeTok = approxTokens(src);
  const svgTok = approxTokens(svg);
  const ratio = svgTok / Math.max(1, pipeTok);
  const clean = diff.includes("SI=0") && diff.includes("OPEN_FILL=0");

  rows.push({
    example: file.replace(".clipen", ""),
    eval_ms: Number(evalMs.toFixed(2)),
    pipe_tokens: pipeTok,
    svg_tokens: svgTok,
    token_reduction: `${ratio.toFixed(1)}x`,
    svg_css_kb: Number((svgCss.length / 1024).toFixed(1)),
    ai_kb: Number((ai.length / 1024).toFixed(1)),
    pdf_kb: Number((pdf.length / 1024).toFixed(1)),
    dxf_kb: Number((dxf.length / 1024).toFixed(1)),
    forma_kb: Number((forma.length / 1024).toFixed(1)),
    lint_clean: clean,
  });
}

console.log("| Example | WASM Eval | Pipe Tok | Raw SVG Tok | Compression | SVG-CSS | .ai (Shading) | Lint |");
console.log("|---|---:|---:|---:|---:|---:|---:|---|");
for (const r of rows) {
  console.log(
    `| ${r.example} | ${r.eval_ms} ms | ${r.pipe_tokens} | ${r.svg_tokens} | **${r.token_reduction}** | ${r.svg_css_kb} KB | ${r.ai_kb} KB | ${r.lint_clean ? "SI=0" : "WARN"} |`
  );
}

writeFileSync("bench/results.json", JSON.stringify({ engine: "clipen-0.3.0-wasm", results: rows }, null, 2) + "\n");
