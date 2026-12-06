// Smoke test for @wrong-nebula/clipen ESM WASM library, CLI, and stdio MCP server.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { ClipenWasm } from "../pkg/clipen.mjs";

const engine = await ClipenWasm.init();
const diff = engine.eval(
  `artboard(w=200, h=120, units="mm", bg="#0d1322");
   card = rect(140, 80, at=(30, 20))
        | fillet(all, 14, shape="inverted")
        | fill(linear((30, 20), (170, 100), "#38bdf8", "#a855f7", interp="perceptual"));`,
  { strict: true }
);
assert.match(diff, /^OK /);
assert.match(diff, /SI=0/);

const svgCss = engine.exportText("svg_css");
assert.ok(svgCss.includes("<style>"));

const aiBytes = engine.exportBytes("ai");
const aiStr = new TextDecoder().decode(aiBytes);
assert.ok(aiStr.includes("application/vnd.adobe.illustrator"));
assert.ok(aiStr.includes("/ShadingType 2"));

const pngBytes = engine.exportBytes("png", { width: 160, height: 96 });
assert.equal(pngBytes[0], 0x89);
assert.equal(pngBytes[1], 0x50);

// Test WASM importSvg, importAi, tracePng, and repair parity
const impSvgDiff = engine.importSvg(svgCss);
assert.match(impSvgDiff, /^OK /);
const impAiDiff = engine.importAi(aiBytes);
assert.match(impAiDiff, /^OK /);
const traceDiff = engine.tracePng(pngBytes, { colors: 3, tol: 1.2 });
assert.match(traceDiff, /^OK /);
assert.match(traceDiff, /SI=0/);
const repOut = engine.repair();
assert.match(repOut, /^REPAIR /);

// Test WASM CLI wrapper
const cliRes = spawnSync(process.execPath, ["bin/clipen.mjs", "eval", "--strict", "-e", 'c = circle(20, at=(40, 40)) | fill("#38bdf8")'], {
  encoding: "utf8",
});
assert.equal(cliRes.status, 0, cliRes.stderr);
assert.match(cliRes.stdout, /^OK /);

// Test WASM MCP stdio wrapper (incl. tx repair)
const mcpInput = [
  JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} }),
  JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list", params: {} }),
  JSON.stringify({ jsonrpc: "2.0", id: 3, method: "tools/call", params: { name: "eval", arguments: { code: 'r = rect(40, 20, at=(10, 10)) | fill("#76e891")', strict: true } } }),
  JSON.stringify({ jsonrpc: "2.0", id: 4, method: "tools/call", params: { name: "tx", arguments: { action: "repair" } } }),
  JSON.stringify({ jsonrpc: "2.0", id: 5, method: "tools/call", params: { name: "export", arguments: { format: "svg_css" } } }),
].join("\n") + "\n";
const mcpRes = spawnSync(process.execPath, ["bin/clipen-mcp.mjs"], { input: mcpInput, encoding: "utf8" });
assert.equal(mcpRes.status, 0, mcpRes.stderr);
const lines = mcpRes.stdout.trim().split("\n").map((l) => JSON.parse(l));
assert.equal(lines.length, 5);
assert.equal(lines[1].result.tools.length, 4);
assert.match(lines[2].result.content[0].text, /^OK /);
assert.match(lines[3].result.content[0].text, /^REPAIR /);
assert.ok(lines[4].result.content[0].text.includes("<svg"));

console.log("PASS npm_smoke.mjs (WASM API + import/trace/repair + bin/clipen.mjs + bin/clipen-mcp.mjs)");
