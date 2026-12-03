#!/usr/bin/env node
// MCP server (stdio, no dependencies) that remote-controls ImageStudio.
// The app does all the work; this process only describes the tools and forwards calls to the
// local bridge (src-tauri/src/mcp.rs). ImageStudio is started when it is not running.
import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { connect } from "node:net";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const EXE = process.env.IMAGESTUDIO_EXE || join(ROOT, "src-tauri", "target", "release", "image-studio.exe");
const CONFIG = process.env.IMAGESTUDIO_CONFIG_DIR || join(process.env.APPDATA ?? "", "ImageStudio");
/** Clients give up on slow calls; after this time a call continues as a background job. */
const PATIENCE = Number(process.env.IMAGESTUDIO_PATIENCE_MS || 40000);

// --- bridge ----------------------------------------------------------------

class Offline extends Error {}

function request(tool, args = {}) {
  return new Promise((ok, fail) => {
    let info;
    try {
      info = JSON.parse(readFileSync(join(CONFIG, "mcp.json"), "utf8"));
    } catch {
      return fail(new Offline("mcp.json fehlt"));
    }
    let connected = false, data = "";
    const s = connect(info.port, "127.0.0.1");
    s.setEncoding("utf8");
    s.on("connect", () => {
      connected = true;
      s.write(JSON.stringify({ token: info.token, tool, args }) + "\n");
    });
    s.on("data", (d) => (data += d));
    const end = (e) => {
      try {
        const r = JSON.parse(data);
        r.ok ? ok(r.result) : fail(new Error(r.error));
      } catch {
        fail(connected ? new Error("Verbindung zu ImageStudio unterbrochen (App geschlossen?)") : new Offline(String(e)));
      }
    };
    s.on("error", end);
    s.on("end", () => end());
  });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function startApp() {
  if (!existsSync(EXE)) throw new Error(`ImageStudio läuft nicht und wurde nicht gefunden: ${EXE} (bauen mit: npm run tauri build -- --no-bundle)`);
  const child = spawn(EXE, [], { detached: true, stdio: "ignore" });
  child.on("error", () => {});
  child.unref();
  for (let i = 0; i < 80; i++) {
    await sleep(500);
    try {
      return await request("ping");
    } catch {}
  }
  throw new Error("ImageStudio wurde gestartet, antwortet aber nicht. Ist der Build aktuell?");
}

let starting = null;
async function call(tool, args) {
  try {
    return await request(tool, args);
  } catch (e) {
    if (!(e instanceof Offline)) throw e;
  }
  starting ??= startApp().finally(() => (starting = null));
  await starting;
  return request(tool, args);
}

// --- tool descriptions -----------------------------------------------------

const obj = (properties, required = []) => ({ type: "object", properties, required, additionalProperties: false });
const n = (minimum, maximum, description) => ({ type: "number", minimum, maximum, ...(description ? { description } : {}) });
const str = (description) => ({ type: "string", description });
const bool = (description) => ({ type: "boolean", description });
const oneOf = (...values) => ({ type: "string", enum: values });

const PHOTOS = {
  ...obj({
    ids: { type: "array", items: { type: "integer" }, description: "Photo IDs" },
    names: { type: "array", items: { type: "string" }, description: 'File names with or without extension, or just the number ("1814")' },
    range: { ...obj({ from: { type: "string" }, to: { type: "string" } }, ["from", "to"]), description: 'All photos numbered from..to inclusive, e.g. {from:"DSCF1814", to:"DSCF1897"} or {from:"1814", to:"1897"}' },
    positions: { ...obj({ from: { type: "integer" }, to: { type: "integer" } }, ["from", "to"]), description: "1-based positions in the view currently shown in the app (first five photos = 1..5)" },
    scope: { ...oneOf("selection", "visible", "picks"), description: "Selected in the app / everything in the current view / picks in the current view" },
    folder: str("Optional with names or range: folder path or name, needed when numbers exist in several folders"),
  }),
  description: "Which photos. Give exactly one of ids, names, range, positions, scope.",
};
const ONE = { ...PHOTOS, description: "Exactly one source photo (ids or names)." };
const LABEL = str("Optional short text for the photo's history, in the user's language");

const SLIDERS = {
  exposure: n(-5, 5, "EV"), contrast: n(-100, 100), highlights: n(-100, 100), shadows: n(-100, 100), whites: n(-100, 100), blacks: n(-100, 100),
  temp: { type: "number", description: "RAW: Kelvin 2000..25000 (higher = warmer). JPEG: -100..100" },
  tint: { type: "number", description: "RAW -150..150, JPEG -100..100; positive = magenta" },
  texture: n(-100, 100), clarity: n(-100, 100), dehaze: n(-100, 100), vibrance: n(-100, 100), saturation: n(-100, 100),
  sharpen: n(0, 150), sharpenRadius: n(0.5, 3), sharpenDetail: n(0, 100), sharpenMasking: n(0, 100),
  nrLuma: n(0, 100, "classic luminance noise reduction"), nrColor: n(0, 100),
  vignette: n(-100, 100, "negative = darker corners"), vigMidpoint: n(0, 100), vigRoundness: n(-100, 100), vigFeather: n(0, 100),
  grain: n(0, 100), grainSize: n(0, 100), grainRough: n(0, 100),
};
const DELTAS = { ...obj(Object.fromEntries(Object.keys(SLIDERS).map((k) => [k, { type: "number" }]))), description: "Relative changes, limited to the slider range" };
const PTS = { type: "array", items: { type: "array", items: { type: "number" }, minItems: 2, maxItems: 2 }, description: "[[x,y],...] in 0..1, x ascending; default [[0,0],[1,1]]" };
const BAND = obj({ hue: n(-100, 100), sat: n(-100, 100), lum: n(-100, 100) });
const ZONE = obj({ h: n(0, 360), s: n(0, 100), l: n(-100, 100) });
const SET = obj({
  ...SLIDERS,
  bw: bool("Black and white"),
  curve: obj({ master: PTS, r: PTS, g: PTS, b: PTS }),
  hsl: obj(Object.fromEntries(["red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta"].map((k) => [k, BAND]))),
  grading: obj({ shadows: ZONE, mids: ZONE, highs: ZONE, global: ZONE, blending: n(0, 100), balance: n(-100, 100) }),
});
const LOCAL = obj({
  exposure: n(-4, 4, "EV"),
  ...Object.fromEntries(["contrast", "highlights", "shadows", "temp", "tint", "saturation", "clarity", "dehaze", "texture"].map((k) => [k, n(-100, 100)])),
});

const READ = { readOnlyHint: true, openWorldHint: false };
const WRITE = { readOnlyHint: false, destructiveHint: false, openWorldHint: false };

const TOOLS = [
  ["get_status", "Library, current view and filter, open photo and selected photos in the app.", obj({}), READ],
  ["list_photos", "List/search photos with metadata, flags and whether they are edited.", obj({
    photos: PHOTOS, folder: str("Folder path or name"), importId: { type: "integer" }, text: str("Search in file name, camera, lens, film simulation"),
    flag: oneOf("pick", "none", "reject"), minRating: n(0, 5), edited: { type: "boolean" },
    capturedFrom: str("ISO date(-time), inclusive"), capturedTo: str("ISO date(-time), inclusive"),
    limit: { type: "integer", minimum: 1, maximum: 200, description: "default 50" }, offset: { type: "integer", minimum: 0 },
  }), READ],
  ["view_photos", "See photos rendered by ImageStudio with their current edits (max 6 per call), plus brightness/clipping statistics. Use it before and after editing.", obj({
    photos: PHOTOS, before: bool("Show the unedited image (crop kept)"), maxEdge: n(256, 1400, "Long edge in px, default 1024"),
  }, ["photos"]), READ],
  ["get_edits", "Current settings (only those differing from the defaults) and recent history of up to 50 photos.", obj({ photos: PHOTOS }, ["photos"]), READ],
  ["edit_photos", "Change develop sliders, same values for all given photos. set = absolute values, adjust = relative change per photo (e.g. exposure +0.3). Unmentioned settings stay. Non-destructive, one history step per call.", obj({
    photos: PHOTOS, set: SET, adjust: DELTAS, label: LABEL,
  }, ["photos"]), WRITE],
  ["auto_adjust", "The app's Auto button, computed per photo from its histogram: tone (exposure, contrast, highlights, shadows, whites, blacks, vibrance) and/or white balance (gray world, RAW only). Good starting point for many different photos.", obj({
    photos: PHOTOS, tone: bool("default true"), whiteBalance: bool("default false"), label: LABEL,
  }, ["photos"]), WRITE],
  ["white_balance_as_shot", "Set the white balance back to the camera's.", obj({ photos: PHOTOS, label: LABEL }, ["photos"]), WRITE],
  ["crop_photos", "Crop and/or straighten. Coordinates are relative to the whole unrotated image (0..1, origin top left).", obj({
    photos: PHOTOS, aspect: oneOf("free", "orig", "1:1", "4:5", "5:4", "3:2", "2:3", "4:3", "3:4", "16:9", "9:16", "65:24"),
    angle: n(-45, 45, "Absolute angle of the crop frame in degrees. Positive turns the frame clockwise, so the content appears turned counter-clockwise"),
    rect: obj({ x: n(0, 1), y: n(0, 1), w: n(0, 1), h: n(0, 1) }, ["x", "y", "w", "h"]), remove: bool("Remove crop and straightening"), label: LABEL,
  }, ["photos"]), WRITE],
  ["add_gradient_mask", "Local adjustment with a linear or radial gradient, e.g. darken the sky or brighten a face.", obj({
    photos: PHOTOS, type: oneOf("linear", "radial"),
    geometry: { type: "array", items: { type: "number" }, minItems: 4, maxItems: 4, description: "0..1 relative to the uncropped image. linear: [x1,y1,x2,y2], full effect at and before point 1, none from point 2 on. radial: [centerX,centerY,radiusX,radiusY], effect inside" },
    adjust: LOCAL, feather: n(0, 100, "radial only, default 50"), angle: n(-180, 180, "radial only"), invert: bool("Apply outside instead"), name: str("Mask name"), label: LABEL,
  }, ["photos", "type", "geometry", "adjust"]), WRITE],
  ["remove_mask", "Remove the masks with the given name.", obj({ photos: PHOTOS, name: str("Mask name"), label: LABEL }, ["photos", "name"]), WRITE],
  ["retouch_photo", "Remove spots/objects (no prompt, LaMa) or generatively fill (prompt, Stable Diffusion) inside painted strokes of one photo, locally. Only when the user asks for it. removeIds takes back existing patches (ids: get_edits, edits.retouch). Look at the result afterwards.", obj({
    photos: ONE,
    strokes: { type: "array", items: obj({
      points: { ...PTS, description: "[[x,y],...] brush path, 0..1 relative to the uncropped image; one point = dot" },
      size: n(0.001, 0.2, "Brush radius relative to the image width"),
    }, ["points", "size"]) },
    polygons: { type: "array", items: PTS, description: "Areas for fill, corner points 0..1 relative to the uncropped image" },
    fill: { ...oneOf("light", "dark"), description: "Without AI: fill the polygons with the area's own light (blank a sign) or dark colour" },
    whiteness: n(0, 1, "fill light: pull towards neutral white, default 0.5"), brightness: n(0.2, 5, "fill light: factor, default 1"),
    prompt: str("What to paint (English). Empty = remove"), strength: n(0.1, 1, "Only with prompt, default 1"),
    seed: { type: "integer", minimum: 0 }, removeIds: { type: "array", items: { type: "string" } }, label: LABEL,
  }, ["photos"]), WRITE],
  ["set_color_profile", "RAW colour profile: neutral standard or the colours of the camera JPEG (e.g. the Fuji film simulation, fitted per photo).", obj({
    photos: PHOTOS, profile: oneOf("standard", "camera_jpeg"), amount: n(0, 100, "default 100"), label: LABEL,
  }, ["photos", "profile"]), WRITE],
  ["copy_settings", "Copy all settings of one photo to others (not crop and retouching).", obj({
    from: ONE, photos: PHOTOS, whiteBalance: bool("Include white balance, default true"), masks: bool("Include gradient/brush masks, default true"), label: LABEL,
  }, ["from", "photos"]), WRITE],
  ["list_presets", "Saved presets.", obj({}), READ],
  ["apply_preset", "Apply a preset by id or name.", obj({ photos: PHOTOS, id: { type: "integer" }, name: { type: "string" }, label: LABEL }, ["photos"]), WRITE],
  ["save_preset", "Save a photo's settings as a new preset (without masks and crop). Only when the user asks for it.", obj({
    from: ONE, name: { type: "string" }, group: { type: "string" }, whiteBalance: bool("Include white balance, default false"),
  }, ["from", "name"]), WRITE],
  ["reset_photos", "Reset all settings to the defaults, including the user's own edits (recoverable with undo). Only when the user asks for it.", obj({
    photos: PHOTOS, keepCrop: { type: "boolean" }, label: LABEL,
  }, ["photos"]), { ...WRITE, destructiveHint: true }],
  ["undo", "Go back in each photo's history. Also steps over the user's own edits, so check get_edits before undoing several steps.", obj({
    photos: PHOTOS, steps: { type: "integer", minimum: 1, maximum: 100 },
  }, ["photos"]), WRITE],
  ["rate_photos", "Set flag, stars and/or colour label.", obj({
    photos: PHOTOS, flag: oneOf("pick", "none", "reject"), rating: { type: "integer", minimum: 0, maximum: 5 }, label: oneOf("", "red", "yellow", "green", "blue", "purple"),
  }, ["photos"]), WRITE],
  ["rotate_photos", "Rotate by 90 degrees.", obj({ photos: PHOTOS, direction: oneOf("left", "right") }, ["photos", "direction"]), WRITE],
  ["select_photos", "Select photos in the app and optionally show them, so the user can look at the result.", obj({ photos: PHOTOS, open: oneOf("grid", "loupe", "develop") }, ["photos"]), WRITE],
  ["import_folder", "Add a folder's photos to the library (files stay where they are). Needed before photos outside the library can be edited.", obj({
    folder: str("Full path"), recursive: bool("default true"), pairRawJpg: bool("Treat RAW+JPEG as one photo, default true"),
  }, ["folder"]), WRITE],
  ["export_photos", "Write finished image files. Only when the user asks for files. Never overwrites existing files.", obj({
    photos: PHOTOS, folder: str('Full path; default: "Export" next to the originals'), format: oneOf("jpeg", "png", "tiff"),
    quality: n(10, 100, "JPEG, default 92"), longEdge: n(0, 20000, "0 = full size (default)"), suffix: str("Appended to the file name"),
  }, ["photos"]), WRITE],
  ["job_status", "Wait for a job that took too long for a single call and get its result.", obj({ job: { type: "integer" } }, ["job"]), READ],
  ["cancel", "Stop the running batch after the current photo. Finished photos stay changed.", obj({}), WRITE],
].map(([name, description, inputSchema, annotations]) => ({ name, description, inputSchema, annotations }));

const INSTRUCTIONS = `ImageStudio is the user's local photo editor (Lightroom-like, RAW + JPEG, non-destructive). These tools operate the real sliders of the app.
Editing photos: find them (list_photos; "X to Y" = photos.range with file numbers, "the selected ones" = scope selection, "the first five" = positions), look at them (view_photos), edit (auto_adjust as a start and/or edit_photos), look again and correct. For large batches look at a sample.
If it is unclear which photos are meant, ask instead of guessing. Keep edits simple and natural unless asked otherwise. Photos of one series should match.
Always edit through these tools: do not alter image files with scripts or other software, and use retouch_photo (AI) only when the user asks for it. Originals are never changed. Check "edited" before overwriting work the user already did.
A call that takes long returns a job number: call job_status until it is done.`;

// --- jobs ------------------------------------------------------------------

const jobs = new Map();
let jobNo = 0;

const text = (v) => ({ type: "text", text: typeof v === "string" ? v : JSON.stringify(v) });
const content = (r) => ({ content: [text(r.text), ...(r.images ?? []).map((data) => ({ type: "image", data, mimeType: "image/jpeg" }))] });
const failure = (e) => ({ content: [text(e?.message ?? String(e))], isError: true });

async function waitFor(id, promise) {
  let timer;
  const late = new Promise((r) => (timer = setTimeout(() => r(null), PATIENCE)));
  const r = await Promise.race([promise, late]);
  clearTimeout(timer);
  if (r) {
    jobs.delete(id);
    return r;
  }
  jobs.set(id, promise);
  return content({ text: { running: true, job: id, note: "Läuft noch. job_status mit dieser Nummer aufrufen." } });
}

async function callTool(name, args) {
  if (name === "job_status") {
    const p = jobs.get(args.job);
    return p ? waitFor(args.job, p) : failure(new Error(`Kein laufender Job ${args.job}`));
  }
  if (!TOOLS.some((t) => t.name === name)) return failure(new Error(`Unbekanntes Werkzeug ${name}`));
  return waitFor(++jobNo, call(name, args).then(content, failure));
}

// --- JSON-RPC over stdio ---------------------------------------------------

const VERSIONS = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const send = (m) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...m }) + "\n");

async function onMessage(m) {
  if (m?.id == null || !m.method) return; // notification or response
  const result = (r) => send({ id: m.id, result: r });
  switch (m.method) {
    case "initialize": {
      const v = m.params?.protocolVersion;
      return result({
        protocolVersion: VERSIONS.includes(v) ? v : VERSIONS[0],
        capabilities: { tools: {} },
        serverInfo: { name: "imagestudio", title: "ImageStudio", version: "0.1.0" },
        instructions: INSTRUCTIONS,
      });
    }
    case "ping":
      return result({});
    case "tools/list":
      return result({ tools: TOOLS });
    case "tools/call":
      return result(await callTool(m.params?.name, m.params?.arguments ?? {}));
    default:
      send({ id: m.id, error: { code: -32601, message: `Method not found: ${m.method}` } });
  }
}

createInterface({ input: process.stdin })
  .on("line", (line) => {
    if (!line.trim()) return;
    let m;
    try {
      m = JSON.parse(line);
    } catch {
      return send({ id: null, error: { code: -32700, message: "Parse error" } });
    }
    onMessage(m).catch((e) => send({ id: m.id, error: { code: -32603, message: String(e?.message ?? e) } }));
  })
  .on("close", () => process.exit(0));
