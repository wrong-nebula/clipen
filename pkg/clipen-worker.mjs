import { ClipenWasm } from "./clipen.mjs";

export class ClipenWorkerClient {
  constructor(worker, fallback) {
    this._worker = worker;
    this._fallback = fallback;
    this._seq = 0;
    this._pending = new Map();
    if (worker) {
      worker.onmessage = (ev) => {
        const { id, ok, result, error } = ev.data;
        const p = this._pending.get(id);
        if (!p) return;
        this._pending.delete(id);
        ok ? p.resolve(result) : p.reject(new Error(error));
      };
    }
  }

  static async create() {
    if (typeof Worker !== "undefined") {
      const w = new Worker(new URL("./worker.mjs", import.meta.url), { type: "module" });
      return new ClipenWorkerClient(w, null);
    }
    return new ClipenWorkerClient(null, await ClipenWasm.init());
  }

  _call(op, args) {
    if (this._fallback) {
      if (op === "reset") return Promise.resolve(this._fallback.reset());
      if (op === "eval") return Promise.resolve(this._fallback.eval(args.script, args.opts));
      return Promise.resolve(this._fallback.exportBytes(args.format, args.opts));
    }
    const id = ++this._seq;
    return new Promise((resolve, reject) => {
      this._pending.set(id, { resolve, reject });
      this._worker.postMessage({ id, op, args });
    });
  }

  reset() { return this._call("reset", {}); }
  eval(script, opts) { return this._call("eval", { script, opts }); }
  exportBytes(format, opts) { return this._call("exportBytes", { format, opts }); }
  terminate() { if (this._worker) this._worker.terminate(); }
}
