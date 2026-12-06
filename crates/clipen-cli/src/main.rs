//! Clipen Native CLI + 4-Tool Stdio MCP Server.

mod json_rpc;
mod mcp;

use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process;

use clipen_dsl::{eval_script, EvalOptions, GBNF_GRAMMAR, SPEC_TEXT};
use clipen_export::{
    export_ai, export_ai8, export_dxf, export_forma_script, export_manifest_json, export_pdf,
    export_svg, import_ai, import_svg, trace_png, AiOptions, DxfCurveMode, DxfOptions,
    FormaOptions, PdfOptions, SvgOptions, TraceOptions,
};
use clipen_render::{encode_png, render_audit_sheet, render_document};
use clipen_scene::Document;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_help();
        return;
    }
    if args[0] == "-V" || args[0] == "--version" {
        println!("clipen {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let code = match args[0].as_str() {
        "spec" => {
            if args.iter().any(|a| a == "--gbnf") {
                print!("{GBNF_GRAMMAR}");
            } else {
                print!("{SPEC_TEXT}");
            }
            0
        }
        "mcp" => match mcp::run_mcp_stdio() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("mcp error: {e}");
                1
            }
        },
        "eval" | "inspect" | "lint" => run_eval_cmd(&args[0], &args[1..]),
        "import" => run_import_cmd(&args[1..], false, false),
        "repair" => run_import_cmd(&args[1..], true, false),
        "trace" => run_import_cmd(&args[1..], false, true),
        other => {
            eprintln!("unknown subcommand '{other}'. Run `clipen --help`.");
            2
        }
    };
    if code != 0 {
        process::exit(code);
    }
}

fn run_eval_cmd(cmd: &str, args: &[String]) -> i32 {
    let mut strict = cmd == "lint";
    let mut auto_fix = false;
    let mut expr: Option<String> = None;
    let mut input_file: Option<PathBuf> = None;
    let mut out_formats: Vec<String> = Vec::new();
    let mut out_dir = PathBuf::from(".");
    let mut svg_path: Option<PathBuf> = None;
    let mut ai_path: Option<PathBuf> = None;
    let mut ai8_path: Option<PathBuf> = None;
    let mut pdf_path: Option<PathBuf> = None;
    let mut dxf_path: Option<PathBuf> = None;
    let mut forma_path: Option<PathBuf> = None;
    let mut png_path: Option<PathBuf> = None;
    let mut audit_path: Option<PathBuf> = None;
    let mut width = 800u32;
    let mut height = 600u32;
    let mut compact_svg = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--strict" => strict = true,
            "--fix" => auto_fix = true,
            "--compact" => compact_svg = true,
            "-e" | "--expr" => {
                i += 1;
                expr = args.get(i).cloned();
            }
            "--out" => {
                i += 1;
                if let Some(s) = args.get(i) {
                    out_formats.extend(s.split(',').map(|p| p.trim().to_owned()));
                }
            }
            "--out-dir" => {
                i += 1;
                if let Some(s) = args.get(i) {
                    out_dir = PathBuf::from(s);
                }
            }
            "--svg" => {
                i += 1;
                svg_path = args.get(i).map(PathBuf::from);
            }
            "--ai" => {
                i += 1;
                ai_path = args.get(i).map(PathBuf::from);
            }
            "--ai8" => {
                i += 1;
                ai8_path = args.get(i).map(PathBuf::from);
            }
            "--pdf" => {
                i += 1;
                pdf_path = args.get(i).map(PathBuf::from);
            }
            "--dxf" => {
                i += 1;
                dxf_path = args.get(i).map(PathBuf::from);
            }
            "--forma" => {
                i += 1;
                forma_path = args.get(i).map(PathBuf::from);
            }
            "--png" => {
                i += 1;
                png_path = args.get(i).map(PathBuf::from);
            }
            "--audit" => {
                i += 1;
                audit_path = args.get(i).map(PathBuf::from);
            }
            "--size" => {
                i += 1;
                if let Some(sz) = args.get(i) {
                    if let Some((w, h)) = sz.split_once('x') {
                        width = w.parse().unwrap_or(width);
                        height = h.parse().unwrap_or(height);
                    }
                }
            }
            other if !other.starts_with('-') => {
                input_file = Some(PathBuf::from(other));
            }
            other => {
                eprintln!("unknown flag '{other}'");
                return 2;
            }
        }
        i += 1;
    }

    let script = if let Some(s) = expr {
        s
    } else if let Some(path) = input_file {
        match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("failed reading {}: {e}", path.display());
                return 1;
            }
        }
    } else {
        let mut buf = String::new();
        if let Err(e) = io::stdin().read_to_string(&mut buf) {
            eprintln!("failed reading stdin: {e}");
            return 1;
        }
        buf
    };

    let mut doc = match eval_script(&script, &Document::default(), EvalOptions { strict: strict && !auto_fix }) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if auto_fix {
        let rep = doc.repair();
        if rep.total_fixes() > 0 {
            println!("{}", rep.format_summary());
        }
        if strict && !doc.lint().is_clean() {
            print!("{}", doc.format_diff());
            return 1;
        }
    }

    if cmd == "inspect" {
        print!("{}", export_manifest_json(&doc));
        return 0;
    }

    if !out_formats.is_empty() {
        let _ = fs::create_dir_all(&out_dir);
        for fmt in &out_formats {
            let (filename, bytes) = match fmt.as_str() {
                "svg" => (
                    "output.svg",
                    export_svg(
                        &doc,
                        SvgOptions {
                            compact: compact_svg,
                            precision: 3,
                            ..Default::default()
                        },
                    )
                    .into_bytes(),
                ),
                "svg_compact" => (
                    "output.min.svg",
                    export_svg(
                        &doc,
                        SvgOptions {
                            compact: true,
                            precision: 2,
                            ..Default::default()
                        },
                    )
                    .into_bytes(),
                ),
                "svg_css" => (
                    "output.css.svg",
                    export_svg(
                        &doc,
                        SvgOptions {
                            compact: true,
                            precision: 2,
                            css_style_tag: true,
                            responsive: true,
                            include_swatches_css: true,
                        },
                    )
                    .into_bytes(),
                ),
                "ai" => ("output.ai", export_ai(&doc, AiOptions { crop_marks: true })),
                "ai8" => ("output.ai8.ai", export_ai8(&doc).into_bytes()),
                "pdf" => ("output.pdf", export_pdf(&doc, PdfOptions { crop_marks: true })),
                "dxf" => ("output.dxf", export_dxf(&doc, DxfOptions::default()).into_bytes()),
                "dxf_poly" => (
                    "output_poly.dxf",
                    export_dxf(
                        &doc,
                        DxfOptions {
                            mode: DxfCurveMode::Polylines,
                            polyline_tol: 0.05,
                        },
                    )
                    .into_bytes(),
                ),
                "forma" => (
                    "output.forma",
                    export_forma_script(&doc, FormaOptions::default()).into_bytes(),
                ),
                "manifest" => ("clipen_manifest.json", export_manifest_json(&doc).into_bytes()),
                "png" => {
                    let img = render_document(&doc, width, height);
                    ("preview.png", encode_png(img.width, img.height, &img.pixels))
                }
                "audit_png" => {
                    let img = render_audit_sheet(&doc, width / 2, height / 2);
                    ("audit_sheet.png", encode_png(img.width, img.height, &img.pixels))
                }
                other => {
                    eprintln!("unknown --out format '{other}'");
                    return 2;
                }
            };
            let dst = out_dir.join(filename);
            if let Err(e) = fs::write(&dst, bytes) {
                eprintln!("failed writing {}: {e}", dst.display());
                return 1;
            }
        }
    }

    if let Some(p) = svg_path {
        let s = export_svg(
            &doc,
            SvgOptions {
                compact: compact_svg,
                precision: 3,
                ..Default::default()
            },
        );
        if let Err(e) = fs::write(&p, s) {
            eprintln!("failed writing {}: {e}", p.display());
            return 1;
        }
    }
    if let Some(p) = ai_path {
        if let Err(e) = fs::write(&p, export_ai(&doc, AiOptions { crop_marks: true })) {
            eprintln!("failed writing {}: {e}", p.display());
            return 1;
        }
    }
    if let Some(p) = ai8_path {
        if let Err(e) = fs::write(&p, export_ai8(&doc)) {
            eprintln!("failed writing {}: {e}", p.display());
            return 1;
        }
    }
    if let Some(p) = pdf_path {
        if let Err(e) = fs::write(&p, export_pdf(&doc, PdfOptions { crop_marks: true })) {
            eprintln!("failed writing {}: {e}", p.display());
            return 1;
        }
    }
    if let Some(p) = dxf_path {
        if let Err(e) = fs::write(&p, export_dxf(&doc, DxfOptions::default())) {
            eprintln!("failed writing {}: {e}", p.display());
            return 1;
        }
    }
    if let Some(p) = forma_path {
        if let Err(e) = fs::write(&p, export_forma_script(&doc, FormaOptions::default())) {
            eprintln!("failed writing {}: {e}", p.display());
            return 1;
        }
    }
    if let Some(p) = png_path {
        let img = render_document(&doc, width, height);
        if let Err(e) = fs::write(&p, encode_png(img.width, img.height, &img.pixels)) {
            eprintln!("failed writing {}: {e}", p.display());
            return 1;
        }
    }
    if let Some(p) = audit_path {
        let img = render_audit_sheet(&doc, width / 2, height / 2);
        if let Err(e) = fs::write(&p, encode_png(img.width, img.height, &img.pixels)) {
            eprintln!("failed writing {}: {e}", p.display());
            return 1;
        }
    }

    print!("{}", doc.format_diff());
    0
}

fn run_import_cmd(args: &[String], force_repair: bool, is_trace: bool) -> i32 {
    let Some(src_path) = args.first() else {
        eprintln!("usage: clipen import|repair|trace <file.ai|file.svg|file.png|file.clipen> [--fix] [--colors N] [--tol F] [--svg|--ai|--ai8|--pdf|--dxf|--forma|--png|--audit OUT] [--out LIST --out-dir DIR]");
        return 2;
    };
    let bytes = match fs::read(src_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("failed reading {src_path}: {e}");
            return 1;
        }
    };
    let ext = std::path::Path::new(src_path).extension();
    let is_png = is_trace
        || ext.is_some_and(|e| e.eq_ignore_ascii_case("png"))
        || bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    let is_clipen = ext.is_some_and(|e| e.eq_ignore_ascii_case("clipen"));
    let is_svg = ext.is_some_and(|e| e.eq_ignore_ascii_case("svg"))
        || String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).contains("<svg");
    let mut trace_opts = TraceOptions::default();
    for w in args.windows(2) {
        if w[0] == "--colors" {
            if let Ok(n) = w[1].parse::<usize>() {
                trace_opts.colors = n.clamp(1, 16);
            }
        } else if w[0] == "--tol" {
            if let Ok(t) = w[1].parse::<f64>() {
                trace_opts.tol = t.max(0.25);
            }
        }
    }
    let mut doc = if is_png {
        match trace_png(&bytes, trace_opts) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("trace error: {e}");
                return 1;
            }
        }
    } else if is_clipen {
        match eval_script(
            &String::from_utf8_lossy(&bytes),
            &Document::default(),
            EvalOptions { strict: false },
        ) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("eval error: {e}");
                return 1;
            }
        }
    } else if is_svg {
        match import_svg(&String::from_utf8_lossy(&bytes)) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("import error: {e}");
                return 1;
            }
        }
    } else {
        match import_ai(&bytes) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("import error: {e}");
                return 1;
            }
        }
    };
    let do_fix = force_repair || args.iter().any(|a| a == "--fix");
    if do_fix {
        let rep = doc.repair();
        println!("{}", rep.format_summary());
    }
    let mut out_formats: Vec<String> = Vec::new();
    let mut out_dir = PathBuf::from(".");
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                if let Some(s) = args.get(i) {
                    out_formats.extend(s.split(',').map(|p| p.trim().to_owned()));
                }
            }
            "--out-dir" => {
                i += 1;
                if let Some(s) = args.get(i) {
                    out_dir = PathBuf::from(s);
                }
            }
            "--svg" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    let _ = fs::write(p, export_svg(&doc, SvgOptions::default()));
                }
            }
            "--ai" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    let _ = fs::write(p, export_ai(&doc, AiOptions { crop_marks: true }));
                }
            }
            "--pdf" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    let _ = fs::write(p, export_pdf(&doc, PdfOptions { crop_marks: true }));
                }
            }
            "--dxf" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    let _ = fs::write(p, export_dxf(&doc, DxfOptions::default()));
                }
            }
            "--forma" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    let _ = fs::write(p, export_forma_script(&doc, FormaOptions::default()));
                }
            }
            "--png" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    let img = render_document(&doc, 800, 600);
                    let _ = fs::write(p, encode_png(img.width, img.height, &img.pixels));
                }
            }
            "--audit" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    let img = render_audit_sheet(&doc, 400, 300);
                    let _ = fs::write(p, encode_png(img.width, img.height, &img.pixels));
                }
            }
            _ => {}
        }
        i += 1;
    }
    if !out_formats.is_empty() {
        let _ = fs::create_dir_all(&out_dir);
        for fmt in &out_formats {
            let (name, data): (&str, Vec<u8>) = match fmt.as_str() {
                "svg" => ("imported.svg", export_svg(&doc, SvgOptions::default()).into_bytes()),
                "svg_css" => (
                    "imported_css.svg",
                    export_svg(
                        &doc,
                        SvgOptions {
                            compact: true,
                            precision: 2,
                            css_style_tag: true,
                            responsive: true,
                            include_swatches_css: true,
                        },
                    )
                    .into_bytes(),
                ),
                "dxf" => ("imported.dxf", export_dxf(&doc, DxfOptions::default()).into_bytes()),
                "forma" => (
                    "imported.forma",
                    export_forma_script(&doc, FormaOptions::default()).into_bytes(),
                ),
                "png" => {
                    let img = render_document(&doc, 800, 600);
                    ("imported.png", encode_png(img.width, img.height, &img.pixels))
                }
                "audit_png" => {
                    let img = render_audit_sheet(&doc, 400, 300);
                    ("imported_audit.png", encode_png(img.width, img.height, &img.pixels))
                }
                _ => continue,
            };
            let _ = fs::write(out_dir.join(name), data);
        }
    }
    print!("{}", doc.format_diff());
    0
}

fn print_help() {
    println!(
        concat!(
            "clipen ",
            env!("CARGO_PKG_VERSION"),
            " — Headless pure-Rust 2D/SVG/AI vector CAD & illustration engine\n\n\
         USAGE:\n  \
           clipen spec [--gbnf]                   Print compact DSL spec or GBNF grammar\n  \
           clipen eval [FLAGS] [-e CODE | FILE]   Evaluate Clipen-Pipe and export\n  \
           clipen import FILE.ai|svg [--fix] [--svg|--ai|--dxf|--forma|--png OUT]  Import .ai or .svg\n  \
           clipen trace FILE.png [--colors N] [--tol F] [--svg|--ai|--forma|--png OUT]  Trace PNG to Bezier vectors\n  \
           clipen repair FILE [--svg|--ai|--pdf|--png OUT]        Auto-repair open fills & slivers\n  \
           clipen inspect [-e CODE | FILE]        Emit JSON geometric manifest\n  \
           clipen lint [-e CODE | FILE]           Run strict geometric lint check\n  \
           clipen mcp                             Run 4-tool stdio MCP server\n\n\
         EVAL FLAGS:\n  \
           --strict                               Fail on fatal lint errors\n  \
           --fix                                  Auto-repair open fills, slivers & zero-length segs\n  \
           --compact                              Emit SVGO-compact SVG\n  \
           --out svg,svg_compact,svg_css,ai,ai8,pdf,dxf,dxf_poly,forma,png,audit_png,manifest\n  \
           --out-dir DIR                          Output directory for --out\n  \
           --svg | --ai | --ai8 | --pdf | --dxf | --forma | --png | --audit PATH\n  \
           --size WxH                             Raster size (default 800x600)"
        )
    );
}
