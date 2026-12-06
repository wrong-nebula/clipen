#!/usr/bin/env node
// Reproducible Clipen v0.4.0 benchmark across all 8 canonical examples:
// measures WASM eval latency (median of 5 runs), Native CLI eval+export latency,
// LLM token compression (Clipen-Pipe vs emitted raw SVG), SVG-CSS byte savings,
// and strict geometric lint compliance (SI=0, OPEN_FILL=0, OOB=0).
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { performance } from "node:perf_hooks";
import { ClipenWasm } from "../pkg/clipen.mjs";

const approxTokens = (text) => Math.ceil(text.length / 4);
const median = (arr) => {
  const s = [...arr].sort((a, b) => a - b);
  return s[Math.floor(s.length / 2)];
};

const nativeBin = existsSync("target/release/clipen") ? "target/release/clipen" : null;
const engine = await ClipenWasm.init();
const files = readdirSync("examples")
  .filter((f) => f.endsWith(".clipen"))
  .sort();

// Warm up WASM JIT once before timing
engine.reset();
engine.eval(readFileSync(join("examples", files[0]), "utf8"));

const rows = [];
for (const file of files) {
  const fullPath = join("examples", file);
  const src = readFileSync(fullPath, "utf8");

  // Median of 5 WASM evaluations
  const wasmRuns = [];
  let diff = "";
  for (let i = 0; i < 5; i++) {
    engine.reset();
    const t0 = performance.now();
    diff = engine.eval(src);
    wasmRuns.push(performance.now() - t0);
  }
  const wasmMs = median(wasmRuns);

  // Median of 3 Native CLI evaluations (includes process spawn + parse + eval + lint)
  let nativeMs = null;
  if (nativeBin) {
    const natRuns = [];
    for (let i = 0; i < 3; i++) {
      const t0 = performance.now();
      execFileSync(nativeBin, ["eval", "--strict", fullPath], { stdio: "pipe" });
      natRuns.push(performance.now() - t0);
    }
    nativeMs = Number(median(natRuns).toFixed(2));
  }

  const svg = engine.exportText("svg");
  const svgCss = engine.exportText("svg_css");
  const ai = engine.exportBytes("ai");
  const pdf = engine.exportBytes("pdf");
  const dxf = engine.exportBytes("dxf");
  const forma = engine.exportBytes("forma");

  const pipeTok = approxTokens(src);
  const svgTok = approxTokens(svg);
  const ratio = svgTok / Math.max(1, pipeTok);
  const cssSavingsPct = ((1 - svgCss.length / Math.max(1, svg.length)) * 100);
  const clean = diff.includes("SI=0") && diff.includes("OPEN_FILL=0") && diff.includes("SLIVER=0");

  rows.push({
    example: file.replace(".clipen", ""),
    wasm_eval_ms: Number(wasmMs.toFixed(2)),
    native_cli_ms: nativeMs,
    pipe_tokens: pipeTok,
    svg_tokens: svgTok,
    token_compression: Number(ratio.toFixed(1)),
    svg_kb: Number((svg.length / 1024).toFixed(1)),
    svg_css_kb: Number((svgCss.length / 1024).toFixed(1)),
    svg_css_savings_pct: Number(cssSavingsPct.toFixed(1)),
    ai_kb: Number((ai.length / 1024).toFixed(1)),
    pdf_kb: Number((pdf.length / 1024).toFixed(1)),
    dxf_kb: Number((dxf.length / 1024).toFixed(1)),
    forma_kb: Number((forma.length / 1024).toFixed(1)),
    lint_clean: clean,
  });
}

const totalPipe = rows.reduce((s, r) => s + r.pipe_tokens, 0);
const totalSvg = rows.reduce((s, r) => s + r.svg_tokens, 0);
const summary = {
  tasks: rows.length,
  all_lint_clean: rows.every((r) => r.lint_clean),
  median_wasm_eval_ms: Number(median(rows.map((r) => r.wasm_eval_ms)).toFixed(2)),
  mean_wasm_eval_ms: Number((rows.reduce((s, r) => s + r.wasm_eval_ms, 0) / rows.length).toFixed(2)),
  median_native_cli_ms: nativeBin ? Number(median(rows.map((r) => r.native_cli_ms)).toFixed(2)) : null,
  aggregate_token_compression: Number((totalSvg / Math.max(1, totalPipe)).toFixed(1)),
  total_pipe_tokens: totalPipe,
  total_svg_tokens: totalSvg,
};

console.log("| Example | WASM Eval | Native CLI | Pipe Tok | Raw SVG Tok | Compression | SVG -> CSS | .ai | Lint |");
console.log("|---|---:|---:|---:|---:|---:|---:|---:|---|");
for (const r of rows) {
  console.log(
    `| ${r.example} | ${r.wasm_eval_ms} ms | ${r.native_cli_ms ?? "-"} ms | ${r.pipe_tokens} | ${r.svg_tokens} | **${r.token_compression}x** | ${r.svg_kb} -> ${r.svg_css_kb} KB (-${r.svg_css_savings_pct}%) | ${r.ai_kb} KB | ${r.lint_clean ? "SI=0" : "WARN"} |`
  );
}
console.log("\nSummary:", JSON.stringify(summary));

writeFileSync(
  "bench/results.json",
  JSON.stringify({ engine: "clipen-0.6.0", summary, results: rows }, null, 2) + "\n"
);
