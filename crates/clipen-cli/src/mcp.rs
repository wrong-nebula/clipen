//! 4-Tool Stdio MCP Server (`eval`, `inspect`, `tx`, `export`; ~450 tokens).

use std::fs;
use std::io::{self, BufRead, Write};

use clipen_dsl::{eval_script, EvalOptions};
use clipen_export::{
    escape_json_str, export_ai, export_ai8, export_dxf, export_forma_script,
    export_manifest_json, export_pdf, export_svg, import_ai, import_svg, trace_png, AiOptions,
    DxfCurveMode, DxfOptions, FormaOptions, PdfOptions, SvgOptions, TraceOptions,
};
use clipen_render::{encode_png, render_audit_sheet, render_document};
use clipen_scene::Session;

use crate::json_rpc::{parse_json, JsonVal};

const TOOLS_LIST_JSON: &str = r#"{"tools":[{"name":"eval","description":"Evaluate Clipen-Pipe 2D vector code transactionally and return a compact spatial diff and lint status.","inputSchema":{"type":"object","properties":{"code":{"type":"string","description":"Clipen-Pipe script"},"strict":{"type":"boolean","description":"Auto-rollback on fatal lint errors"},"fix":{"type":"boolean","description":"Auto-repair open fills, slivers and zero-length segments"}},"required":["code"]}},{"name":"inspect","description":"Read current artboard invariants, bounding boxes, areas, perimeters, and lint report without mutating state.","inputSchema":{"type":"object","properties":{"format":{"type":"string","enum":["diff","json"]}}}},{"name":"tx","description":"Session control: checkpoint, rollback, undo, redo, reset, repair, import (.ai/.svg), trace (.png), or status.","inputSchema":{"type":"object","properties":{"action":{"type":"string","enum":["checkpoint","rollback","undo","redo","reset","repair","import","trace","status"]},"tag":{"type":"string"},"path":{"type":"string","description":"File path for import or trace"},"colors":{"type":"integer"},"tol":{"type":"number"}},"required":["action"]}},{"name":"export","description":"Export current document to svg, svg_compact, svg_css, ai, ai8, pdf, dxf, dxf_poly, forma, png, audit_png, or manifest.","inputSchema":{"type":"object","properties":{"format":{"type":"string","enum":["svg","svg_compact","svg_css","ai","ai8","pdf","dxf","dxf_poly","forma","png","audit_png","manifest"]},"path":{"type":"string","description":"Optional file path to write output"},"width":{"type":"integer"},"height":{"type":"integer"}},"required":["format"]}}]}"#;

pub fn run_mcp_stdio() -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut session = Session::new();

    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = parse_json(trimmed) else {
            continue;
        };
        let id = req.get("id").map_or_else(|| "null".to_owned(), JsonVal::to_json_raw);
        let method = req.get("method").and_then(JsonVal::as_str).unwrap_or("");

        // Notifications without id receive no response
        if req.get("id").is_none() {
            continue;
        }

        let resp = match method {
            "initialize" => format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{{\"tools\":{{}}}},\"serverInfo\":{{\"name\":\"clipen\",\"version\":\"{}\"}}}}}}",
                env!("CARGO_PKG_VERSION")
            ),
            "tools/list" => format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{TOOLS_LIST_JSON}}}"),
            "tools/call" => {
                let params = req.get("params");
                let tool = params.and_then(|p| p.get("name")).and_then(JsonVal::as_str).unwrap_or("");
                let args = params.and_then(|p| p.get("arguments"));
                let (text, is_err) = handle_tool_call(&mut session, tool, args);
                format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":{}}}],\"isError\":{is_err}}}}}",
                    escape_json_str(&text)
                )
            }
            _ => format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":-32601,\"message\":\"method not found\"}}}}"
            ),
        };
        writeln!(stdout, "{resp}")?;
        stdout.flush()?;
    }
    Ok(())
}

fn handle_tool_call(session: &mut Session, tool: &str, args: Option<&JsonVal>) -> (String, bool) {
    match tool {
        "eval" => {
            let Some(code) = args.and_then(|a| a.get("code")).and_then(JsonVal::as_str) else {
                return ("missing 'code'".to_owned(), true);
            };
            let strict = args
                .and_then(|a| a.get("strict"))
                .and_then(JsonVal::as_bool)
                .unwrap_or(false);
            let fix = args
                .and_then(|a| a.get("fix"))
                .and_then(JsonVal::as_bool)
                .unwrap_or(false);
            match eval_script(code, session.current(), EvalOptions { strict: strict && !fix }) {
                Ok(mut doc) => {
                    let mut out = String::new();
                    if fix {
                        let rep = doc.repair();
                        if rep.total_fixes() > 0 {
                            out.push_str(&rep.format_summary());
                            out.push('\n');
                        }
                    }
                    out.push_str(&doc.format_diff());
                    if strict && !doc.lint().is_clean() {
                        return (out, true);
                    }
                    session.commit(doc);
                    (out, false)
                }
                Err(e) => (e.to_string(), true),
            }
        }
        "inspect" => {
            let fmt = args
                .and_then(|a| a.get("format"))
                .and_then(JsonVal::as_str)
                .unwrap_or("diff");
            if fmt == "json" {
                (export_manifest_json(session.current()), false)
            } else {
                (session.current().format_diff(), false)
            }
        }
        "tx" => {
            let action = args
                .and_then(|a| a.get("action"))
                .and_then(JsonVal::as_str)
                .unwrap_or("status");
            let tag = args
                .and_then(|a| a.get("tag"))
                .and_then(JsonVal::as_str)
                .unwrap_or("default");
            match action {
                "checkpoint" => {
                    session.checkpoint(tag);
                    (format!("checkpoint '{tag}' saved ({})", session.status_line()), false)
                }
                "rollback" => match session.rollback(tag) {
                    Ok(()) => (format!("rolled back to '{tag}'\n{}", session.current().format_diff()), false),
                    Err(e) => (e.to_string(), true),
                },
                "undo" => match session.undo() {
                    Ok(()) => (format!("undo ok\n{}", session.current().format_diff()), false),
                    Err(e) => (e.to_string(), true),
                },
                "redo" => match session.redo() {
                    Ok(()) => (format!("redo ok\n{}", session.current().format_diff()), false),
                    Err(e) => (e.to_string(), true),
                },
                "reset" => {
                    session.reset();
                    ("session reset".to_owned(), false)
                }
                "repair" => {
                    let mut doc = session.current().clone();
                    let rep = doc.repair();
                    let out = format!("{}\n{}", rep.format_summary(), doc.format_diff());
                    session.commit(doc);
                    (out, false)
                }
                "import" | "trace" => {
                    let Some(path) = args.and_then(|a| a.get("path")).and_then(JsonVal::as_str) else {
                        return ("missing 'path' for import/trace".to_owned(), true);
                    };
                    let bytes = match fs::read(path) {
                        Ok(b) => b,
                        Err(e) => return (format!("failed reading {path}: {e}"), true),
                    };
                    let is_png = action == "trace" || bytes.starts_with(b"\x89PNG\r\n\x1a\n");
                    let is_svg = std::path::Path::new(path)
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
                        || String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).contains("<svg");
                    let res = if is_png {
                        let colors = args
                            .and_then(|a| a.get("colors"))
                            .and_then(JsonVal::as_f64)
                            .map_or(4, |v| (v as usize).clamp(1, 16));
                        let tol = args
                            .and_then(|a| a.get("tol"))
                            .and_then(JsonVal::as_f64)
                            .unwrap_or(1.4)
                            .max(0.25);
                        trace_png(&bytes, TraceOptions { colors, tol, ..TraceOptions::default() })
                            .map_err(|e| e.to_string())
                    } else if is_svg {
                        import_svg(&String::from_utf8_lossy(&bytes)).map_err(|e| e.to_string())
                    } else {
                        import_ai(&bytes).map_err(|e| e.to_string())
                    };
                    match res {
                        Ok(doc) => {
                            let diff = doc.format_diff();
                            session.commit(doc);
                            (diff, false)
                        }
                        Err(e) => (e, true),
                    }
                }
                _ => (session.status_line(), false),
            }
        }
        "export" => {
            let fmt = args
                .and_then(|a| a.get("format"))
                .and_then(JsonVal::as_str)
                .unwrap_or("svg");
            let path = args.and_then(|a| a.get("path")).and_then(JsonVal::as_str);
            let w = args
                .and_then(|a| a.get("width"))
                .and_then(JsonVal::as_f64)
                .map_or(800u32, |v| v.clamp(64.0, 4096.0) as u32);
            let h = args
                .and_then(|a| a.get("height"))
                .and_then(JsonVal::as_f64)
                .map_or(600u32, |v| v.clamp(64.0, 4096.0) as u32);
            let doc = session.current();
            let bytes: Vec<u8> = match fmt {
                "svg" => export_svg(doc, SvgOptions::default()).into_bytes(),
                "svg_compact" => export_svg(
                    doc,
                    SvgOptions {
                        compact: true,
                        precision: 2,
                        ..Default::default()
                    },
                )
                .into_bytes(),
                "svg_css" => export_svg(
                    doc,
                    SvgOptions {
                        compact: true,
                        precision: 2,
                        css_style_tag: true,
                        responsive: true,
                        include_swatches_css: true,
                    },
                )
                .into_bytes(),
                "ai" => export_ai(doc, AiOptions { crop_marks: true }),
                "ai8" => export_ai8(doc).into_bytes(),
                "pdf" => export_pdf(doc, PdfOptions { crop_marks: true }),
                "dxf" => export_dxf(doc, DxfOptions::default()).into_bytes(),
                "dxf_poly" => export_dxf(
                    doc,
                    DxfOptions {
                        mode: DxfCurveMode::Polylines,
                        polyline_tol: 0.05,
                    },
                )
                .into_bytes(),
                "forma" => export_forma_script(doc, FormaOptions::default()).into_bytes(),
                "manifest" => export_manifest_json(doc).into_bytes(),
                "png" => {
                    let img = render_document(doc, w, h);
                    encode_png(img.width, img.height, &img.pixels)
                }
                "audit_png" => {
                    let img = render_audit_sheet(doc, w / 2, h / 2);
                    encode_png(img.width, img.height, &img.pixels)
                }
                other => return (format!("unknown export format '{other}'"), true),
            };

            if let Some(p) = path {
                if let Err(e) = fs::write(p, &bytes) {
                    return (format!("failed writing {p}: {e}"), true);
                }
                (format!("wrote {} bytes ({fmt}) to {p}", bytes.len()), false)
            } else if matches!(
                fmt,
                "svg" | "svg_compact" | "svg_css" | "ai8" | "dxf" | "dxf_poly" | "forma" | "manifest"
            ) {
                (String::from_utf8_lossy(&bytes).into_owned(), false)
            } else {
                (
                    format!("binary format '{fmt}' ({} bytes) requires 'path' argument", bytes.len()),
                    true,
                )
            }
        }
        other => (format!("unknown tool '{other}'"), true),
    }
}
