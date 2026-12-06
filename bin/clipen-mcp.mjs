#!/usr/bin/env node
// Zero-install 4-tool stdio MCP server powered by pkg/clipen_wasm.wasm
import { writeFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { ClipenWasm } from "../pkg/clipen.mjs";

const TOOLS = [
  {
    name: "eval",
    description: "Evaluate Clipen-Pipe 2D/SVG/.ai vector script and return compact spatial diff + lint.",
    inputSchema: {
      type: "object",
      properties: {
        code: { type: "string", description: "Clipen-Pipe source code" },
        strict: { type: "boolean", description: "Reject fatal lint errors (SI/OPEN_FILL/SLIVER)" },
      },
      required: ["code"],
    },
  },
  {
    name: "inspect",
    description: "Return JSON geometric manifest of current Clipen document.",
    inputSchema: { type: "object", properties: {} },
  },
  {
    name: "tx",
    description: "Session control: reset current document state.",
    inputSchema: {
      type: "object",
      properties: { action: { type: "string", enum: ["reset", "status"] } },
      required: ["action"],
    },
  },
  {
    name: "export",
    description: "Export current document to svg, svg_compact, svg_css, ai, ai8, pdf, dxf, dxf_poly, forma, manifest, png, or audit_png.",
    inputSchema: {
      type: "object",
      properties: {
        format: { type: "string" },
        path: { type: "string", description: "Optional output file path on disk" },
        width: { type: "integer" },
        height: { type: "integer" },
      },
      required: ["format"],
    },
  },
];

function send(msg) {
  process.stdout.write(`${JSON.stringify(msg)}\n`);
}

async function main() {
  const engine = await ClipenWasm.init();
  const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });

  for await (const line of rl) {
    if (!line.trim()) continue;
    let req;
    try {
      req = JSON.parse(line);
    } catch {
      continue;
    }
    const { id, method, params = {} } = req;
    if (method === "notifications/initialized") continue;

    if (method === "initialize") {
      send({
        jsonrpc: "2.0",
        id,
        result: {
          protocolVersion: "2024-11-05",
          capabilities: { tools: {} },
          serverInfo: { name: "clipen-wasm-mcp", version: "0.4.0" },
        },
      });
    } else if (method === "tools/list") {
      send({ jsonrpc: "2.0", id, result: { tools: TOOLS } });
    } else if (method === "tools/call") {
      const { name, arguments: args = {} } = params;
      try {
        let text = "";
        if (name === "eval") {
          text = engine.eval(String(args.code ?? ""), { strict: Boolean(args.strict) });
        } else if (name === "inspect") {
          text = engine.exportText("manifest");
        } else if (name === "tx") {
          if (args.action === "reset") {
            engine.reset();
            text = "OK reset";
          } else {
            text = "OK active";
          }
        } else if (name === "export") {
          const fmt = String(args.format ?? "svg");
          const w = Number(args.width ?? 800);
          const h = Number(args.height ?? 600);
          const bytes = engine.exportBytes(fmt, { width: w, height: h });
          if (args.path) {
            writeFileSync(String(args.path), bytes);
            text = `Wrote ${bytes.length} bytes (${fmt}) to ${args.path}`;
          } else if (fmt === "png" || fmt === "audit_png" || fmt === "pdf" || fmt === "ai") {
            text = Buffer.from(bytes).toString("base64");
          } else {
            text = new TextDecoder().decode(bytes);
          }
        } else {
          throw new Error(`Unknown tool: ${name}`);
        }
        send({
          jsonrpc: "2.0",
          id,
          result: { content: [{ type: "text", text }] },
        });
      } catch (err) {
        send({
          jsonrpc: "2.0",
          id,
          result: { content: [{ type: "text", text: `error: ${err.message ?? String(err)}` }], isError: true },
        });
      }
    } else if (id !== undefined) {
      send({ jsonrpc: "2.0", id, error: { code: -32601, message: `Method not found: ${method}` } });
    }
  }
}

main();
