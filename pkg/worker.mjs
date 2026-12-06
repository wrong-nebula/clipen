import { ClipenWasm } from "./clipen.mjs";

let engine = null;

self.onmessage = async (ev) => {
  const { id, op, args } = ev.data;
  try {
    if (!engine) engine = await ClipenWasm.init();
    if (op === "reset") {
      engine.reset();
      self.postMessage({ id, ok: true, result: null });
    } else if (op === "eval") {
      const res = engine.eval(args.script, args.opts);
      self.postMessage({ id, ok: true, result: res });
    } else if (op === "exportBytes") {
      const bytes = engine.exportBytes(args.format, args.opts);
      self.postMessage({ id, ok: true, result: bytes }, [bytes.buffer]);
    }
  } catch (err) {
    self.postMessage({ id, ok: false, error: String(err) });
  }
};
