export type ExportFormat =
  | "svg"
  | "svg_compact"
  | "svg_css"
  | "ai"
  | "ai8"
  | "pdf"
  | "dxf"
  | "dxf_poly"
  | "forma"
  | "manifest"
  | "png"
  | "audit_png";

export class ClipenWasm {
  static init(wasmSource?: URL | string | Uint8Array | ArrayBuffer): Promise<ClipenWasm>;
  reset(): void;
  eval(script: string, opts?: { strict?: boolean }): string;
  importSvg(svgText: string): string;
  importAi(aiBytes: Uint8Array | ArrayBuffer): string;
  tracePng(pngBytes: Uint8Array | ArrayBuffer, opts?: { colors?: number; tol?: number }): string;
  repair(): string;
  exportBytes(format?: ExportFormat, opts?: { width?: number; height?: number }): Uint8Array;
  exportText(format?: ExportFormat): string;
}

export class ClipenWorkerClient {
  static create(): Promise<ClipenWorkerClient>;
  reset(): Promise<void>;
  eval(script: string, opts?: { strict?: boolean }): Promise<string>;
  exportBytes(format?: ExportFormat, opts?: { width?: number; height?: number }): Promise<Uint8Array>;
  terminate(): void;
}
