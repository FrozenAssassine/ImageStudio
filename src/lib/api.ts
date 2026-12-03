import { invoke } from "@tauri-apps/api/core";

export interface PhotoRow {
  id: number;
  path: string;
  sidecar: string | null;
  folder: string;
  filename: string;
  ext: string;
  isRaw: boolean;
  importId: number;
  fileSize: number;
  captureTime: string | null;
  make: string | null;
  model: string | null;
  lens: string | null;
  iso: number | null;
  shutter: string | null;
  aperture: number | null;
  focal: number | null;
  filmSim: string | null;
  /** Fujifilm in-camera recipe (JSON: label -> value, plus "_grain") */
  recipe: string | null;
  width: number | null;
  height: number | null;
  orientation: number;
  flag: number; // 1 pick, -1 reject, 0 none
  rating: number;
  label: string;
  edited: boolean;
  thumbV: number;
  thumbReady: boolean;
}

export interface ImportRow {
  id: number;
  startedAt: string;
  source: string;
  mode: string;
  count: number;
}

export interface LibraryInfo {
  path: string;
  name: string;
  recent: string[];
}

export interface HistoryRow {
  id: number;
  at: string;
  label: string;
  edits: string;
}

export interface PresetRow {
  id: number;
  name: string;
  group: string;
  edits: string;
}

export interface ScanResult {
  total: number;
  raw: number;
  images: number;
  pairs: number;
  already: number;
  bytes: number;
}

export interface ImportOptions {
  source: string;
  mode: "add" | "copy";
  dest: string | null;
  pairRawJpg: boolean;
  recursive: boolean;
  targetImportId?: number;
}

export interface DevelopInfo {
  width: number;
  height: number;
  fullWidth: number;
  fullHeight: number;
  isRaw: boolean;
  camToRgb: number[];
  xyzToCam: number[];
  asShotWb: [number, number, number];
  decodeMs: number;
}

export interface ExportOptions {
  folder: string;
  format: "jpeg" | "png" | "tiff";
  quality: number;
  longEdge: number;
  name: string;
  overwrite: boolean;
}

const isWindows = navigator.userAgent.includes("Windows");
const base = isWindows ? "http://thumb.localhost" : "thumb://localhost";

export const thumbUrl = (p: { id: number; thumbV: number }) => `${base}/t/${p.id}?v=${p.thumbV}`;
export const previewUrl = (p: { id: number; thumbV: number }) => `${base}/p/${p.id}?v=${p.thumbV}`;
export const maskUrl = (photoId: number, key: string) => `${base}/m/${photoId}/${key}`;

/** Pixel-level operations applied to the source before the GPU pipeline. */
export interface Recipe {
  denoise: { key: string; amount: number } | null;
  patches: string[];
}

export interface ModelInfo {
  id: string;
  name: string;
  purpose: string;
  sizeMb: number;
  installed: boolean;
  license: string;
}

export interface AiDevice {
  provider: string;
  detail: string;
}

export const api = {
  appInit: () => invoke<LibraryInfo>("app_init"),
  libraryOpen: (path: string) => invoke<LibraryInfo>("library_open", { path }),
  libraryIsLibrary: (path: string) => invoke<boolean>("library_is_library", { path }),
  getPhotos: (ids?: number[]) => invoke<PhotoRow[]>("get_photos", { ids: ids ?? null }),
  getImports: () => invoke<ImportRow[]>("get_imports"),
  setFlag: (ids: number[], value: number) => invoke<void>("set_flag", { ids, value }),
  setRating: (ids: number[], value: number) => invoke<void>("set_rating", { ids, value }),
  setLabel: (ids: number[], value: string) => invoke<void>("set_label", { ids, value }),
  swapSource: (id: number) => invoke<PhotoRow>("swap_source", { id }),
  removePhotos: (ids: number[]) => invoke<void>("remove_photos", { ids }),
  rotatePhotos: (ids: number[], cw: boolean) => invoke<void>("rotate_photos", { ids, cw }),
  mergeImports: (sourceId: number, targetId: number) => invoke<void>("merge_imports", { sourceId, targetId }),
  reveal: (path: string) => invoke<void>("reveal_in_explorer", { path }),
  importScan: (source: string, recursive: boolean, pair: boolean) =>
    invoke<ScanResult>("import_scan", { source, recursive, pair }),
  importStart: (opts: ImportOptions) => invoke<number>("import_start", { opts }),
  getEdits: (id: number) => invoke<string | null>("get_edits", { id }),
  saveEdits: (id: number, edits: string | null, label: string) =>
    invoke<HistoryRow>("save_edits", { id, edits, label }),
  saveEditsMany: (ids: number[], edits: (string | null)[], label: string) =>
    invoke<void>("save_edits_many", { ids, edits, label }),
  setEditsSilent: (id: number, edits: string | null) => invoke<void>("set_edits_silent", { id, edits }),
  getHistory: (id: number) => invoke<HistoryRow[]>("get_history", { id }),
  clearHistory: (id: number) => invoke<void>("clear_history", { id }),
  presetsList: () => invoke<PresetRow[]>("presets_list"),
  presetSave: (name: string, group: string, edits: string) => invoke<number>("preset_save", { name, group, edits }),
  presetDelete: (id: number) => invoke<void>("preset_delete", { id }),
  saveThumb: (id: number, jpeg: Uint8Array) =>
    invoke<number>("save_thumb", jpeg, { headers: { "x-id": String(id) } }),
  developLoad: (id: number, max: number, recipe: Recipe | null = null) =>
    invoke<DevelopInfo>("develop_load", { id, max, recipe }),
  developPixels: (id: number, max: number, full: boolean, recipe: Recipe | null = null) =>
    invoke<ArrayBuffer>("develop_pixels", { id, max, full, recipe }),
  readFile: (path: string) => invoke<ArrayBuffer>("read_file", { path }),
  aiModels: () => invoke<ModelInfo[]>("ai_models"),
  aiDownload: (ids: string[]) => invoke<void>("ai_download", { ids }),
  aiDevice: () => invoke<AiDevice>("ai_device"),
  aiMask: (id: number, kind: string, classes: number[], recipe: Recipe) =>
    invoke<string>("ai_mask", { id, kind, classes, recipe }),
  cloneStamp: (id: number, recipe: Recipe, strokes: { size: number; feather: number; pts: number[] }[], dx: number, dy: number) =>
    invoke<string>("clone_stamp", { id, recipe, strokes, dx, dy }),
  aiDenoise: (id: number, strength: number) => invoke<string>("ai_denoise", { id, strength }),
  /** mask: grayscale bytes (w*h) at any resolution, covering the full image */
  aiInpaint: (id: number, recipe: Recipe, w: number, h: number, prompt: string, seed: number, strength: number, mask: Uint8Array, fill?: [boolean, number, number]) =>
    invoke<string>("ai_inpaint", mask, {
      headers: {
        "x-id": String(id),
        "x-w": String(w),
        "x-h": String(h),
        "x-seed": String(seed),
        "x-strength": String(strength),
        "x-prompt": encodeURIComponent(prompt),
        "x-recipe": encodeURIComponent(JSON.stringify(recipe)),
        ...(fill ? { "x-fill": JSON.stringify(fill) } : {}),
      },
    }),
  lookFit: (id: number) => invoke<string>("look_fit", { id }),
  lookGet: (key: string) => invoke<ArrayBuffer>("look_get", { key }),
  skyStats: (id: number, maskKey: string, recipe: Recipe) => invoke<number>("sky_stats", { id, maskKey, recipe }),
  developPrefetch: (id: number) => invoke<void>("develop_prefetch", { id }),
  mcpReady: () => invoke<void>("mcp_ready"),
  mcpReply: (id: number, reply: unknown) => invoke<void>("mcp_reply", { id, reply }),
  exportBegin: (opts: ExportOptions) => invoke<string>("export_begin", { opts }),
  exportWrite: (token: string, id: number, w: number, h: number, name: string, rgba: Uint8Array) =>
    invoke<string>("export_write", rgba, {
      headers: { "x-token": token, "x-id": String(id), "x-w": String(w), "x-h": String(h), "x-name": encodeAscii(name) },
    }),
  exportEnd: (token: string) => invoke<void>("export_end", { token }),
};

/** Headers must be ASCII; replace anything else. */
function encodeAscii(s: string) {
  return s
    .normalize("NFKD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[^\x20-\x7e]/g, "_");
}
