import { api, type DevelopInfo, type HistoryRow, type Recipe } from "../api";
import {
  clone,
  defaultEdits,
  forPaste,
  isDefault,
  parseEdits,
  newComp,
  newMaskId,
  defaultLocal,
  type Edits,
  type CompMode,
  type CompType,
  type Stroke,
} from "../edits";
import { multipliersToKelvin, halfTable } from "../color";
import { computeAutoTone, computeAutoWb } from "./auto";
import { Renderer } from "../gl/renderer";
import { app, photoById, toast } from "../state.svelte";

export type Tool = "none" | "crop" | "linear" | "radial" | "brush" | "retouch" | "clone";

export const dev = $state({
  photoId: null as number | null,
  info: null as DevelopInfo | null,
  edits: defaultEdits(true) as Edits,
  history: [] as HistoryRow[],
  /** index into history of the state currently shown (-1 = defaults before any history) */
  histPos: -1,
  loading: false,
  error: "",
  tool: "none" as Tool,
  activeMask: -1,
  activeComp: -1,
  /** when set, the next shape is added to the active mask with this mode */
  addMode: null as CompMode | null,
  /** strokes of the retouch brush that are not yet applied */
  retouchStrokes: [] as Stroke[],
  retouchPrompt: "",
  /** clone stamp: source point (Alt+click), offset source - dest (aligned), pending strokes */
  cloneSrc: null as [number, number] | null,
  cloneOffset: null as [number, number] | null,
  cloneStrokes: [] as Stroke[],
  /** generative fill strength (0..1): low = keep the original structure, 1 = repaint fully */
  retouchStrength: 1,
  aiBusy: null as null | { task: string; done: number; total: number },
  modelsOpen: false,
  missingModel: "",
  showOverlay: false,
  before: false,
  zoom: "fit" as "fit" | "100",
  /** zoom factor relative to full resolution when not fitting (1 = 100 %) */
  zoomK: 1,
  fullRes: false,
  asShot: { temp: 5500, tint: 0 },
  brush: { size: 0.04, feather: 0.6, flow: 1, erase: false },
  histogram: null as null | { r: Uint32Array; g: Uint32Array; b: Uint32Array; l: Uint32Array },
  version: 0, // bumps whenever the image needs a redraw
});

let renderer: Renderer | null = null;
let skyBitmaps = new Map<string, ImageBitmap>();
const looks = new Map<string, Float32Array>();

async function lookData(key: string): Promise<Float32Array | null> {
  if (looks.has(key)) return looks.get(key)!;
  try {
    const buf = new Uint16Array(await api.lookGet(key));
    const H = halfTable();
    const out = new Float32Array(buf.length);
    for (let i = 0; i < buf.length; i++) out[i] = H[buf[i]];
    looks.set(key, out);
    return out;
  } catch (e) {
    console.warn("look", e);
    return null;
  }
}
let pixels: Uint16Array | null = null;
let loadToken = 0;
const PROXY_MAX = 3200;

export function getRenderer() {
  return renderer;
}

export function attachCanvas(canvas: HTMLCanvasElement) {
  renderer = new Renderer(canvas);
  if (pixels && dev.info) {
    renderer.setImage(dev.info, dev.info.width, dev.info.height, pixels);
    renderer.setEdits(viewEdits());
    if (dev.photoId != null) prepareExtras(renderer, dev.photoId, dev.edits).then(() => redraw());
  }
  return renderer;
}

/** Pixel recipe (AI denoise + retouch patches) of an edit state. */
export function recipeOf(e: Edits): Recipe {
  return {
    denoise: e.aiDenoise ? { key: e.aiDenoise.key, amount: e.aiDenoise.amount / 100 } : null,
    patches: e.retouch.map((r) => r.key),
  };
}

async function skyBitmap(path: string): Promise<ImageBitmap | null> {
  if (skyBitmaps.has(path)) return skyBitmaps.get(path)!;
  try {
    const buf = await api.readFile(path);
    const bmp = await createImageBitmap(new Blob([buf]));
    if (skyBitmaps.size > 4) skyBitmaps = new Map();
    skyBitmaps.set(path, bmp);
    return bmp;
  } catch (e) {
    console.warn("sky", e);
    return null;
  }
}

/** Load AI rasters and the replacement sky a renderer needs for the given edits. */
export async function prepareExtras(r: Renderer, photoId: number, e: Edits) {
  await r.loadRasterMasks(photoId, e);
  if (e.profile?.kind === "jpeg" && e.profile.key) {
    if (r.lookKey !== e.profile.key) r.setLook(e.profile.key, await lookData(e.profile.key));
  }
  if (e.sky?.path) {
    if (r.skyImageKey !== e.sky.path) r.setSkyImage(e.sky.path, await skyBitmap(e.sky.path));
  } else {
    r.setSkyImage("", null);
  }
}

export function detachCanvas() {
  renderer?.dispose();
  renderer = null;
}

/** Edits to render: defaults (keeping crop) when showing "before". */
export function viewEdits(): Edits {
  if (dev.before && dev.info) {
    const d = defaultEdits(dev.info.isRaw);
    d.crop = dev.edits.crop;
    return d;
  }
  return dev.edits;
}

export function redraw() {
  if (renderer) renderer.setEdits($state.snapshot(viewEdits()) as Edits);
  dev.version++;
  syncBefore();
}

// "Before" must also hide pixel-level changes (retouch, AI denoise): show the untouched source.
let beforePixels: { key: string; data: Uint16Array; w: number; h: number } | null = null;
let showingBefore = false;

async function syncBefore() {
  const id = dev.photoId;
  if (!renderer || id == null || !dev.info || !pixels) return;
  const hasRecipe = dev.edits.retouch.length > 0 || !!dev.edits.aiDenoise;
  const want = dev.before && hasRecipe;
  if (want === showingBefore) return;
  showingBefore = want;
  const info = dev.info;
  if (want) {
    const key = `${id}|${dev.fullRes}`;
    if (beforePixels?.key !== key) {
      const max = dev.fullRes ? 0 : PROXY_MAX;
      const buf = await api.developPixels(id, max, dev.fullRes, null);
      beforePixels = { key, data: new Uint16Array(buf), w: info.width, h: info.height };
    }
    if (!dev.before || dev.photoId !== id) return;
    renderer.setImage(info, beforePixels.w, beforePixels.h, beforePixels.data);
  } else {
    renderer.setImage(info, info.width, info.height, pixels);
  }
  await prepareExtras(renderer, id, dev.edits);
  renderer.setEdits($state.snapshot(viewEdits()) as Edits);
  dev.version++;
}

export async function loadPhoto(id: number) {
  if (dev.photoId === id && dev.info) return;
  await flushThumb();
  const token = ++loadToken;
  dev.photoId = id;
  dev.before = false;
  showingBefore = false;
  beforePixels = null;
  dev.loading = true;
  dev.error = "";
  dev.activeMask = -1;
  dev.tool = "none";
  dev.fullRes = false;
  dev.zoom = "fit";
  const p = photoById(id);
  try {
    const [stored, history] = await Promise.all([api.getEdits(id), api.getHistory(id)]);
    if (token !== loadToken) return;
    dev.edits = parseEdits(stored, p?.isRaw ?? true);
    dev.history = history;
    dev.histPos = history.length - 1;
    const recipe = recipeOf(dev.edits);
    lastRecipe = JSON.stringify(recipe);
    const info = await api.developLoad(id, PROXY_MAX, recipe);
    if (token !== loadToken) return;
    const buf = await api.developPixels(id, PROXY_MAX, false, recipe);
    if (token !== loadToken) return;
    pixels = new Uint16Array(buf);
    dev.info = info;
    if (p) {
      p.width = info.fullWidth;
      p.height = info.fullHeight;
    }
    if (info.isRaw) {
      dev.asShot = multipliersToKelvin(info.xyzToCam, info.asShotWb);
      if (!stored) {
        dev.edits.temp = dev.asShot.temp;
        dev.edits.tint = dev.asShot.tint;
      }
    }
    if (renderer) {
      renderer.setImage(info, info.width, info.height, pixels);
      renderer.clearRasters();
      await prepareExtras(renderer, id, dev.edits);
    }
    redraw();
  } catch (e) {
    if (token === loadToken) dev.error = String(e);
  } finally {
    if (token === loadToken) dev.loading = false;
  }
  prefetchNeighbours(id);
}

/** Load full-resolution pixels (for 100% zoom). */
/** RAW+JPEG pairs: switch which file is developed (each keeps its own settings). */
export async function switchSource() {
  const id = dev.photoId;
  if (id == null) return;
  await flushThumb();
  const row = await api.swapSource(id);
  const p = photoById(id);
  if (p) Object.assign(p, row);
  dev.photoId = null;
  dev.info = null;
  await loadPhoto(id);
  toast(row.isRaw ? "Bearbeite jetzt das RAW" : "Bearbeite jetzt das JPEG");
}

export async function loadFullRes() {
  if (dev.fullRes || dev.photoId == null || !dev.info) return;
  const id = dev.photoId;
  dev.loading = true;
  try {
    const buf = await api.developPixels(id, 0, true, recipeOf(dev.edits));
    if (dev.photoId !== id || !dev.info) return;
    const full = new Uint16Array(buf);
    const info = { ...dev.info, width: dev.info.fullWidth, height: dev.info.fullHeight };
    // upload in strips across frames (proxy stays visible meanwhile), then swap
    const r = renderer;
    const tex = r ? await r.uploadSource(info.width, info.height, full, () => dev.photoId !== id || renderer !== r) : null;
    if (dev.photoId !== id || !dev.info || (r && !tex)) return;
    pixels = full;
    dev.info = info;
    r?.setImage(info, info.width, info.height, pixels, tex!);
    dev.fullRes = true;
    redraw();
  } finally {
    dev.loading = false;
  }
}

let lastRecipe = "";

/** Reload source pixels if the pixel recipe (denoise / retouch) changed. */
export async function syncRecipe() {
  const id = dev.photoId;
  if (id == null || !dev.info) return;
  const recipe = recipeOf(dev.edits);
  const key = JSON.stringify(recipe);
  if (key === lastRecipe) return;
  lastRecipe = key;
  dev.loading = true;
  try {
    const max = dev.fullRes ? 0 : PROXY_MAX;
    const info = await api.developLoad(id, max, recipe);
    const buf = await api.developPixels(id, max, dev.fullRes, recipe);
    if (dev.photoId !== id) return;
    pixels = new Uint16Array(buf);
    const w = dev.fullRes ? info.fullWidth : info.width;
    const h = dev.fullRes ? info.fullHeight : info.height;
    dev.info = { ...info, width: w, height: h };
    if (renderer) {
      renderer.setImage(dev.info, w, h, pixels);
      await prepareExtras(renderer, id, dev.edits);
    }
    redraw();
  } finally {
    dev.loading = false;
  }
}

function prefetchNeighbours(id: number) {
  const list = (window as any).__visibleIds as number[] | undefined;
  if (!list) return;
  const i = list.indexOf(id);
  if (i >= 0 && i + 1 < list.length) api.developPrefetch(list[i + 1]).catch(() => {});
}

// ---------------------------------------------------------------------------
// Committing edits / history
// ---------------------------------------------------------------------------

let thumbTimer: number | undefined;
let thumbPendingFor: number | null = null;

/** Live update while dragging (no history entry). */
export function preview() {
  redraw();
}

/** Persist the current edits as a new history step. */
export async function commit(label: string) {
  const id = dev.photoId;
  if (id == null || !dev.info) return;
  redraw();
  syncRecipe();
  const snap = $state.snapshot(dev.edits) as Edits;
  const json = isDefault(snap, dev.info.isRaw) ? null : JSON.stringify(snap);
  const row = await api.saveEdits(id, json, label);
  dev.history.push(row);
  dev.histPos = dev.history.length - 1;
  const p = photoById(id);
  if (p) p.edited = json !== null;
  scheduleThumb(id);
}

export async function gotoHistory(index: number) {
  const id = dev.photoId;
  if (id == null || !dev.info) return;
  dev.histPos = index;
  const json = index >= 0 ? dev.history[index].edits || null : null;
  dev.edits = parseEdits(json, dev.info.isRaw);
  if (index < 0 && dev.info.isRaw) {
    dev.edits.temp = dev.asShot.temp;
    dev.edits.tint = dev.asShot.tint;
  }
  dev.activeMask = -1;
  dev.activeComp = -1;
  if (renderer) await prepareExtras(renderer, id, dev.edits);
  redraw();
  syncRecipe();
  await api.setEditsSilent(id, json);
  const p = photoById(id);
  if (p) p.edited = json !== null;
  scheduleThumb(id);
}

export function undo() {
  if (dev.histPos >= 0) gotoHistory(dev.histPos - 1);
}

export function redo() {
  if (dev.histPos < dev.history.length - 1) gotoHistory(dev.histPos + 1);
}

export async function resetAll() {
  if (!dev.info) return;
  dev.edits = defaultEdits(dev.info.isRaw);
  if (dev.info.isRaw) {
    dev.edits.temp = dev.asShot.temp;
    dev.edits.tint = dev.asShot.tint;
  }
  dev.activeMask = -1;
  await commit("Zurücksetzen");
}

export async function clearHistory() {
  if (dev.photoId == null) return;
  await api.clearHistory(dev.photoId);
  dev.history = [];
  dev.histPos = -1;
}

// ---------------------------------------------------------------------------
// Thumbnails reflecting edits
// ---------------------------------------------------------------------------

function scheduleThumb(id: number) {
  thumbPendingFor = id;
  clearTimeout(thumbTimer);
  thumbTimer = window.setTimeout(() => flushThumb(), 1200);
}

export async function flushThumb() {
  clearTimeout(thumbTimer);
  const id = thumbPendingFor;
  thumbPendingFor = null;
  if (id == null || !renderer || dev.photoId !== id) return;
  try {
    const wasBefore = dev.before;
    if (wasBefore) renderer.setEdits($state.snapshot(dev.edits) as Edits);
    const { w, h, data } = renderer.renderPixels(880);
    if (wasBefore) renderer.setEdits($state.snapshot(viewEdits()) as Edits);
    const jpeg = await encodeJpeg(data, w, h, 440);
    const v = await api.saveThumb(id, jpeg);
    const p = photoById(id);
    if (p) p.thumbV = v;
  } catch (e) {
    console.warn("thumb", e);
  }
}

async function encodeJpeg(rgba: Uint8Array, w: number, h: number, max: number): Promise<Uint8Array> {
  const src = new OffscreenCanvas(w, h);
  src.getContext("2d")!.putImageData(new ImageData(new Uint8ClampedArray(rgba.buffer as ArrayBuffer), w, h), 0, 0);
  const s = Math.min(1, max / Math.max(w, h));
  const dst = new OffscreenCanvas(Math.round(w * s), Math.round(h * s));
  const ctx = dst.getContext("2d")!;
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(src, 0, 0, dst.width, dst.height);
  const blob = await dst.convertToBlob({ type: "image/jpeg", quality: 0.85 });
  return new Uint8Array(await blob.arrayBuffer());
}

// ---------------------------------------------------------------------------
// Background thumbnail rendering for photos edited outside the develop view
// ---------------------------------------------------------------------------

const thumbQueue: number[] = [];
let thumbBusy = false;
let thumbRenderer: Renderer | null = null;

export function queueThumbs(ids: number[]) {
  for (const id of ids) if (!thumbQueue.includes(id)) thumbQueue.push(id);
  pumpThumbs();
}

async function pumpThumbs() {
  if (thumbBusy) return;
  thumbBusy = true;
  try {
    while (thumbQueue.length) {
      const id = thumbQueue.shift()!;
      const p = photoById(id);
      if (!p) continue;
      if (id === dev.photoId && renderer) {
        scheduleThumb(id);
        continue;
      }
      try {
        const edits = parseEdits(await api.getEdits(id), p.isRaw);
        const info = await api.developLoad(id, 1400, recipeOf(edits));
        const buf = await api.developPixels(id, 1400, false, recipeOf(edits));
        thumbRenderer ??= new Renderer(new OffscreenCanvas(16, 16));
        thumbRenderer.setImage(info, info.width, info.height, new Uint16Array(buf));
        await prepareExtras(thumbRenderer, id, edits);
        thumbRenderer.setEdits(edits);
        const { w, h, data } = thumbRenderer.renderPixels(880);
        const jpeg = await encodeJpeg(data, w, h, 440);
        p.thumbV = await api.saveThumb(id, jpeg);
      } catch (e) {
        console.warn("thumb render", id, e);
      }
    }
  } finally {
    thumbBusy = false;
  }
}

// ---------------------------------------------------------------------------
// Copy / paste / presets
// ---------------------------------------------------------------------------

export function copySettings() {
  app.clipboard = clone($state.snapshot(dev.edits) as Edits);
  toast("Einstellungen kopiert");
}

/** Copy settings of any photo (library context menu / Ctrl+C in the library). */
export async function copySettingsOf(id: number) {
  if (id === dev.photoId && dev.info) return copySettings();
  const p = photoById(id);
  app.clipboard = parseEdits(await api.getEdits(id), p?.isRaw ?? true);
  toast("Einstellungen kopiert");
}

/** Re-read the open photo's settings after they were changed in the database (MCP). */
export async function reloadStored(histPos?: number) {
  const id = dev.photoId;
  if (id == null || !dev.info) return;
  const [stored, history] = await Promise.all([api.getEdits(id), api.getHistory(id)]);
  if (dev.photoId !== id || !dev.info) return;
  dev.edits = parseEdits(stored, dev.info.isRaw);
  if (!stored && dev.info.isRaw) {
    dev.edits.temp = dev.asShot.temp;
    dev.edits.tint = dev.asShot.tint;
  }
  dev.history = history;
  dev.histPos = histPos ?? history.length - 1;
  if (dev.activeMask >= dev.edits.masks.length) {
    dev.activeMask = -1;
    dev.activeComp = -1;
  }
  if (renderer) await prepareExtras(renderer, id, dev.edits);
  redraw();
  await syncRecipe();
}

/** Reset all development settings of the given photos (keeps history). */
export async function resetSettings(ids: number[]) {
  if (dev.photoId != null && ids.includes(dev.photoId) && dev.info && ids.length === 1) {
    return resetAll();
  }
  await api.saveEditsMany(ids, ids.map(() => null), "Zurücksetzen");
  for (const id of ids) {
    const p = photoById(id);
    if (p) p.edited = false;
  }
  queueThumbs(ids);
  if (dev.photoId != null && ids.includes(dev.photoId) && dev.info) {
    dev.edits = defaultEdits(dev.info.isRaw);
    if (dev.info.isRaw) {
      dev.edits.temp = dev.asShot.temp;
      dev.edits.tint = dev.asShot.tint;
    }
    dev.history = await api.getHistory(dev.photoId);
    dev.histPos = dev.history.length - 1;
    redraw();
  }
  toast(`${ids.length} Foto(s) zurückgesetzt`);
}

export async function pasteSettings(ids: number[]) {
  const clip = app.clipboard;
  if (!clip) return;
  if (ids.length === 1 && ids[0] === dev.photoId && dev.info) {
    dev.edits = forPaste(clip, $state.snapshot(dev.edits) as Edits);
    await commit("Einstellungen eingefügt");
    return;
  }
  const edits: (string | null)[] = [];
  for (const id of ids) {
    const p = photoById(id);
    const cur = parseEdits(await api.getEdits(id), p?.isRaw ?? true);
    const next = forPaste(clip, cur);
    if (p && p.isRaw !== (dev.info?.isRaw ?? p.isRaw)) {
      // WB units differ between RAW and other files: keep target WB
      next.temp = cur.temp;
      next.tint = cur.tint;
      next.wbMode = cur.wbMode;
    }
    edits.push(JSON.stringify(next));
  }
  await api.saveEditsMany(ids, edits, "Einstellungen eingefügt");
  for (const id of ids) {
    const p = photoById(id);
    if (p) p.edited = true;
  }
  queueThumbs(ids);
  if (dev.photoId != null && ids.includes(dev.photoId) && dev.info) {
    const stored = await api.getEdits(dev.photoId);
    dev.edits = parseEdits(stored, dev.info.isRaw);
    dev.history = await api.getHistory(dev.photoId);
    dev.histPos = dev.history.length - 1;
    redraw();
  }
  toast(`Einstellungen auf ${ids.length} Foto(s) angewendet`);
}

/** Apply a preset: only fields present in the preset JSON are overwritten. */
export async function applyPreset(json: string, name: string) {
  if (!dev.info) return;
  const preset = JSON.parse(json);
  const cur = $state.snapshot(dev.edits) as Edits;
  const merged = { ...cur, ...preset } as Edits;
  if (preset.wbMode && !dev.info.isRaw && preset.__raw) {
    merged.temp = cur.temp;
    merged.tint = cur.tint;
    merged.wbMode = cur.wbMode;
  }
  delete (merged as any).__raw;
  dev.edits = merged;
  await commit(`Vorgabe: ${name}`);
}

// ---------------------------------------------------------------------------
// Auto adjustments (CPU, on the proxy)
// ---------------------------------------------------------------------------

export function autoWhiteBalance() {
  if (!pixels || !dev.info) return;
  const k = computeAutoWb(pixels, dev.info);
  if (!k) return;
  dev.edits.wbMode = "custom";
  dev.edits.temp = k.temp;
  dev.edits.tint = k.tint;
}

export function autoTone() {
  if (!pixels || !dev.info) return;
  computeAutoTone(pixels, dev.info, dev.edits);
}

// ---------------------------------------------------------------------------
// AI actions
// ---------------------------------------------------------------------------

/** Run an AI call; shows the model manager if a model is missing. */
async function aiCall<T>(task: string, fn: () => Promise<T>): Promise<T | null> {
  dev.aiBusy = { task, done: 0, total: 1 };
  try {
    return await fn();
  } catch (e) {
    const msg = String(e);
    const m = msg.match(/MODEL_MISSING:([\w-]+):(.*)/);
    if (m) {
      dev.missingModel = m[1];
      dev.modelsOpen = true;
      toast(`Modell „${m[2]}" fehlt – bitte herunterladen`);
    } else {
      toast(`KI-Fehler: ${msg}`);
      console.error(e);
    }
    return null;
  } finally {
    dev.aiBusy = null;
  }
}

/** Add a mask component of the given type (new mask unless an add mode is set). */
export function addComponent(type: CompType, geo: [number, number, number, number] = [0, 0, 0, 0]) {
  const mode = dev.addMode;
  const c = newComp(type, mode ?? "add", geo);
  if (mode && dev.activeMask >= 0) {
    const m = dev.edits.masks[dev.activeMask];
    m.comps.push(c);
    dev.activeComp = m.comps.length - 1;
  } else {
    const n = dev.edits.masks.length + 1;
    dev.edits.masks.push({ id: newMaskId(), name: `Maske ${n}`, visible: true, amount: 100, adj: defaultLocal(), comps: [c] });
    dev.activeMask = dev.edits.masks.length - 1;
    dev.activeComp = 0;
  }
  dev.addMode = null;
  return c;
}

/** AI selection as mask component. */
export async function aiSelect(kind: "subject" | "sky" | "semantic", classes: number[], label: string) {
  const id = dev.photoId;
  if (id == null) return;
  const key = await aiCall("mask", () => api.aiMask(id, kind, classes, recipeOf(dev.edits)));
  if (!key || dev.photoId !== id) return;
  const c = addComponent("ai");
  c.ai = { kind, classes, label, key };
  if (renderer) await renderer.loadRasterMasks(id, dev.edits);
  const m = dev.edits.masks[dev.activeMask];
  if (m && m.comps.length === 1) m.name = label;
  await commit(`Maske: ${label}`);
}

export async function runDenoise(strength: number) {
  const id = dev.photoId;
  if (id == null) return;
  const key = await aiCall("denoise", () => api.aiDenoise(id, strength));
  if (!key || dev.photoId !== id) return;
  dev.edits.aiDenoise = { key, amount: 100 };
  await commit("KI-Rauschentfernung");
}

/** Grayscale mask covering the whole image, painted from brush strokes (size = radius relative to the width). */
export function strokeMask(strokes: Pick<Stroke, "size" | "pts">[], W: number, H: number) {
  const s = Math.min(1, 1600 / Math.max(W, H));
  const mw = Math.max(1, Math.round(W * s)), mh = Math.max(1, Math.round(H * s));
  const c = new OffscreenCanvas(mw, mh);
  const ctx = c.getContext("2d")!;
  ctx.fillStyle = "#000";
  ctx.fillRect(0, 0, mw, mh);
  ctx.strokeStyle = "#fff";
  ctx.fillStyle = "#fff";
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  for (const st of strokes) {
    const r = st.size * mw;
    ctx.lineWidth = r * 2;
    ctx.beginPath();
    for (let i = 0; i < st.pts.length; i += 2) {
      const x = st.pts[i] * mw, y = st.pts[i + 1] * mh;
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    if (st.pts.length === 2) {
      ctx.arc(st.pts[0] * mw, st.pts[1] * mh, r, 0, Math.PI * 2);
      ctx.fill();
    } else ctx.stroke();
  }
  const rgba = ctx.getImageData(0, 0, mw, mh).data;
  const mask = new Uint8Array(mw * mh);
  for (let i = 0; i < mask.length; i++) mask[i] = rgba[i * 4];
  return { mask, mw, mh };
}

/** Apply the painted retouch strokes: remove (no prompt) or generate (prompt). */
export async function applyRetouch() {
  const id = dev.photoId;
  if (id == null || !dev.info || !dev.retouchStrokes.length) return;
  const { mask, mw, mh } = strokeMask($state.snapshot(dev.retouchStrokes) as Stroke[], dev.info.fullWidth, dev.info.fullHeight);
  const prompt = dev.retouchPrompt.trim();
  const seed = Math.floor(Math.random() * 1e9);
  const key = await aiCall(prompt ? "generate" : "remove", () =>
    api.aiInpaint(id, recipeOf(dev.edits), mw, mh, prompt, seed, dev.retouchStrength, mask),
  );
  if (!key || dev.photoId !== id) return;
  dev.edits.retouch.push({ id: newMaskId(), kind: prompt ? "generate" : "remove", prompt, key, seed });
  dev.retouchStrokes = [];
  await commit(prompt ? `Generatives Füllen: ${prompt}` : "Entfernen");
}

/** Apply the pending clone-stamp strokes as a retouch patch. */
export async function applyClone() {
  const id = dev.photoId;
  const off = dev.cloneOffset;
  if (id == null || !dev.info || !off || !dev.cloneStrokes.length) return;
  const strokes = ($state.snapshot(dev.cloneStrokes) as Stroke[]).map((s) => ({ size: s.size, feather: s.feather, pts: s.pts }));
  const key = await aiCall("clone", () => api.cloneStamp(id, recipeOf(dev.edits), strokes, off[0], off[1]));
  dev.cloneStrokes = [];
  if (!key || dev.photoId !== id) return;
  dev.edits.retouch.push({ id: newMaskId(), kind: "clone", prompt: "", key, seed: 0 });
  await commit("Kopierstempel");
}

/** Mean linear luminance of an image (Rec.2020 weights on linearised sRGB). */
async function meanLinearLum(bmp: ImageBitmap) {
  const w = 128, h = Math.max(1, Math.round((128 * bmp.height) / bmp.width));
  const c = new OffscreenCanvas(w, h);
  const ctx = c.getContext("2d")!;
  ctx.drawImage(bmp, 0, 0, w, h);
  const d = ctx.getImageData(0, 0, w, h).data;
  const lin = (v: number) => {
    v /= 255;
    return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  };
  let sum = 0;
  for (let i = 0; i < d.length; i += 4) sum += 0.2627 * lin(d[i]) + 0.678 * lin(d[i + 1]) + 0.0593 * lin(d[i + 2]);
  return sum / (d.length / 4);
}

export async function chooseSky(path: string) {
  const id = dev.photoId;
  if (id == null) return;
  let maskKey = dev.edits.sky?.maskKey ?? "";
  if (!maskKey) {
    const k = await aiCall("mask", () => api.aiMask(id, "sky", [2], recipeOf(dev.edits)));
    if (!k) return;
    maskKey = k;
  }
  const bmp = await skyBitmap(path);
  if (!bmp) {
    toast("Himmelsbild konnte nicht geladen werden");
    return;
  }
  const orig = await api.skyStats(id, maskKey, recipeOf(dev.edits));
  const skyLum = await meanLinearLum(bmp);
  const matched = Math.max(-4, Math.min(4, Math.log2(Math.max(orig, 1e-4) / Math.max(skyLum, 1e-4))));
  const prev = dev.edits.sky;
  dev.edits.sky = {
    path,
    maskKey,
    amount: prev?.amount ?? 100,
    scale: prev?.scale ?? 100,
    offsetX: prev?.offsetX ?? 0,
    offsetY: prev?.offsetY ?? 0,
    exposure: prev?.exposure ?? 0,
    temp: prev?.temp ?? 0,
    edge: prev?.edge ?? 20,
    matched,
  };
  if (renderer) await prepareExtras(renderer, id, dev.edits);
  await commit("Himmel ersetzen");
}

// ---------------------------------------------------------------------------
// Camera-JPEG colour profile
// ---------------------------------------------------------------------------

/** Learn the camera JPEG look for the current photo and switch the profile to it. */
export async function useJpegLook() {
  const id = dev.photoId;
  if (id == null || !dev.info?.isRaw) return;
  const key = dev.edits.profile?.key || (await aiCall("look", () => api.lookFit(id)));
  if (!key || dev.photoId !== id) return;
  dev.edits.profile = { kind: "jpeg", key, amount: dev.edits.profile?.amount || 100 };
  if (renderer) await prepareExtras(renderer, id, dev.edits);
  await commit("Profil: Kamera-JPEG");
}

/** Batch: give every selected RAW its own camera-JPEG colours. */
export async function applyJpegLooks(ids: number[]) {
  let n = 0;
  for (const id of ids) {
    const p = photoById(id);
    if (!p?.isRaw) continue;
    dev.aiBusy = { task: "look", done: n, total: ids.length };
    try {
      const key = await api.lookFit(id);
      if (id === dev.photoId && dev.info) {
        dev.edits.profile = { kind: "jpeg", key, amount: 100 };
        if (renderer) await prepareExtras(renderer, id, dev.edits);
        await commit("Profil: Kamera-JPEG");
      } else {
        const e = parseEdits(await api.getEdits(id), true);
        e.profile = { kind: "jpeg", key, amount: 100 };
        await api.saveEdits(id, JSON.stringify(e), "Profil: Kamera-JPEG");
        p.edited = true;
        queueThumbs([id]);
      }
      n++;
    } catch (err) {
      console.warn("look", id, err);
    }
  }
  dev.aiBusy = null;
  toast(n ? `Kamera-Farben auf ${n} RAW(s) übertragen` : "Keine passenden RAW-Dateien gefunden");
}

/** Batch: remove grain/noise with the AI denoiser (works on JPEGs without touching colours). */
export async function removeGrain(ids: number[], strength = 1.6) {
  let n = 0;
  for (const id of ids) {
    const p = photoById(id);
    if (!p) continue;
    dev.aiBusy = { task: "denoise", done: 0, total: 1 };
    try {
      const key = await api.aiDenoise(id, strength);
      if (id === dev.photoId && dev.info) {
        dev.edits.aiDenoise = { key, amount: 100 };
        await commit("Körnung entfernt");
      } else {
        const e = parseEdits(await api.getEdits(id), p.isRaw);
        e.aiDenoise = { key, amount: 100 };
        await api.saveEdits(id, JSON.stringify(e), "Körnung entfernt");
        p.edited = true;
        queueThumbs([id]);
      }
      n++;
    } catch (err) {
      console.warn("degrain", id, err);
      const msg = String(err);
      const m = msg.match(/MODEL_MISSING:([\w-]+):(.*)/);
      if (m) {
        dev.missingModel = m[1];
        dev.modelsOpen = true;
        toast(`KI-Modell „${m[2]}“ fehlt – bitte im Dialog herunterladen`);
        break;
      }
      toast(`Fehler bei ${p.filename}: ${err}`);
    }
  }
  dev.aiBusy = null;
  if (n) toast(`Körnung bei ${n} Foto(s) entfernt`);
}

/** Remove grain only on JPEGs whose Fujifilm recipe had the grain effect switched on. */
export async function removeGrainWhereApplied(ids: number[]) {
  const { recipeOf: fujiRecipe } = await import("../state.svelte");
  const target = ids.filter((id) => {
    const p = photoById(id);
    return p && !p.isRaw && fujiRecipe(p)?.grain;
  });
  const skipped = ids.length - target.length;
  if (!target.length) {
    toast("Keines der ausgewählten JPEGs hat Körnung im Kamera-Rezept");
    return;
  }
  await removeGrain(target);
  if (skipped) toast(`Körnung bei ${target.length} JPEG(s) entfernt, ${skipped} übersprungen (ohne Körnung oder RAW)`);
}

/** Batch: switch RAW+JPEG pairs to the given format. */
export async function switchSources(ids: number[], toRaw: boolean) {
  await flushThumb();
  let n = 0;
  let current = false;
  for (const id of ids) {
    const p = photoById(id);
    if (!p?.sidecar || p.isRaw === toRaw) continue;
    try {
      const row = await api.swapSource(id);
      Object.assign(p, row);
      if (id === dev.photoId) current = true;
      n++;
    } catch (e) {
      console.warn("swap", id, e);
    }
  }
  if (current && dev.photoId != null) {
    const id = dev.photoId;
    dev.photoId = null;
    dev.info = null;
    await loadPhoto(id);
  }
  toast(n ? `${n} Foto(s) auf ${toRaw ? "RAW" : "JPEG"} umgeschaltet` : "Keine passenden RAW+JPEG-Paare in der Auswahl");
}
