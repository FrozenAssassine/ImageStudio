// Non-destructive edit model. All values are stored in UI units (mostly -100..100).

export type Pt = [number, number];

export interface Stroke {
  erase: boolean;
  size: number; // brush radius, normalized to image width
  feather: number; // 0..1
  flow: number; // 0..1
  pts: number[]; // x0,y0,x1,y1,... normalized source coords
}

export interface LocalAdj {
  exposure: number; // EV
  contrast: number;
  highlights: number;
  shadows: number;
  temp: number;
  tint: number;
  saturation: number;
  clarity: number;
  dehaze: number;
  texture: number;
}

export type CompType = "linear" | "radial" | "brush" | "ai";
export type CompMode = "add" | "subtract" | "intersect";
export type AiKind = "subject" | "sky" | "semantic";

export interface AiRef {
  kind: AiKind;
  classes: number[];
  label: string;
  /** cache key of the rendered mask (PNG in the library's masks folder) */
  key: string;
}

/** One building block of a mask (LR: "component"). */
export interface MaskComp {
  id: string;
  type: CompType;
  mode: CompMode;
  invert: boolean;
  // linear: [x1,y1,x2,y2]; radial: [cx,cy,rx,ry]; normalized source coords
  geo: [number, number, number, number];
  angle: number; // radial rotation in degrees
  feather: number; // radial feather 0..100
  strokes: Stroke[];
  ai?: AiRef;
}

export interface Mask {
  id: string;
  name: string;
  visible: boolean;
  amount: number; // 0..100
  adj: LocalAdj;
  comps: MaskComp[];
}

/** Retouch patch (object removal / generative fill) applied to the source pixels. */
export interface Retouch {
  id: string;
  kind: "remove" | "generate" | "clone" | "fill";
  prompt: string;
  key: string;
  seed: number;
}

export interface SkyReplace {
  path: string;
  maskKey: string;
  amount: number; // 0..100
  scale: number; // 100 = cover width
  offsetX: number; // -100..100
  offsetY: number; // -100..100
  exposure: number; // EV
  temp: number; // -100..100
  edge: number; // 0..100 mask softening
  matched: number; // auto exposure match (EV), computed when the sky is chosen
}

export interface Grade {
  h: number; // 0..360
  s: number; // 0..100
  l: number; // -100..100
}

export interface Crop {
  // normalized center + size in source image units, angle in degrees
  cx: number;
  cy: number;
  w: number;
  h: number;
  angle: number;
  aspect: string; // "free" | "orig" | "1:1" | "3:2" ...
}

export interface Edits {
  v: 1;
  wbMode: "asShot" | "auto" | "custom";
  temp: number; // RAW: Kelvin, other: -100..100
  tint: number; // RAW: -150..150, other: -100..100
  exposure: number;
  contrast: number;
  highlights: number;
  shadows: number;
  whites: number;
  blacks: number;
  texture: number;
  clarity: number;
  dehaze: number;
  vibrance: number;
  saturation: number;
  bw: boolean;
  curve: { master: Pt[]; r: Pt[]; g: Pt[]; b: Pt[] };
  hsl: { hue: number[]; sat: number[]; lum: number[] };
  grading: { shadows: Grade; mids: Grade; highs: Grade; global: Grade; blending: number; balance: number };
  sharpen: number;
  sharpenRadius: number;
  sharpenDetail: number;
  sharpenMasking: number;
  nrLuma: number;
  nrColor: number;
  vignette: number;
  vigMidpoint: number;
  vigRoundness: number;
  vigFeather: number;
  grain: number;
  grainSize: number;
  grainRough: number;
  crop: Crop | null;
  masks: Mask[];
  retouch: Retouch[];
  /** colour profile: "standard" or the learned camera-JPEG look */
  profile: { kind: "standard" | "jpeg"; key: string; amount: number };
  aiDenoise: { key: string; amount: number } | null;
  sky: SkyReplace | null;
}

export const LINEAR_CURVE: Pt[] = [
  [0, 0],
  [1, 1],
];

export const HSL_BANDS = ["Rot", "Orange", "Gelb", "Grün", "Aquamarin", "Blau", "Lila", "Magenta"];
export const HSL_COLORS = ["#b85450", "#c08048", "#bfae4c", "#5e9a55", "#4c9f9c", "#4f6fae", "#7b5aa6", "#a8538f"];

export function defaultEdits(isRaw: boolean): Edits {
  return {
    v: 1,
    wbMode: "asShot",
    temp: isRaw ? 5500 : 0,
    tint: 0,
    exposure: 0,
    contrast: 0,
    highlights: 0,
    shadows: 0,
    whites: 0,
    blacks: 0,
    texture: 0,
    clarity: 0,
    dehaze: 0,
    vibrance: 0,
    saturation: 0,
    bw: false,
    curve: { master: clonePts(LINEAR_CURVE), r: clonePts(LINEAR_CURVE), g: clonePts(LINEAR_CURVE), b: clonePts(LINEAR_CURVE) },
    hsl: { hue: Array(8).fill(0), sat: Array(8).fill(0), lum: Array(8).fill(0) },
    grading: {
      shadows: { h: 0, s: 0, l: 0 },
      mids: { h: 0, s: 0, l: 0 },
      highs: { h: 0, s: 0, l: 0 },
      global: { h: 0, s: 0, l: 0 },
      blending: 50,
      balance: 0,
    },
    sharpen: isRaw ? 40 : 0,
    sharpenRadius: 1.0,
    sharpenDetail: 25,
    sharpenMasking: 0,
    nrLuma: 0,
    nrColor: isRaw ? 25 : 0,
    vignette: 0,
    vigMidpoint: 50,
    vigRoundness: 0,
    vigFeather: 50,
    grain: 0,
    grainSize: 25,
    grainRough: 50,
    crop: null,
    masks: [],
    retouch: [],
    profile: { kind: "standard", key: "", amount: 100 },
    aiDenoise: null,
    sky: null,
  };
}

export function defaultLocal(): LocalAdj {
  return { exposure: 0, contrast: 0, highlights: 0, shadows: 0, temp: 0, tint: 0, saturation: 0, clarity: 0, dehaze: 0, texture: 0 };
}

function clonePts(p: Pt[]): Pt[] {
  return p.map((x) => [x[0], x[1]] as Pt);
}

export function clone<T>(x: T): T {
  return structuredClone(x);
}

/** Parse stored edits, filling in fields added in later versions. */
export function parseEdits(json: string | null | undefined, isRaw: boolean): Edits {
  const d = defaultEdits(isRaw);
  if (!json) return d;
  try {
    const e = JSON.parse(json);
    const out = deepMerge(d, e);
    out.masks = (out.masks ?? []).map(migrateMask);
    return out;
  } catch {
    return d;
  }
}

/** v1 masks had a single shape; convert to a component list. */
function migrateMask(m: any): Mask {
  if (Array.isArray(m.comps)) return { visible: true, ...m };
  return {
    id: m.id,
    name: m.name,
    visible: true,
    amount: m.amount ?? 100,
    adj: { ...defaultLocal(), ...(m.adj ?? {}) },
    comps: [
      {
        id: newMaskId(),
        type: m.type,
        mode: "add",
        invert: !!m.invert,
        geo: m.geo,
        angle: m.angle ?? 0,
        feather: m.feather ?? 50,
        strokes: m.strokes ?? [],
      },
    ],
  };
}

export function newComp(type: CompType, mode: CompMode, geo: [number, number, number, number] = [0, 0, 0, 0]): MaskComp {
  return { id: newMaskId(), type, mode, invert: false, geo, angle: 0, feather: 50, strokes: [] };
}

export const COMP_NAMES: Record<CompType, string> = {
  linear: "Linearer Verlauf",
  radial: "Radialverlauf",
  brush: "Pinsel",
  ai: "KI-Auswahl",
};

export function compLabel(c: MaskComp) {
  return c.type === "ai" && c.ai ? c.ai.label : COMP_NAMES[c.type];
}

/** ADE20K class groups for "Objekte auswählen". */
export const SEMANTIC_GROUPS: { id: string; label: string; classes: number[] }[] = [
  { id: "person", label: "Personen", classes: [12] },
  { id: "vegetation", label: "Vegetation", classes: [4, 9, 17, 66, 72] },
  { id: "water", label: "Wasser", classes: [21, 26, 60, 109, 113, 128] },
  { id: "building", label: "Gebäude", classes: [1, 25, 48, 79, 84] },
  { id: "mountain", label: "Berge & Felsen", classes: [16, 34, 68] },
  { id: "ground", label: "Boden & Straße", classes: [3, 6, 11, 13, 29, 46, 52, 91] },
  { id: "vehicle", label: "Fahrzeuge", classes: [20, 80, 83, 102, 116, 127] },
  { id: "animal", label: "Tiere", classes: [126] },
];

function deepMerge<T>(base: T, over: any): T {
  if (over === undefined || over === null) return base;
  if (Array.isArray(base) || typeof base !== "object" || base === null) return over as T;
  const out: any = { ...base };
  for (const k of Object.keys(over)) {
    const b = (base as any)[k];
    out[k] = b !== null && typeof b === "object" && !Array.isArray(b) ? deepMerge(b, over[k]) : over[k];
  }
  return out;
}

export function isDefault(e: Edits, isRaw: boolean): boolean {
  return JSON.stringify(e) === JSON.stringify(defaultEdits(isRaw));
}

/** Settings that are copied/pasted/synced (everything except crop). */
export function forPaste(src: Edits, target: Edits): Edits {
  const out = clone(src);
  out.crop = target.crop;
  // pixel-level AI results belong to the source photo
  out.retouch = target.retouch;
  out.aiDenoise = target.aiDenoise;
  out.sky = target.sky;
  out.masks = stripAiMasks(out.masks);
  return out;
}

/** Remove AI components (their rasters belong to one photo); drop masks that become empty. */
export function stripAiMasks(masks: Mask[]): Mask[] {
  return masks
    .map((m) => {
      const comps = m.comps.filter((c) => c.type !== "ai");
      if (comps.length) comps[0] = { ...comps[0], mode: "add" };
      return { ...m, comps };
    })
    .filter((m) => m.comps.length > 0);
}

export const ADJ_LABELS: Record<string, string> = {
  temp: "Temperatur",
  tint: "Tönung",
  exposure: "Belichtung",
  contrast: "Kontrast",
  highlights: "Lichter",
  shadows: "Tiefen",
  whites: "Weiß",
  blacks: "Schwarz",
  texture: "Struktur",
  clarity: "Klarheit",
  dehaze: "Dunst entfernen",
  vibrance: "Dynamik",
  saturation: "Sättigung",
  sharpen: "Schärfen",
  sharpenRadius: "Radius",
  sharpenDetail: "Details",
  sharpenMasking: "Maskieren",
  nrLuma: "Luminanzrauschen",
  nrColor: "Farbrauschen",
  vignette: "Vignette",
  vigMidpoint: "Mittelpunkt",
  vigRoundness: "Rundheit",
  vigFeather: "Weiche Kante",
  grain: "Körnung",
  grainSize: "Körnungsgröße",
  grainRough: "Unregelmäßigkeit",
};

export function newMaskId() {
  return Math.random().toString(36).slice(2, 10);
}

export const ASPECTS: { id: string; label: string; r: number | null }[] = [
  { id: "free", label: "Frei", r: null },
  { id: "orig", label: "Original", r: null },
  { id: "1:1", label: "1 : 1", r: 1 },
  { id: "4:5", label: "4 : 5", r: 4 / 5 },
  { id: "5:4", label: "5 : 4", r: 5 / 4 },
  { id: "3:2", label: "3 : 2", r: 3 / 2 },
  { id: "2:3", label: "2 : 3", r: 2 / 3 },
  { id: "4:3", label: "4 : 3", r: 4 / 3 },
  { id: "3:4", label: "3 : 4", r: 3 / 4 },
  { id: "16:9", label: "16 : 9", r: 16 / 9 },
  { id: "9:16", label: "9 : 16", r: 9 / 16 },
  { id: "65:24", label: "65 : 24 (XPan)", r: 65 / 24 },
];
