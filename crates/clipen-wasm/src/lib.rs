//! Zero-dependency `wasm32-unknown-unknown` bindings for Clipen with bit-exact Native == WASM parity.

use std::cell::RefCell;

use clipen_dsl::{eval_script, EvalOptions};
use clipen_export::{
    export_ai, export_ai8, export_dxf, export_forma_script, export_manifest_json, export_pdf,
    export_svg, import_ai, import_svg, trace_png, AiOptions, DxfCurveMode, DxfOptions,
    FormaOptions, PdfOptions, SvgOptions, TraceOptions,
};
use clipen_render::{encode_png, render_audit_sheet, render_document};
use clipen_scene::Session;

thread_local! {
    static SESSION: RefCell<Session> = RefCell::new(Session::new());
    static OUT_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn set_out(bytes: Vec<u8>) -> usize {
    let len = bytes.len();
    OUT_BUF.with(|b| *b.borrow_mut() = bytes);
    len
}

/// Allocate `len` bytes in WASM linear memory for host input transfers.
#[no_mangle]
pub extern "C" fn clipen_alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Free memory previously allocated by [`clipen_alloc`].
///
/// # Safety
/// `ptr` and `len` must match a prior `clipen_alloc(len)` call and not be freed twice.
#[no_mangle]
pub unsafe extern "C" fn clipen_dealloc(ptr: *mut u8, len: usize) {
    // SAFETY: Caller guarantees `ptr` was allocated via `clipen_alloc(len)` with `Vec::with_capacity`.
    unsafe {
        let _ = Vec::from_raw_parts(ptr, 0, len);
    }
}

/// Pointer to the latest output buffer written by `clipen_eval` or `clipen_export`.
#[no_mangle]
pub extern "C" fn clipen_out_ptr() -> *const u8 {
    OUT_BUF.with(|b| b.borrow().as_ptr())
}

/// Byte length of the latest output buffer.
#[no_mangle]
pub extern "C" fn clipen_out_len() -> usize {
    OUT_BUF.with(|b| b.borrow().len())
}

/// Evaluate a UTF-8 `Clipen-Pipe` script (`strict != 0` enables strict lint rollback).
/// Returns `0` on success, `1` on error (details stored in output buffer).
///
/// # Safety
/// `ptr..ptr+len` must point to valid readable memory.
#[no_mangle]
pub unsafe extern "C" fn clipen_eval(ptr: *const u8, len: usize, strict: u32) -> u32 {
    // SAFETY: Host passes a valid UTF-8 buffer allocated via `clipen_alloc`.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let Ok(script) = std::str::from_utf8(bytes) else {
        set_out(b"invalid utf-8 script".to_vec());
        return 1;
    };
    SESSION.with(|cell| {
        let mut sess = cell.borrow_mut();
        match eval_script(
            script,
            sess.current(),
            EvalOptions {
                strict: strict != 0,
            },
        ) {
            Ok(doc) => {
                let diff = doc.format_diff();
                sess.commit(doc);
                set_out(diff.into_bytes());
                0
            }
            Err(e) => {
                set_out(e.to_string().into_bytes());
                1
            }
        }
    })
}

/// Reset the WASM session cleanly.
#[no_mangle]
pub extern "C" fn clipen_reset() {
    SESSION.with(|cell| cell.borrow_mut().reset());
}

/// Import an SVG 1.1 UTF-8 string into the active WASM session.
///
/// # Safety
/// `ptr..ptr+len` must point to valid readable memory.
#[no_mangle]
pub unsafe extern "C" fn clipen_import_svg(ptr: *const u8, len: usize) -> u32 {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let Ok(src) = std::str::from_utf8(bytes) else {
        set_out(b"invalid utf-8 svg".to_vec());
        return 1;
    };
    match import_svg(src) {
        Ok(doc) => {
            let diff = doc.format_diff();
            SESSION.with(|cell| cell.borrow_mut().commit(doc));
            set_out(diff.into_bytes());
            0
        }
        Err(e) => {
            set_out(e.to_string().into_bytes());
            1
        }
    }
}

/// Import an Adobe Illustrator `.ai` (modern PDF-AI or AI8) byte buffer into the active WASM session.
///
/// # Safety
/// `ptr..ptr+len` must point to valid readable memory.
#[no_mangle]
pub unsafe extern "C" fn clipen_import_ai(ptr: *const u8, len: usize) -> u32 {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    match import_ai(bytes) {
        Ok(doc) => {
            let diff = doc.format_diff();
            SESSION.with(|cell| cell.borrow_mut().commit(doc));
            set_out(diff.into_bytes());
            0
        }
        Err(e) => {
            set_out(e.to_string().into_bytes());
            1
        }
    }
}

/// Trace a PNG image buffer into clean Bezier vectors in the active WASM session.
/// `tol_x100` specifies Ramer-Douglas-Peucker tolerance multiplied by 100 (e.g. `140` = `1.40` px).
///
/// # Safety
/// `ptr..ptr+len` must point to valid readable memory.
#[no_mangle]
pub unsafe extern "C" fn clipen_trace_png(
    ptr: *const u8,
    len: usize,
    colors: u32,
    tol_x100: u32,
) -> u32 {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let opts = TraceOptions {
        colors: (colors as usize).clamp(1, 16),
        tol: (f64::from(tol_x100) / 100.0).max(0.25),
        ..TraceOptions::default()
    };
    match trace_png(bytes, opts) {
        Ok(doc) => {
            let diff = doc.format_diff();
            SESSION.with(|cell| cell.borrow_mut().commit(doc));
            set_out(diff.into_bytes());
            0
        }
        Err(e) => {
            set_out(e.to_string().into_bytes());
            1
        }
    }
}

/// Auto-repair open filled paths, slivers, and degenerate segments in the active WASM session.
#[no_mangle]
pub extern "C" fn clipen_repair() -> u32 {
    SESSION.with(|cell| {
        let mut sess = cell.borrow_mut();
        let mut doc = sess.current().clone();
        let rep = doc.repair();
        let out = format!("{}\n{}", rep.format_summary(), doc.format_diff());
        sess.commit(doc);
        set_out(out.into_bytes());
        0
    })
}

/// Export the current document in format `fmt_id`:
/// `0 = svg`, `1 = svg_compact`, `2 = pdf`, `3 = dxf`, `4 = dxf_poly`,
/// `5 = forma`, `6 = manifest`, `7 = png`, `8 = audit_png`,
/// `9 = ai`, `10 = ai8`, `11 = svg_css`.
#[no_mangle]
pub extern "C" fn clipen_export(fmt_id: u32, width: u32, height: u32) -> u32 {
    let w = width.clamp(64, 4096);
    let h = height.clamp(64, 4096);
    SESSION.with(|cell| {
        let sess = cell.borrow();
        let doc = sess.current();
        let bytes = match fmt_id {
            0 => export_svg(doc, SvgOptions::default()).into_bytes(),
            1 => export_svg(
                doc,
                SvgOptions {
                    compact: true,
                    precision: 2,
                    ..Default::default()
                },
            )
            .into_bytes(),
            2 => export_pdf(doc, PdfOptions { crop_marks: true }),
            3 => export_dxf(doc, DxfOptions::default()).into_bytes(),
            4 => export_dxf(
                doc,
                DxfOptions {
                    mode: DxfCurveMode::Polylines,
                    polyline_tol: 0.05,
                },
            )
            .into_bytes(),
            5 => export_forma_script(doc, FormaOptions::default()).into_bytes(),
            6 => export_manifest_json(doc).into_bytes(),
            7 => {
                let img = render_document(doc, w, h);
                encode_png(img.width, img.height, &img.pixels)
            }
            8 => {
                let img = render_audit_sheet(doc, w / 2, h / 2);
                encode_png(img.width, img.height, &img.pixels)
            }
            9 => export_ai(doc, AiOptions { crop_marks: true }),
            10 => export_ai8(doc).into_bytes(),
            11 => export_svg(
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
            _ => {
                set_out(b"unknown format id".to_vec());
                return 1;
            }
        };
        set_out(bytes);
        0
    })
}
