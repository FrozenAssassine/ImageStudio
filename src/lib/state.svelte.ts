import { api, type ImportRow, type LibraryInfo, type PhotoRow, type PresetRow } from "./api";
import type { Edits } from "./edits";

export type Source =
  | { kind: "all" }
  | { kind: "last" }
  | { kind: "picks" }
  | { kind: "edited" }
  | { kind: "import"; id: number }
  | { kind: "day"; day: string } // import day YYYY-MM-DD
  | { kind: "capture"; prefix: string } // capture date prefix YYYY / YYYY-MM / YYYY-MM-DD
  | { kind: "folder"; folder: string };

export interface Filter {
  flag: "all" | "picked" | "unflagged" | "rejected" | "notRejected";
  minRating: number;
  label: string;
  type: "all" | "raw" | "jpg";
  text: string;
}

export const app = $state({
  library: { path: "", name: "", recent: [] as string[] } as LibraryInfo,
  module: "library" as "library" | "develop",
  view: "grid" as "grid" | "loupe",
  photos: [] as PhotoRow[],
  imports: [] as ImportRow[],
  presets: [] as PresetRow[],
  source: { kind: "all" } as Source,
  filter: { flag: "all", minRating: 0, label: "", type: "all", text: "" } as Filter,
  sort: "capture" as "capture" | "filename" | "added",
  sortDesc: false,
  thumbSize: 170,
  currentId: null as number | null,
  selection: [] as number[],
  autoAdvance: false,
  importOpen: false,
  exportOpen: false,
  mergeDialogOpen: false,
  mergeImportSource: null as ImportRow | null,
  thumbsRemaining: 0,
  importProgress: null as null | { done: number; total: number },
  toast: "" as string,
  clipboard: null as Edits | null,
  showLeft: true,
  showRight: true,
  showFilmstrip: true,
  layout: loadLayout(),
  ctx: null as null | { x: number; y: number },
  uiZoom: 1,
});

export interface Layout {
  libLeft: number;
  libRight: number;
  devLeft: number;
  devRight: number;
  filmH: number;
}

function loadLayout(): Layout {
  const d: Layout = { libLeft: 240, libRight: 280, devLeft: 240, devRight: 320, filmH: 96 };
  try {
    return { ...d, ...JSON.parse(localStorage.getItem("layout") ?? "{}") };
  } catch {
    return d;
  }
}

export function saveLayout() {
  try {
    localStorage.setItem("layout", JSON.stringify(app.layout));
  } catch {}
}

// ---------------------------------------------------------------------------
// Selection (shared by grid and filmstrip)
// ---------------------------------------------------------------------------

let anchor: number | null = null;

export function clickSelect(e: MouseEvent, id: number, list: { id: number }[]) {
  if (e.shiftKey && anchor != null) {
    const a = list.findIndex((x) => x.id === anchor);
    const i = list.findIndex((x) => x.id === id);
    if (a >= 0 && i >= 0) {
      const [s, t] = a < i ? [a, i] : [i, a];
      app.selection = list.slice(s, t + 1).map((x) => x.id);
    }
  } else if (e.ctrlKey || e.metaKey) {
    app.selection = app.selection.includes(id) ? app.selection.filter((x) => x !== id) : [...app.selection, id];
    anchor = id;
  } else {
    app.selection = [id];
    anchor = id;
  }
  app.currentId = id;
}

/** Right click: keep a multi-selection if the photo is part of it, otherwise select just this photo. */
export function openContextMenu(e: MouseEvent, id: number) {
  e.preventDefault();
  if (!app.selection.includes(id)) {
    app.selection = [id];
    anchor = id;
  }
  app.currentId = id;
  app.ctx = { x: e.clientX, y: e.clientY };
}

let toastTimer: number | undefined;
export function toast(msg: string) {
  app.toast = msg;
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (app.toast = ""), 2500);
}

export function photoById(id: number | null): PhotoRow | undefined {
  if (id == null) return undefined;
  return byId.get(id);
}

let byId = new Map<number, PhotoRow>();

export function setPhotos(rows: PhotoRow[]) {
  app.photos = rows;
  rebuildIndex();
}

export function rebuildIndex() {
  byId = new Map(app.photos.map((p) => [p.id, p]));
}

export function mergePhotos(rows: PhotoRow[]) {
  let added = false;
  for (const r of rows) {
    const p = byId.get(r.id);
    if (p) Object.assign(p, r);
    else {
      app.photos.push(r);
      added = true;
    }
  }
  if (added) rebuildIndex();
}

export async function reloadAll() {
  const [photos, imports, presets] = await Promise.all([api.getPhotos(), api.getImports(), api.presetsList()]);
  setPhotos(photos);
  app.imports = imports;
  app.presets = presets;
}

export async function syncFolder(folderPath: string) {
  if (!folderPath) return;
  toast(`Suche nach neuen Fotos in ${baseName(folderPath)}…`);
  try {
    const pair = localStorage.getItem("import.pair") !== "0";
    await api.importStart({
      source: folderPath,
      mode: "add",
      dest: null,
      pairRawJpg: pair,
      recursive: true,
    });
  } catch (e) {
    toast(`Fehler beim Scannen: ${e}`);
  }
}

export async function syncImport(importId: number) {
  const imp = app.imports.find((i) => i.id === importId);
  if (!imp?.source) return;
  toast(`Suche nach neuen Fotos in ${baseName(imp.source)}…`);
  try {
    const pair = localStorage.getItem("import.pair") !== "0";
    await api.importStart({
      source: imp.source,
      mode: (imp.mode as any) || "add",
      dest: null,
      pairRawJpg: pair,
      recursive: true,
      targetImportId: imp.id,
    });
  } catch (e) {
    toast(`Fehler beim Scannen: ${e}`);
  }
}

export function openMergeDialog(imp: ImportRow) {
  app.mergeImportSource = imp;
  app.mergeDialogOpen = true;
}

export async function mergeImports(sourceId: number, targetId: number) {
  if (sourceId === targetId) return;
  try {
    await api.mergeImports(sourceId, targetId);
    await reloadAll();
    if (app.source.kind === "import" && (app.source as any).id === sourceId) {
      app.source = { kind: "import", id: targetId };
    }
    toast("Importe erfolgreich zusammengeführt");
  } catch (e) {
    toast(`Fehler beim Zusammenführen: ${e}`);
  }
}

export async function rotateSelected(cw: boolean) {
  const ids = targetIds();
  if (!ids.length) return;
  try {
    await api.rotatePhotos(ids, cw);
    for (const id of ids) {
      const p = byId.get(id);
      if (p) {
        p.thumbV = (p.thumbV || 0) + 1;
        if (p.width && p.height) {
          const tmp = p.width;
          p.width = p.height;
          p.height = tmp;
        }
      }
    }
    if (app.module === "develop" && app.currentId != null && ids.includes(app.currentId)) {
      const { loadPhoto } = await import("./develop/dev.svelte");
      await loadPhoto(app.currentId);
    }
    toast(ids.length === 1 ? (cw ? "Foto 90° nach rechts gedreht" : "Foto 90° nach links gedreht") : `${ids.length} Fotos gedreht`);
  } catch (e) {
    toast(`Fehler beim Drehen: ${e}`);
  }
}

function inSource(p: PhotoRow, s: Source): boolean {
  switch (s.kind) {
    case "all":
      return true;
    case "last":
      return app.imports.length > 0 && p.importId === app.imports[0].id;
    case "picks":
      return p.flag === 1;
    case "edited":
      return p.edited;
    case "import":
      return p.importId === s.id;
    case "day":
      return importDay.get(p.importId) === s.day;
    case "capture":
      return (p.captureTime ?? "").startsWith(s.prefix);
    case "folder":
      return p.folder === s.folder;
  }
}

let importDay = new Map<number, string>();

export function visiblePhotos(): PhotoRow[] {
  importDay = new Map(app.imports.map((i) => [i.id, i.startedAt.slice(0, 10)]));
  const f = app.filter;
  const text = f.text.trim().toLowerCase();
  const out = app.photos.filter((p) => {
    if (!inSource(p, app.source)) return false;
    if (f.flag === "picked" && p.flag !== 1) return false;
    if (f.flag === "unflagged" && p.flag !== 0) return false;
    if (f.flag === "rejected" && p.flag !== -1) return false;
    if (f.flag === "notRejected" && p.flag === -1) return false;
    if (p.rating < f.minRating) return false;
    if (f.label && p.label !== f.label) return false;
    if (f.type === "raw" && !p.isRaw) return false;
    if (f.type === "jpg" && p.isRaw) return false;
    if (text) {
      const hay = `${p.filename} ${p.model ?? ""} ${p.lens ?? ""} ${p.filmSim ?? ""} ${p.recipe ?? ""}`.toLowerCase();
      if (!hay.includes(text)) return false;
    }
    return true;
  });
  const dir = app.sortDesc ? -1 : 1;
  if (app.sort === "filename") out.sort((a, b) => dir * a.filename.localeCompare(b.filename));
  else if (app.sort === "added") out.sort((a, b) => dir * (a.id - b.id));
  else
    out.sort((a, b) => {
      const ca = a.captureTime ?? "", cb = b.captureTime ?? "";
      return dir * (ca < cb ? -1 : ca > cb ? 1 : a.filename.localeCompare(b.filename));
    });
  return out;
}

export const LABELS: { id: string; color: string; name: string; key: string }[] = [
  { id: "red", color: "#b5524c", name: "Rot", key: "6" },
  { id: "yellow", color: "#b9a144", name: "Gelb", key: "7" },
  { id: "green", color: "#5b9358", name: "Grün", key: "8" },
  { id: "blue", color: "#4f72a8", name: "Blau", key: "9" },
  { id: "purple", color: "#85609f", name: "Lila", key: "" },
];

/** Ids that an action should apply to: the selection if the current photo is part of it, else the current photo. */
export function targetIds(): number[] {
  if (app.currentId == null) return [...app.selection];
  if (app.selection.length > 1 && app.selection.includes(app.currentId)) return [...app.selection];
  return [app.currentId];
}

export async function setFlag(ids: number[], flag: number) {
  for (const id of ids) {
    const p = byId.get(id);
    if (p) p.flag = flag;
  }
  await api.setFlag(ids, flag);
}

export async function setRating(ids: number[], rating: number) {
  for (const id of ids) {
    const p = byId.get(id);
    if (p) p.rating = rating;
  }
  await api.setRating(ids, rating);
}

export async function setLabel(ids: number[], label: string) {
  const all = ids.map((id) => byId.get(id)).filter(Boolean) as PhotoRow[];
  const toggleOff = all.length > 0 && all.every((p) => p.label === label);
  const v = toggleOff ? "" : label;
  for (const p of all) p.label = v;
  await api.setLabel(ids, v);
}

const RECIPE_ORDER = [
  "Filmsimulation", "Körnung", "Color Chrome", "Color Chrome FX Blau", "Weißabgleich", "WA-Verschiebung",
  "Dynamikbereich", "D-Bereich-Priorität", "Lichter", "Tiefen", "Farbe", "Mono warm/kalt", "Mono Magenta/Grün",
  "Schärfe", "Rauschreduzierung", "Klarheit",
];

/** Parsed Fujifilm recipe in display order. */
export function recipeOf(p: { recipe: string | null } | undefined): { entries: [string, string][]; grain: boolean } | null {
  if (!p?.recipe) return null;
  try {
    const o = JSON.parse(p.recipe) as Record<string, string | boolean>;
    const entries = RECIPE_ORDER.filter((k) => typeof o[k] === "string").map((k) => [k, o[k] as string] as [string, string]);
    return { entries, grain: o._grain === true };
  } catch {
    return null;
  }
}

export function fmtDate(iso: string | null | undefined, withTime = true) {
  if (!iso) return "–";
  const [d, t] = iso.split("T");
  const [y, m, day] = d.split("-");
  return withTime && t ? `${day}.${m}.${y} ${t.slice(0, 5)}` : `${day}.${m}.${y}`;
}

export function fmtBytes(n: number) {
  if (n > 1e9) return (n / 1e9).toFixed(1) + " GB";
  if (n > 1e6) return (n / 1e6).toFixed(1) + " MB";
  return (n / 1e3).toFixed(0) + " KB";
}

export function baseName(p: string) {
  return p.split(/[\\/]/).filter(Boolean).pop() ?? p;
}
