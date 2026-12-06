// Zero-dependency ESM loader for clipen_wasm.wasm (Node.js & Browser)
const FORMAT_IDS = {
  svg: 0,
  svg_compact: 1,
  pdf: 2,
  dxf: 3,
  dxf_poly: 4,
  forma: 5,
  manifest: 6,
  png: 7,
  audit_png: 8,
  ai: 9,
  ai8: 10,
  svg_css: 11,
};

const enc = new TextEncoder();
const dec = new TextDecoder();

export class ClipenWasm {
  constructor(instance) {
    this._exp = instance.exports;
  }

  static async init(wasmSource) {
    let bytes;
    if (wasmSource instanceof Uint8Array || wasmSource instanceof ArrayBuffer) {
      bytes = wasmSource;
    } else if (typeof process !== "undefined" && process.versions?.node) {
      const { readFile } = await import("node:fs/promises");
      const url = wasmSource ?? new URL("./clipen_wasm.wasm", import.meta.url);
      bytes = await readFile(url);
    } else {
      const url = wasmSource ?? new URL("./clipen_wasm.wasm", import.meta.url);
      const res = await fetch(url);
      bytes = await res.arrayBuffer();
    }
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new ClipenWasm(instance);
  }

  _readOut() {
    const ptr = this._exp.clipen_out_ptr();
    const len = this._exp.clipen_out_len();
    return new Uint8Array(this._exp.memory.buffer, ptr, len).slice();
  }

  reset() {
    this._exp.clipen_reset();
  }

  _passBytes(data, fn) {
    const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
    const ptr = this._exp.clipen_alloc(bytes.length);
    new Uint8Array(this._exp.memory.buffer, ptr, bytes.length).set(bytes);
    const rc = fn(ptr, bytes.length);
    this._exp.clipen_dealloc(ptr, bytes.length);
    const out = dec.decode(this._readOut());
    if (rc !== 0) {
      throw new Error(out);
    }
    return out;
  }

  eval(script, { strict = false } = {}) {
    return this._passBytes(enc.encode(script), (ptr, len) =>
      this._exp.clipen_eval(ptr, len, strict ? 1 : 0)
    );
  }

  importSvg(svgText) {
    return this._passBytes(enc.encode(svgText), (ptr, len) =>
      this._exp.clipen_import_svg(ptr, len)
    );
  }

  importAi(aiBytes) {
    return this._passBytes(aiBytes, (ptr, len) =>
      this._exp.clipen_import_ai(ptr, len)
    );
  }

  tracePng(pngBytes, { colors = 4, tol = 1.4 } = {}) {
    const tolX100 = Math.max(25, Math.round(tol * 100));
    return this._passBytes(pngBytes, (ptr, len) =>
      this._exp.clipen_trace_png(ptr, len, colors, tolX100)
    );
  }

  repair() {
    const rc = this._exp.clipen_repair();
    const out = dec.decode(this._readOut());
    if (rc !== 0) {
      throw new Error(out);
    }
    return out;
  }

  exportBytes(format = "svg", { width = 800, height = 600 } = {}) {
    const id = FORMAT_IDS[format];
    if (id === undefined) {
      throw new Error(`Unknown Clipen export format: ${format}`);
    }
    const rc = this._exp.clipen_export(id, width, height);
    const bytes = this._readOut();
    if (rc !== 0) {
      throw new Error(dec.decode(bytes));
    }
    return bytes;
  }

  exportText(format = "svg") {
    return dec.decode(this.exportBytes(format));
  }
}
