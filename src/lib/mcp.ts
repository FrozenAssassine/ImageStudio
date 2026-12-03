// Tools behind the MCP server (mcp/server.mjs). Requests arrive through the Rust bridge and use
// the same edit model, history and GPU pipeline as the UI. The only AI function is retouch_photo.
import { listen } from "@tauri-apps/api/event";
import { api, type DevelopInfo, type PhotoRow } from "./api";
import { ASPECTS, clone, defaultEdits, defaultLocal, forPaste, newComp, newMaskId, parseEdits, stripAiMasks, type Edits, type Pt } from "./edits";
import { multipliersToKelvin } from "./color";
import { Renderer } from "./gl/renderer";
import { app, baseName, photoById, reloadAll, toast, visiblePhotos } from "./state.svelte";
import { dev, flushThumb, loadPhoto, prepareExtras, queueThumbs, recipeOf, reloadStored, strokeMask } from "./develop/dev.svelte";
import { computeAutoTone, computeAutoWb } from "./develop/auto";
import { applyAspect, cropValid, defaultCrop, fitCrop } from "./develop/crop";

type Args = Record<string, any>;
type Lim = [number, number];
interface Result {
  text: unknown;
  images?: string[]; // JPEG, base64
}

const PROXY = 1400;
const S: Lim = [-100, 100];
const P: Lim = [0, 100];

/** Value ranges of the sliders in the develop panels. */
const RANGES: Record<string, Lim> = {
  exposure: [-5, 5], contrast: S, highlights: S, shadows: S, whites: S, blacks: S,
  texture: S, clarity: S, dehaze: S, vibrance: S, saturation: S,
  sharpen: [0, 150], sharpenRadius: [0.5, 3], sharpenDetail: P, sharpenMasking: P, nrLuma: P, nrColor: P,
  vignette: S, vigMidpoint: P, vigRoundness: S, vigFeather: P, grain: P, grainSize: P, grainRough: P,
};
const BANDS = ["red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta"];

function range(key: string, raw: boolean): Lim | undefined {
  if (key === "temp") return raw ? [2000, 25000] : S;
  if (key === "tint") return raw ? [-150, 150] : S;
  return Object.hasOwn(RANGES, key) ? RANGES[key] : undefined;
}

function num(v: unknown, name: string, [lo, hi]: Lim): number {
  if (typeof v !== "number" || !(v >= lo && v <= hi)) throw new Error(`${name}: Zahl von ${lo} bis ${hi} erwartet, erhalten: ${JSON.stringify(v)}`);
  return v;
}

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** Full Windows path with one spelling (the library identifies photos by path, so "/" would create duplicates). */
function fullPath(s: unknown): string {
  const p = String(s ?? "").replace(/\//g, "\\").replace(/(.)\\+$/, "$1");
  if (!/^([a-z]:(\\|$)|\\\\)/i.test(p)) throw new Error("folder: vollständiger Pfad nötig");
  return /^[a-z]:$/i.test(p) ? `${p}\\` : p[0].toUpperCase() + p.slice(1);
}

// ---------------------------------------------------------------------------
// Choosing photos
// ---------------------------------------------------------------------------

const stem = (f: string) => f.replace(/\.[^.]+$/, "");

/** "DSCF1814.RAF" -> ["dscf", 1814]; "1814" -> ["", 1814] */
function splitName(f: string): [string, number] | null {
  const m = stem(f.trim()).match(/^(.*?)(\d+)$/);
  return m ? [m[1].toLowerCase(), Number(m[2])] : null;
}

function inFolder(p: PhotoRow, folder?: string) {
  if (!folder) return true;
  const norm = (s: string) => s.toLowerCase().replace(/\//g, "\\").replace(/\\+$/, "");
  return norm(p.folder) === norm(folder) || baseName(p.folder).toLowerCase() === folder.toLowerCase();
}

/** File numbers repeat across shoots: never guess which one is meant. */
function oneFolder(hits: PhotoRow[], what: string) {
  const folders = [...new Set(hits.map((p) => p.folder))];
  if (folders.length > 1) throw new Error(`${what} gibt es in mehreren Ordnern, bitte "folder" angeben: ${folders.join(" | ")}`);
}

function resolve(s: Args | undefined): PhotoRow[] {
  const keys = ["ids", "names", "range", "positions", "scope"].filter((k) => s?.[k] != null);
  if (!s || keys.length !== 1) throw new Error("photos: genau eines von ids, names, range, positions, scope angeben");
  let out: PhotoRow[] = [];
  if (s.ids) {
    out = (s.ids as number[]).map((id) => {
      const p = photoById(id);
      if (!p) throw new Error(`Foto mit ID ${id} nicht in der Library`);
      return p;
    });
  } else if (s.names) {
    const pool = app.photos.filter((p) => inFolder(p, s.folder));
    for (const n of s.names as string[]) {
      const key = n.trim().toLowerCase();
      let hits = pool.filter((p) => p.filename.toLowerCase() === key || stem(p.filename).toLowerCase() === key);
      if (!hits.length && /^\d+$/.test(key)) hits = pool.filter((p) => splitName(p.filename)?.[1] === Number(key));
      if (!hits.length) throw new Error(`Foto "${n}" nicht gefunden`);
      oneFolder(hits, `"${n}"`);
      out.push(...hits);
    }
  } else if (s.range) {
    const a = splitName(String(s.range.from)), b = splitName(String(s.range.to));
    if (!a || !b) throw new Error("range: from und to brauchen eine Nummer am Ende, z. B. DSCF1814 oder 1814");
    if (a[0] && b[0] && a[0] !== b[0]) throw new Error("range: from und to haben verschiedene Namensanfänge");
    const prefix = a[0] || b[0];
    const lo = Math.min(a[1], b[1]), hi = Math.max(a[1], b[1]);
    out = app.photos.filter((p) => {
      const n = splitName(p.filename);
      return n && (!prefix || n[0] === prefix) && n[1] >= lo && n[1] <= hi && inFolder(p, s.folder);
    });
    oneFolder(out, "Fotos in diesem Nummernbereich");
    out.sort((x, y) => splitName(x.filename)![1] - splitName(y.filename)![1]);
  } else if (s.positions) {
    const vis = visiblePhotos();
    const from = num(s.positions.from, "positions.from", [1, vis.length]);
    const to = num(s.positions.to, "positions.to", [from, vis.length]);
    out = vis.slice(from - 1, to);
  } else {
    const vis = visiblePhotos();
    if (s.scope === "selection") out = app.selection.map((id) => photoById(id)).filter((p): p is PhotoRow => !!p);
    else if (s.scope === "visible") out = vis;
    else if (s.scope === "picks") out = vis.filter((p) => p.flag === 1);
    else throw new Error("scope: selection, visible oder picks");
  }
  out = [...new Map(out.map((p) => [p.id, p])).values()];
  if (!out.length) throw new Error("Die Auswahl enthält keine Fotos");
  return out;
}

function single(s: Args | undefined): PhotoRow {
  const l = resolve(s);
  if (l.length !== 1) throw new Error("from: genau ein Foto angeben");
  return l[0];
}

// ---------------------------------------------------------------------------
// Reading and writing edits
// ---------------------------------------------------------------------------

/** Wait until the develop view has finished loading, so it cannot hold outdated settings afterwards. */
async function settle() {
  for (let i = 0; dev.loading && i < 300; i++) await new Promise((r) => setTimeout(r, 100));
}

async function cameraWb(p: PhotoRow) {
  const info = await api.developLoad(p.id, 0);
  return multipliersToKelvin(info.xyzToCam, info.asShotWb);
}

/** Current settings; the white balance sliders of "as shot" RAWs show the camera's value. */
async function current(p: PhotoRow): Promise<Edits> {
  const e = parseEdits(await api.getEdits(p.id), p.isRaw);
  if (p.isRaw && e.wbMode === "asShot") Object.assign(e, await cameraWb(p));
  return e;
}

/** Save as a new history step, update UI and thumbnail. False if nothing changed. */
async function store(p: PhotoRow, json: string | null, label: string) {
  await settle();
  const before = await api.getEdits(p.id);
  if (before === json) return false;
  // the previous state must stay reachable even if the history was cleared
  if (before && !(await api.getHistory(p.id)).some((h) => h.edits === before)) await api.saveEdits(p.id, before, "Stand vor Claude");
  await api.saveEdits(p.id, json, label);
  p.edited = json !== null;
  if (p.id === dev.photoId) await reloadStored();
  queueThumbs([p.id]);
  return true;
}

const save = (p: PhotoRow, e: Edits, label: string) => store(p, JSON.stringify(e), label);
const label = (a: Args, fallback: string) => `Claude: ${String(a.label ?? "").trim().slice(0, 60) || fallback}`;

let cancelled = false;

/** Run `fn` for every photo; one failing photo does not stop the others. */
async function each(photos: PhotoRow[], verb: string, fn: (p: PhotoRow) => Promise<unknown>): Promise<Result> {
  const done: unknown[] = [], errors: string[] = [];
  for (const p of photos) {
    if (cancelled) break;
    if (photos.length > 1) toast(`Claude: ${verb} ${done.length + errors.length + 1}/${photos.length}`);
    try {
      const r = await fn(p);
      done.push({ id: p.id, filename: p.filename, ...(r && typeof r === "object" ? r : { changed: r !== false }) });
    } catch (e) {
      errors.push(`${p.filename}: ${msg(e)}`);
    }
  }
  toast(`Claude: ${verb} (${done.length} ${done.length === 1 ? "Foto" : "Fotos"})`);
  if (!done.length && errors.length) throw new Error(errors.join("\n"));
  return { text: { ok: done.length, total: photos.length, ...(cancelled ? { cancelled } : {}), ...(errors.length ? { errors } : {}), photos: done } };
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

let viewer: Renderer | null = null;
let idleTimer: number | undefined;

async function proxyPixels(p: PhotoRow, e: Edits): Promise<{ info: DevelopInfo; px: Uint16Array }> {
  const recipe = recipeOf(e);
  const info = await api.developLoad(p.id, PROXY, recipe);
  return { info, px: new Uint16Array(await api.developPixels(p.id, PROXY, false, recipe)) };
}

async function render(p: PhotoRow, e: Edits, max: number) {
  clearTimeout(idleTimer);
  const { info, px } = await proxyPixels(p, e);
  if (viewer?.gl.isContextLost()) viewer = null;
  const r = (viewer ??= new Renderer(new OffscreenCanvas(16, 16)));
  r.setImage(info, info.width, info.height, px);
  r.clearRasters();
  await prepareExtras(r, p.id, e);
  r.setEdits(e);
  const out = r.renderPixels(max);
  // give the GPU memory back when Claude is done looking
  idleTimer = window.setTimeout(() => {
    viewer?.dispose();
    viewer = null;
  }, 60000);
  return out;
}

async function jpegBase64(data: Uint8Array, w: number, h: number): Promise<string> {
  const c = new OffscreenCanvas(w, h);
  c.getContext("2d")!.putImageData(new ImageData(new Uint8ClampedArray(data.buffer as ArrayBuffer), w, h), 0, 0);
  const bytes = new Uint8Array(await (await c.convertToBlob({ type: "image/jpeg", quality: 0.82 })).arrayBuffer());
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Full-resolution grayscale mask of polygons. */
function polygonMask(polys: Pt[][], W: number, H: number) {
  const ctx = new OffscreenCanvas(W, H).getContext("2d")!;
  ctx.fillStyle = "#fff";
  for (const g of polys) {
    ctx.beginPath();
    g.forEach(([x, y], i) => (i ? ctx.lineTo(x * W, y * H) : ctx.moveTo(x * W, y * H)));
    ctx.fill();
  }
  const d = ctx.getImageData(0, 0, W, H).data;
  const m = new Uint8Array(W * H);
  for (let i = 0; i < m.length; i++) m[i] = d[i * 4 + 3];
  return m;
}

function stats(d: Uint8Array) {
  const hist = new Uint32Array(256);
  const n = d.length / 4;
  const sum = [0, 0, 0];
  let hi = 0, lo = 0;
  for (let i = 0; i < d.length; i += 4) {
    for (let c = 0; c < 3; c++) sum[c] += d[i + c];
    hist[Math.round(d[i] * 0.299 + d[i + 1] * 0.587 + d[i + 2] * 0.114)]++;
    const m = Math.max(d[i], d[i + 1], d[i + 2]);
    if (m >= 254) hi++;
    if (m <= 1) lo++;
  }
  const q = (f: number) => {
    let acc = 0;
    for (let i = 0; i < 256; i++) if ((acc += hist[i]) >= f * n) return i;
    return 255;
  };
  const pct = (v: number) => Math.round((v / n) * 1000) / 10;
  return {
    luma: { p1: q(0.01), p25: q(0.25), median: q(0.5), p75: q(0.75), p99: q(0.99) },
    meanRgb: sum.map((v) => Math.round(v / n)),
    clippedHighlightsPct: pct(hi),
    clippedShadowsPct: pct(lo),
  };
}

// ---------------------------------------------------------------------------
// Setting values
// ---------------------------------------------------------------------------

function applySet(e: Edits, set: Args, raw: boolean) {
  for (const [k, v] of Object.entries(set)) {
    const r = range(k, raw);
    if (r) {
      (e as any)[k] = num(v, k, r);
      if (k === "temp" || k === "tint") e.wbMode = "custom";
    } else if (k === "bw") {
      if (typeof v !== "boolean") throw new Error("bw: true oder false");
      e.bw = v;
    } else if (k === "curve") {
      for (const [ch, pts] of Object.entries(v as Args)) {
        if (!["master", "r", "g", "b"].includes(ch)) throw new Error(`curve: unbekannter Kanal "${ch}"`);
        if (!Array.isArray(pts) || pts.length < 2 || pts.length > 16) throw new Error("curve: 2 bis 16 Punkte [x, y]");
        const list = pts.map((q: any) => [num(q?.[0], "curve x", [0, 1]), num(q?.[1], "curve y", [0, 1])] as Pt);
        if (list.some((q, i) => i > 0 && q[0] <= list[i - 1][0])) throw new Error("curve: x muss ansteigen");
        e.curve[ch as "master"] = list;
      }
    } else if (k === "hsl") {
      for (const [band, val] of Object.entries(v as Args)) {
        const i = BANDS.indexOf(band);
        if (i < 0) throw new Error(`hsl: unbekannte Farbe "${band}" (${BANDS.join(", ")})`);
        for (const [c, x] of Object.entries(val as Args)) {
          if (!["hue", "sat", "lum"].includes(c)) throw new Error(`hsl: unbekannt "${c}"`);
          e.hsl[c as "hue"][i] = num(x, `hsl.${band}.${c}`, S);
        }
      }
    } else if (k === "grading") {
      for (const [zone, val] of Object.entries(v as Args)) {
        if (zone === "blending") e.grading.blending = num(val, zone, P);
        else if (zone === "balance") e.grading.balance = num(val, zone, S);
        else if (["shadows", "mids", "highs", "global"].includes(zone)) {
          for (const [c, x] of Object.entries(val as Args)) {
            const lim = c === "h" ? ([0, 360] as Lim) : c === "s" ? P : c === "l" ? S : null;
            if (!lim) throw new Error(`grading: unbekannt "${c}"`);
            e.grading[zone as "shadows"][c as "h"] = num(x, `grading.${zone}.${c}`, lim);
          }
        } else throw new Error(`grading: unbekannt "${zone}"`);
      }
    } else throw new Error(`set: unbekannter Regler "${k}"`);
  }
}

/** Throws before anything is written if one of the values is not acceptable. */
function checkEdit(photos: PhotoRow[], set: Args, adjust: Args) {
  if (!Object.keys(set).length && !Object.keys(adjust).length) throw new Error("set oder adjust angeben");
  const mixed = new Set(photos.map((p) => p.isRaw)).size > 1;
  if (mixed && ["temp", "tint"].some((k) => k in set || k in adjust))
    throw new Error("temp/tint haben bei RAW (Kelvin) und JPEG (-100..100) verschiedene Einheiten: bitte getrennt bearbeiten");
  for (const k of Object.keys(adjust)) {
    if (!range(k, true)) throw new Error(`adjust: unbekannter Regler "${k}"`);
    num(adjust[k], `adjust.${k}`, [-25000, 25000]);
  }
  for (const raw of new Set(photos.map((p) => p.isRaw))) applySet(defaultEdits(raw), set, raw);
}

function keepWb(next: Edits, cur: Edits) {
  next.wbMode = cur.wbMode;
  next.temp = cur.temp;
  next.tint = cur.tint;
}

async function asShot(e: Edits, p: PhotoRow) {
  Object.assign(e, p.isRaw ? await cameraWb(p) : { temp: 0, tint: 0 });
  e.wbMode = "asShot";
}

/** Only the settings that differ from the defaults. */
function changes(e: Edits, raw: boolean) {
  const d = defaultEdits(raw) as Args;
  return Object.fromEntries(Object.entries(e).filter(([k, v]) => JSON.stringify(v) !== JSON.stringify(d[k])));
}

function row(p: PhotoRow) {
  const flag = p.flag === 1 ? "pick" : p.flag === -1 ? "reject" : "none";
  const { id, filename, folder, captureTime, model, lens, iso, shutter, aperture, focal, filmSim, rating, edited } = p;
  return { id, filename, folder, raw: p.isRaw, captureTime, model, lens, iso, shutter, aperture, focal, filmSim, flag, rating, label: p.label, edited };
}

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

const tools: Record<string, (a: Args) => Promise<Result>> = {
  async get_status() {
    const cur = photoById(app.currentId);
    return {
      text: {
        library: app.library.path,
        photosTotal: app.photos.length,
        photosVisible: visiblePhotos().length,
        module: app.module,
        source: app.source,
        filter: app.filter,
        current: cur ? row(cur) : null,
        selectionCount: app.selection.length,
        selection: app.selection.slice(0, 200).map((id) => ({ id, filename: photoById(id)?.filename })),
        imports: app.imports.slice(0, 10),
      },
    };
  },

  async list_photos(a) {
    let list = a.photos ? resolve(a.photos) : [...app.photos];
    const text = a.text ? String(a.text).toLowerCase() : "";
    list = list.filter(
      (p) =>
        inFolder(p, a.folder) &&
        (a.importId == null || p.importId === a.importId) &&
        (!text || `${p.filename} ${p.model ?? ""} ${p.lens ?? ""} ${p.filmSim ?? ""}`.toLowerCase().includes(text)) &&
        (!a.flag || row(p).flag === a.flag) &&
        p.rating >= (a.minRating ?? 0) &&
        (a.edited == null || p.edited === a.edited) &&
        (!a.capturedFrom || (p.captureTime ?? "") >= a.capturedFrom) &&
        (!a.capturedTo || (!!p.captureTime && p.captureTime.slice(0, String(a.capturedTo).length) <= a.capturedTo)),
    );
    const offset = Math.max(0, a.offset ?? 0), limit = Math.min(200, Math.max(1, a.limit ?? 50));
    const pos = new Map(visiblePhotos().map((p, i) => [p.id, i + 1]));
    const photos = list.slice(offset, offset + limit).map((p) => ({ position: pos.get(p.id) ?? null, ...row(p) }));
    return { text: { total: list.length, offset, photos } };
  },

  async view_photos(a) {
    const photos = resolve(a.photos);
    if (photos.length > 6) throw new Error(`Höchstens 6 Fotos pro Aufruf (gewählt: ${photos.length})`);
    const max = num(a.maxEdge ?? 1024, "maxEdge", [256, PROXY]);
    const images: string[] = [], info: unknown[] = [];
    for (const p of photos) {
      const cur = parseEdits(await api.getEdits(p.id), p.isRaw);
      const { w, h, data } = await render(p, a.before ? { ...defaultEdits(p.isRaw), crop: cur.crop } : cur, max);
      images.push(await jpegBase64(data, w, h));
      info.push({ id: p.id, filename: p.filename, width: w, height: h, ...stats(data) });
    }
    return { text: { photos: info }, images };
  },

  async get_edits(a) {
    const photos = resolve(a.photos);
    if (photos.length > 50) throw new Error("Höchstens 50 Fotos pro Aufruf");
    const out = [];
    for (const p of photos) {
      const history = (await api.getHistory(p.id)).slice(-10).map((h) => `${h.at} ${h.label}`);
      out.push({ id: p.id, filename: p.filename, raw: p.isRaw, edits: changes(await current(p), p.isRaw), history });
    }
    return { text: out };
  },

  async edit_photos(a) {
    const photos = resolve(a.photos);
    const set: Args = a.set ?? {}, adjust: Args = a.adjust ?? {};
    checkEdit(photos, set, adjust);
    return each(photos, "bearbeitet", async (p) => {
      const e = await current(p);
      applySet(e, set, p.isRaw);
      const values: Args = {};
      for (const [k, d] of Object.entries(adjust)) {
        const [lo, hi] = range(k, p.isRaw)!;
        values[k] = Math.round(Math.min(hi, Math.max(lo, (e as any)[k] + d)) * 100) / 100;
        if (k === "temp" || k === "tint") e.wbMode = "custom";
      }
      Object.assign(e, values);
      const changed = await save(p, e, label(a, [...Object.keys(set), ...Object.keys(adjust)].join(", ")));
      return Object.keys(values).length ? { changed, values } : { changed };
    });
  },

  async auto_adjust(a) {
    const tone = a.tone ?? true, wb = a.whiteBalance ?? false;
    if (!tone && !wb) throw new Error("tone oder whiteBalance muss aktiv sein");
    return each(resolve(a.photos), "Automatik", async (p) => {
      if (wb && !tone && !p.isRaw) throw new Error("Automatischer Weißabgleich nur bei RAW möglich");
      const e = await current(p);
      const { info, px } = await proxyPixels(p, e);
      const k = wb ? computeAutoWb(px, info) : null;
      if (k) Object.assign(e, k, { wbMode: "auto" });
      if (tone) computeAutoTone(px, info, e);
      const changed = await save(p, e, label(a, "Automatisch"));
      const { exposure, contrast, highlights, shadows, vibrance, temp, tint } = e;
      return { changed, values: { exposure, contrast, highlights, shadows, vibrance, temp, tint }, ...(wb && !k ? { note: "Weißabgleich unverändert" } : {}) };
    });
  },

  async white_balance_as_shot(a) {
    return each(resolve(a.photos), "Weißabgleich", async (p) => {
      const e = await current(p);
      await asShot(e, p);
      return save(p, e, label(a, "Weißabgleich wie Aufnahme"));
    });
  },

  async crop_photos(a) {
    if (a.aspect != null && !ASPECTS.some((x) => x.id === a.aspect)) throw new Error(`aspect: ${ASPECTS.map((x) => x.id).join(", ")}`);
    if (a.angle != null) num(a.angle, "angle", [-45, 45]);
    if (a.rect) for (const k of ["x", "y", "w", "h"]) num(a.rect[k], `rect.${k}`, [0, 1]);
    if (!a.remove && a.aspect == null && a.angle == null && !a.rect) throw new Error("aspect, angle, rect oder remove angeben");
    return each(resolve(a.photos), "freigestellt", async (p) => {
      const e = await current(p);
      if (a.remove) e.crop = null;
      else {
        const { fullWidth: W, fullHeight: H } = await api.developLoad(p.id, 0);
        let c = e.crop ?? defaultCrop();
        if (a.rect) {
          const { x, y, w, h } = a.rect;
          c = { ...c, cx: x + w / 2, cy: y + h / 2, w, h, aspect: "free" };
        }
        c = fitCrop({ ...c, angle: a.angle ?? c.angle }, W, H);
        if (a.aspect != null) c = applyAspect({ ...c, aspect: a.aspect }, W, H);
        if (!cropValid(c, W, H)) throw new Error("Ausschnitt liegt außerhalb des Bildes oder ist zu klein");
        e.crop = c;
      }
      const changed = await save(p, e, label(a, a.remove ? "Freistellen entfernt" : "Freistellen"));
      return { changed, crop: e.crop };
    });
  },

  async add_gradient_mask(a) {
    if (a.type !== "linear" && a.type !== "radial") throw new Error("type: linear oder radial");
    const g = a.geometry;
    if (!Array.isArray(g) || g.length !== 4) throw new Error("geometry: 4 Zahlen");
    g.forEach((v, i) => num(v, `geometry[${i}]`, a.type === "radial" && i > 1 ? [0.005, 2] : [-1, 2]));
    const adj = defaultLocal();
    for (const [k, v] of Object.entries(a.adjust ?? {})) {
      if (!Object.hasOwn(adj, k)) throw new Error(`adjust: unbekannter Regler "${k}"`);
      adj[k as "exposure"] = num(v, k, k === "exposure" ? [-4, 4] : S);
    }
    const feather = num(a.feather ?? 50, "feather", P);
    const angle = num(a.angle ?? 0, "angle", [-180, 180]);
    const name = String(a.name || (a.type === "linear" ? "Verlauf" : "Radial")).slice(0, 40);
    return each(resolve(a.photos), "Maske", async (p) => {
      const e = await current(p);
      // limits of the shader: 8 masks, 16 components
      if (e.masks.length >= 8 || e.masks.reduce((s, m) => s + m.comps.length, 0) >= 16) throw new Error("Maximale Anzahl Masken erreicht");
      const c = { ...newComp(a.type, "add", g as [number, number, number, number]), feather, angle, invert: !!a.invert };
      e.masks.push({ id: newMaskId(), name, visible: true, amount: 100, adj: { ...adj }, comps: [c] });
      return save(p, e, label(a, `Maske: ${name}`));
    });
  },

  async remove_mask(a) {
    return each(resolve(a.photos), "Maske entfernt", async (p) => {
      const e = await current(p);
      const left = e.masks.filter((m) => m.name !== a.name);
      if (left.length === e.masks.length) throw new Error(`Keine Maske "${a.name}" (vorhanden: ${e.masks.map((m) => m.name).join(", ") || "keine"})`);
      e.masks = left;
      return save(p, e, label(a, `Maske entfernt: ${a.name}`));
    });
  },

  async retouch_photo(a) {
    const photos = resolve(a.photos);
    if (photos.length !== 1) throw new Error("photos: genau ein Foto angeben");
    const drop: string[] = a.removeIds ?? [];
    const strokes = ((a.strokes ?? []) as Args[]).map((s) => {
      if (!Array.isArray(s.points) || !s.points.length) throw new Error("strokes: points fehlt");
      return {
        size: num(s.size, "size", [0.001, 0.2]),
        pts: s.points.flatMap((q: any) => [num(q?.[0], "x", [0, 1]), num(q?.[1], "y", [0, 1])]),
      };
    });
    const polys: Pt[][] = ((a.polygons ?? []) as any[]).map((g) => {
      if (!Array.isArray(g) || g.length < 3) throw new Error("polygons: mindestens 3 Punkte");
      return g.map((q: any) => [num(q?.[0], "x", [0, 1]), num(q?.[1], "y", [0, 1])] as Pt);
    });
    if (polys.length && (strokes.length || !["light", "dark"].includes(a.fill))) throw new Error("polygons nur zusammen mit fill (light oder dark), ohne strokes");
    if (a.fill && !polys.length) throw new Error("fill braucht polygons");
    const white = num(a.whiteness ?? 0.5, "whiteness", [0, 1]), gain = num(a.brightness ?? 1, "brightness", [0.2, 5]);
    if (!strokes.length && !drop.length && !polys.length) throw new Error("strokes, polygons oder removeIds angeben");
    const prompt = String(a.prompt ?? "").trim();
    const strength = num(a.strength ?? 1, "strength", [0.1, 1]);
    return each(photos, "Retusche", async (p) => {
      await settle();
      const e = await current(p);
      for (const id of drop) if (!e.retouch.some((r) => r.id === id)) throw new Error(`Keine Retusche mit ID ${id}`);
      e.retouch = e.retouch.filter((r) => !drop.includes(r.id));
      if (strokes.length) {
        const before = await api.getEdits(p.id);
        const { fullWidth, fullHeight } = await api.developLoad(p.id, 0);
        const { mask, mw, mh } = strokeMask(strokes, fullWidth, fullHeight);
        const seed = a.seed ?? Math.floor(Math.random() * 1e9);
        const key = await api.aiInpaint(p.id, recipeOf(e), mw, mh, prompt, seed, strength, mask);
        // the fill takes a while: never overwrite what the user changed meanwhile
        if ((await api.getEdits(p.id)) !== before) throw new Error("Foto wurde währenddessen geändert, bitte wiederholen");
        e.retouch.push({ id: newMaskId(), kind: prompt ? "generate" : "remove", prompt, key, seed });
      }
      if (polys.length) {
        const before = await api.getEdits(p.id);
        const { fullWidth: W, fullHeight: H } = await api.developLoad(p.id, 0);
        const key = await api.aiInpaint(p.id, recipeOf(e), W, H, "", 0, 1, polygonMask(polys, W, H), [a.fill === "dark", white, gain]);
        if ((await api.getEdits(p.id)) !== before) throw new Error("Foto wurde währenddessen geändert, bitte wiederholen");
        e.retouch.push({ id: newMaskId(), kind: "fill", prompt: "", key, seed: 0 });
      }
      const changed = await save(p, e, label(a, polys.length ? "Fläche gefüllt" : !strokes.length ? "Retusche entfernt" : prompt ? `Generatives Füllen: ${prompt}` : "Entfernen"));
      return { changed, retouch: e.retouch };
    });
  },

  async set_color_profile(a) {
    if (a.profile !== "standard" && a.profile !== "camera_jpeg") throw new Error("profile: standard oder camera_jpeg");
    const amount = num(a.amount ?? 100, "amount", P);
    const jpeg = a.profile === "camera_jpeg";
    return each(resolve(a.photos), "Profil", async (p) => {
      if (!p.isRaw) throw new Error("Profile gibt es nur für RAW");
      const e = await current(p);
      e.profile = jpeg ? { kind: "jpeg", key: e.profile.key || (await api.lookFit(p.id)), amount } : { ...e.profile, kind: "standard" };
      return save(p, e, label(a, jpeg ? "Profil: Kamera-JPEG" : "Profil: Standard"));
    });
  },

  async copy_settings(a) {
    const src = single(a.from);
    const clip = await current(src);
    const targets = resolve(a.photos).filter((p) => p.id !== src.id);
    if (!targets.length) throw new Error("Keine Zielfotos");
    return each(targets, "übertragen", async (p) => {
      const cur = await current(p);
      const next = forPaste(clone(clip), cur);
      if (src.isRaw !== p.isRaw || a.whiteBalance === false) keepWb(next, cur);
      else if (clip.wbMode === "asShot" && p.isRaw) await asShot(next, p);
      if (a.masks === false) next.masks = cur.masks;
      return save(p, next, label(a, `Einstellungen von ${src.filename}`));
    });
  },

  async list_presets() {
    const list = await api.presetsList();
    return { text: list.map((p) => ({ id: p.id, name: p.name, group: p.group, settings: Object.keys(JSON.parse(p.edits)).filter((k) => k !== "__raw") })) };
  },

  async apply_preset(a) {
    const all = await api.presetsList();
    const hits = all.filter((p) => (a.id != null ? p.id === a.id : p.name.toLowerCase() === String(a.name ?? "").toLowerCase()));
    if (hits.length !== 1)
      throw new Error(hits.length ? "Name ist nicht eindeutig, bitte id angeben" : `Vorgabe nicht gefunden. Vorhanden: ${all.map((p) => p.name).join(", ") || "keine"}`);
    const { __raw, aiDenoise, retouch, sky, ...preset } = JSON.parse(hits[0].edits);
    return each(resolve(a.photos), "Vorgabe", async (p) => {
      const cur = await current(p);
      const next = parseEdits(JSON.stringify({ ...cur, ...preset }), p.isRaw);
      if (preset.masks) next.masks = stripAiMasks(next.masks);
      if (preset.wbMode) {
        if ((__raw ?? true) !== p.isRaw) keepWb(next, cur);
        else if (preset.wbMode === "asShot" && p.isRaw) await asShot(next, p);
      }
      return save(p, next, label(a, `Vorgabe ${hits[0].name}`));
    });
  },

  async save_preset(a) {
    const src = single(a.from);
    const name = String(a.name ?? "").trim();
    if (!name) throw new Error("name fehlt");
    // like the preset dialog's default selection: no white balance, masks, crop
    const { v, wbMode, temp, tint, masks, crop, retouch, profile, aiDenoise, sky, ...rest } = await current(src);
    const out = a.whiteBalance ? { ...rest, wbMode, temp, tint, __raw: src.isRaw } : rest;
    const id = await api.presetSave(name, String(a.group || "Benutzer"), JSON.stringify(out));
    app.presets = await api.presetsList();
    return { text: { id, name } };
  },

  async reset_photos(a) {
    return each(resolve(a.photos), "zurückgesetzt", async (p) => {
      const { crop } = parseEdits(await api.getEdits(p.id), p.isRaw);
      if (!a.keepCrop || !crop) return store(p, null, label(a, "Zurücksetzen"));
      const d = { ...defaultEdits(p.isRaw), crop };
      await asShot(d, p);
      return save(p, d, label(a, "Zurücksetzen"));
    });
  },

  async undo(a) {
    const steps = num(a.steps ?? 1, "steps", [1, 100]);
    return each(resolve(a.photos), "rückgängig", async (p) => {
      await settle();
      const h = await api.getHistory(p.id);
      const cur = (await api.getEdits(p.id)) ?? "";
      const open = p.id === dev.photoId && !!dev.info && h[dev.histPos]?.edits === cur;
      let i = open ? dev.histPos : h.map((x) => x.edits).lastIndexOf(cur);
      if (i < 0) throw new Error(h.length ? "Kein Schritt mehr zum Rückgängigmachen" : "Kein Protokoll vorhanden");
      const undone: string[] = [];
      for (let s = 0; s < steps && i >= 0; s++) undone.push(h[i--].label);
      const json = i >= 0 ? h[i].edits || null : null;
      await api.setEditsSilent(p.id, json);
      p.edited = json !== null;
      if (p.id === dev.photoId) await reloadStored(i);
      queueThumbs([p.id]);
      return { undone };
    });
  },

  async rate_photos(a) {
    const photos = resolve(a.photos), ids = photos.map((p) => p.id);
    const flag = a.flag == null ? null : ["reject", "none", "pick"].indexOf(a.flag) - 1;
    if (flag === -2) throw new Error("flag: pick, reject oder none");
    if (a.rating != null && !Number.isInteger(num(a.rating, "rating", [0, 5]))) throw new Error("rating: ganze Zahl");
    if (a.label != null && !["", "red", "yellow", "green", "blue", "purple"].includes(a.label)) throw new Error("label: red, yellow, green, blue, purple oder leer");
    if (flag == null && a.rating == null && a.label == null) throw new Error("flag, rating oder label angeben");
    if (flag != null) await api.setFlag(ids, flag);
    if (a.rating != null) await api.setRating(ids, a.rating);
    if (a.label != null) await api.setLabel(ids, a.label);
    for (const p of photos) Object.assign(p, flag != null && { flag }, a.rating != null && { rating: a.rating }, a.label != null && { label: a.label });
    toast(`Claude: ${ids.length} Foto(s) markiert`);
    return { text: { ok: ids.length } };
  },

  async rotate_photos(a) {
    if (a.direction !== "left" && a.direction !== "right") throw new Error("direction: left oder right");
    return each(resolve(a.photos), "gedreht", async (p) => {
      await settle();
      const e = parseEdits(await api.getEdits(p.id), p.isRaw);
      if (e.crop || e.masks.length || e.retouch.length || e.aiDenoise || e.sky)
        throw new Error("Zuschnitt, Masken oder Retusche würden sich nicht mitdrehen. Zuerst drehen, dann bearbeiten.");
      await flushThumb();
      await api.rotatePhotos([p.id], a.direction === "right");
      Object.assign(p, (await api.getPhotos([p.id]))[0]);
      if (p.id === dev.photoId) {
        dev.photoId = null;
        dev.info = null;
        if (app.module === "develop") await loadPhoto(p.id);
      }
      return true;
    });
  },

  async select_photos(a) {
    const photos = resolve(a.photos);
    const vis = new Set(visiblePhotos().map((p) => p.id));
    if (!photos.every((p) => vis.has(p.id))) app.source = { kind: "all" };
    if (app.module === "develop") await flushThumb();
    app.selection = photos.map((p) => p.id);
    app.currentId = photos[0].id;
    if (a.open === "develop") app.module = "develop";
    else if (a.open === "grid" || a.open === "loupe") {
      app.module = "library";
      app.view = a.open;
    }
    return { text: { selected: photos.length, current: photos[0].filename } };
  },

  async import_folder(a) {
    const source = fullPath(a.folder);
    const recursive = a.recursive ?? true, pairRawJpg = a.pairRawJpg ?? true;
    const scan = await api.importScan(source, recursive, pairRawJpg);
    if (!scan.total) throw new Error("Keine Fotos in diesem Ordner gefunden");
    if (scan.already >= scan.total) return { text: { added: 0, note: "Alle Fotos sind bereits in der Library" } };
    // the import may finish before importStart has returned its id
    const finished = new Map<number, { added: number; error: string | null }>();
    const off = await listen<any>("import-progress", (ev) => {
      if (ev.payload.finished) finished.set(ev.payload.importId, ev.payload);
    });
    try {
      const id = await api.importStart({ source, mode: "add", dest: null, pairRawJpg, recursive });
      while (!finished.has(id)) await new Promise((r) => setTimeout(r, 100));
      await reloadAll();
      const { added, error } = finished.get(id)!;
      return { text: { importId: id, added, alreadyInLibrary: scan.already, ...(error ? { error } : {}) } };
    } finally {
      off();
    }
  },

  async export_photos(a) {
    const photos = resolve(a.photos);
    const format = a.format ?? "jpeg";
    if (!["jpeg", "png", "tiff"].includes(format)) throw new Error("format: jpeg, png oder tiff");
    const quality = Math.round(num(a.quality ?? 92, "quality", [10, 100]));
    const longEdge = Math.round(num(a.longEdge ?? 0, "longEdge", [0, 20000]));
    const suffix = String(a.suffix ?? "");
    if (/[\\/:*?"<>|]/.test(suffix)) throw new Error("suffix enthält unzulässige Zeichen");
    const target = a.folder ? fullPath(a.folder) : null;
    const tokens = new Map<string, string>();
    const r = new Renderer(new OffscreenCanvas(16, 16));
    try {
      return await each(photos, "exportiert", async (p) => {
        const folder = target ?? `${p.folder}\\Export`;
        // overwrite is never set: an existing file gets a "-2", "-3" ... neighbour
        if (!tokens.has(folder)) tokens.set(folder, await api.exportBegin({ folder, format, quality, longEdge, name: "x", overwrite: false }));
        const e = parseEdits(await api.getEdits(p.id), p.isRaw);
        const recipe = recipeOf(e);
        const info = await api.developLoad(p.id, 0, recipe);
        const buf = await api.developPixels(p.id, 0, true, recipe);
        r.setImage({ ...info, width: info.fullWidth, height: info.fullHeight }, info.fullWidth, info.fullHeight, new Uint16Array(buf));
        r.clearRasters();
        await prepareExtras(r, p.id, e);
        r.setEdits(e);
        const { w, h, data } = r.renderPixels(longEdge ? Math.min(longEdge * 2, 1 << 15) : 1 << 15);
        if (r.gl.isContextLost()) throw new Error("Grafikkontext verloren");
        return { file: await api.exportWrite(tokens.get(folder)!, p.id, w, h, stem(p.filename) + suffix, data) };
      });
    } finally {
      r.dispose();
      for (const t of tokens.values()) api.exportEnd(t);
    }
  },
};

// ---------------------------------------------------------------------------

let queue: Promise<unknown> = Promise.resolve();
let running = 0;

async function handle(tool: string, args: Args): Promise<Result> {
  if (tool === "ping") return { text: "ok" };
  if (tool === "cancel") {
    cancelled = running > 0;
    return { text: { cancelling: cancelled } };
  }
  if (!Object.hasOwn(tools, tool)) throw new Error(`Unbekanntes Werkzeug ${tool}`);
  // one request at a time: edits are read-modify-write
  running++;
  const run = queue.then(() => tools[tool](args ?? {}));
  queue = run.then(
    () => {},
    () => {},
  );
  try {
    return await run;
  } finally {
    if (--running === 0) cancelled = false;
  }
}

/** Start answering MCP requests; returns the unlisten function. */
export async function startMcp() {
  const off = await listen<{ id: number; tool: string; args: Args }>("mcp-request", async (ev) => {
    const { id, tool, args } = ev.payload;
    try {
      await api.mcpReply(id, { ok: true, result: await handle(tool, args) });
    } catch (e) {
      await api.mcpReply(id, { ok: false, error: msg(e) });
    }
  });
  await api.mcpReady();
  return off;
}
