import { VS, PREP_FS, DOWN_FS, BLUR_FS, MAIN_FS, FINAL_FS } from "./shaders";
import type { DevelopInfo } from "../api";
import type { Edits, Mask } from "../edits";
import { maskUrl } from "../api";
import { curveEval, wbMultipliers } from "../color";

const MAXM = 8;
const MAXC = 16;
const MASK_RES = 2048;

interface Target {
  tex: WebGLTexture;
  fbo: WebGLFramebuffer;
  w: number;
  h: number;
}

type Prog = { p: WebGLProgram; u: Map<string, WebGLUniformLocation | null> };

export interface View {
  // output-space transform: target px = offset + out px * scale
  scale: number;
  offsetX: number;
  offsetY: number;
  /** show the full rotated image (crop tool) instead of the crop */
  cropTool: boolean;
  overlayMask: number;
}

export interface Geometry {
  /** output size in source px */
  outW: number;
  outH: number;
  /** crop centre in source px */
  cx: number;
  cy: number;
  angle: number; // radians
}

export class Renderer {
  gl: WebGL2RenderingContext;
  canvas: HTMLCanvasElement | OffscreenCanvas;
  private progs: Record<string, Prog> = {};
  private vao: WebGLVertexArrayObject;
  private src: WebGLTexture | null = null;
  info: DevelopInfo | null = null;
  srcW = 0;
  srcH = 0;
  private prep: Target | null = null;
  private d4: Target | null = null;
  private d4b: Target | null = null;
  private blurS: Target | null = null;
  private d16: Target | null = null;
  private d16b: Target | null = null;
  private blurL: Target | null = null;
  private graded: Target | null = null;
  private curveTex: WebGLTexture;
  private maskTex: WebGLTexture;
  private maskCanvas: OffscreenCanvas;
  private maskW = 1;
  private maskH = 1;
  private maskKeys: string[] = [];
  /** decoded raster masks (AI) by cache key */
  private rasters = new Map<string, ImageBitmap>();
  private skyTex: WebGLTexture;
  private skyMaskTex: WebGLTexture;
  private skyKey = "";
  private lutTex: WebGLTexture;
  private lutKey = "";
  private skyMaskKey = "";
  private skySize = { w: 1, h: 1 };
  /** editor mask index -> shader mask index */
  maskMap: number[] = [];
  edits: Edits | null = null;
  private dirty = true;
  private curveKey = "";
  lost = false;

  constructor(canvas: HTMLCanvasElement | OffscreenCanvas) {
    this.canvas = canvas;
    const gl = canvas.getContext("webgl2", {
      antialias: false,
      premultipliedAlpha: false,
      preserveDrawingBuffer: true,
      powerPreference: "high-performance",
    }) as WebGL2RenderingContext | null;
    if (!gl) throw new Error("WebGL2 nicht verfügbar");
    this.gl = gl;
    if (!gl.getExtension("EXT_color_buffer_float")) throw new Error("EXT_color_buffer_float fehlt");
    gl.getExtension("OES_texture_float_linear");
    this.progs.prep = this.compile(PREP_FS);
    this.progs.down = this.compile(DOWN_FS);
    this.progs.blur = this.compile(BLUR_FS);
    this.progs.main = this.compile(MAIN_FS);
    this.progs.final = this.compile(FINAL_FS);

    this.vao = gl.createVertexArray()!;
    gl.bindVertexArray(this.vao);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

    this.curveTex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, this.curveTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, 1024, 1, 0, gl.RGBA, gl.FLOAT, null);
    this.texParams(gl.NEAREST);

    this.maskTex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, this.maskTex);
    gl.texImage3D(gl.TEXTURE_2D_ARRAY, 0, gl.RG8, 1, 1, MAXC, 0, gl.RG, gl.UNSIGNED_BYTE, null);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    this.maskCanvas = new OffscreenCanvas(1, 1);

    const mk1 = () => {
      const t = gl.createTexture()!;
      gl.bindTexture(gl.TEXTURE_2D, t);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
      this.texParams(gl.LINEAR);
      return t;
    };
    this.skyTex = mk1();
    this.lutTex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_3D, this.lutTex);
    gl.texImage3D(gl.TEXTURE_3D, 0, gl.RGB16F, 1, 1, 1, 0, gl.RGB, gl.FLOAT, new Float32Array(3));
    for (const p of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T, gl.TEXTURE_WRAP_R]) gl.texParameteri(gl.TEXTURE_3D, p, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_3D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_3D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    this.skyMaskTex = mk1();
  }

  private compile(fs: string): Prog {
    const gl = this.gl;
    const mk = (type: number, src: string) => {
      const s = gl.createShader(type)!;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
        const log = gl.getShaderInfoLog(s);
        console.error(log, src);
        throw new Error("Shader: " + log);
      }
      return s;
    };
    const p = gl.createProgram()!;
    gl.attachShader(p, mk(gl.VERTEX_SHADER, VS));
    gl.attachShader(p, mk(gl.FRAGMENT_SHADER, fs));
    gl.bindAttribLocation(p, 0, "aPos");
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error("Link: " + gl.getProgramInfoLog(p));
    return { p, u: new Map() };
  }

  private texParams(filter: number) {
    const gl = this.gl;
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  }

  private target(old: Target | null, w: number, h: number, fmt: "f16" | "u8"): Target {
    const gl = this.gl;
    w = Math.max(1, Math.round(w));
    h = Math.max(1, Math.round(h));
    if (old && old.w === w && old.h === h) return old;
    if (old) {
      gl.deleteTexture(old.tex);
      gl.deleteFramebuffer(old.fbo);
    }
    const tex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    if (fmt === "f16") gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA16F, w, h, 0, gl.RGBA, gl.HALF_FLOAT, null);
    else gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    this.texParams(gl.LINEAR);
    const fbo = gl.createFramebuffer()!;
    gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
    return { tex, fbo, w, h };
  }

  private u(prog: Prog, name: string) {
    if (!prog.u.has(name)) prog.u.set(name, this.gl.getUniformLocation(prog.p, name));
    return prog.u.get(name)!;
  }

  private use(name: string) {
    const prog = this.progs[name];
    this.gl.useProgram(prog.p);
    return prog;
  }

  private bindTex(prog: Prog, name: string, unit: number, tex: WebGLTexture, array = false) {
    const gl = this.gl;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(array ? gl.TEXTURE_2D_ARRAY : gl.TEXTURE_2D, tex);
    gl.uniform1i(this.u(prog, name), unit);
  }

  private draw(t: Target | null, w?: number, h?: number) {
    const gl = this.gl;
    gl.bindFramebuffer(gl.FRAMEBUFFER, t ? t.fbo : null);
    gl.viewport(0, 0, t ? t.w : w!, t ? t.h : h!);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  /** Upload a new source image (camera RGB half floats, interleaved). */
  /**
   * Upload a large source image into a fresh texture in horizontal strips, one strip per
   * animation frame, so the UI thread never stalls on a single huge texImage2D (full-res
   * RAWs are 100+ MB). Pass the result to setImage(..., tex). Returns null if `cancelled()`.
   */
  async uploadSource(w: number, h: number, data: Uint16Array, cancelled: () => boolean = () => false): Promise<WebGLTexture | null> {
    const gl = this.gl;
    const tex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGB16F, w, h);
    const rows = Math.max(1, Math.floor((4 * 1024 * 1024) / (w * 6))); // ~4 MB per strip
    for (let y = 0; y < h; y += rows) {
      if (cancelled()) {
        gl.deleteTexture(tex);
        return null;
      }
      const n = Math.min(rows, h - y);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 2);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, y, w, n, gl.RGB, gl.HALF_FLOAT, data, y * w * 3);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
      await new Promise((r) => requestAnimationFrame(() => r(null)));
    }
    return tex;
  }

  private srcImmutable = false;

  setImage(info: DevelopInfo, w: number, h: number, data: Uint16Array, tex?: WebGLTexture) {
    const gl = this.gl;
    this.info = info;
    this.srcW = w;
    this.srcH = h;
    if (tex) {
      if (this.src) gl.deleteTexture(this.src);
      this.src = tex;
      this.srcImmutable = true;
      gl.bindTexture(gl.TEXTURE_2D, this.src);
    } else {
      // textures from uploadSource use immutable storage (texStorage2D): texImage2D on them
      // fails silently and the old image stays, so always allocate a fresh one in that case
      if (!this.src || this.srcImmutable) {
        if (this.src) gl.deleteTexture(this.src);
        this.src = gl.createTexture()!;
      }
      this.srcImmutable = false;
      gl.bindTexture(gl.TEXTURE_2D, this.src);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 2);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB16F, w, h, 0, gl.RGB, gl.HALF_FLOAT, data);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    }
    this.texParams(gl.LINEAR);
    this.prep = this.target(this.prep, w, h, "f16");
    this.graded = this.target(this.graded, w, h, "u8");
    const w4 = Math.ceil(w / 4), h4 = Math.ceil(h / 4);
    this.d4 = this.target(this.d4, w4, h4, "f16");
    this.d4b = this.target(this.d4b, w4, h4, "f16");
    this.blurS = this.target(this.blurS, w4, h4, "f16");
    const w16 = Math.ceil(w4 / 4), h16 = Math.ceil(h4 / 4);
    this.d16 = this.target(this.d16, w16, h16, "f16");
    this.d16b = this.target(this.d16b, w16, h16, "f16");
    this.blurL = this.target(this.blurL, w16, h16, "f16");
    // mask layers
    const s = Math.min(1, MASK_RES / Math.max(w, h));
    this.maskW = Math.max(1, Math.round(w * s));
    this.maskH = Math.max(1, Math.round(h * s));
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, this.maskTex);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.texImage3D(gl.TEXTURE_2D_ARRAY, 0, gl.RG8, this.maskW, this.maskH, MAXC, 0, gl.RG, gl.UNSIGNED_BYTE, null);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    this.maskCanvas = new OffscreenCanvas(this.maskW, this.maskH);
    this.maskKeys = [];
    this.skyMaskKey = "";
    this.dirty = true;
  }

  setEdits(e: Edits) {
    this.edits = e;
    this.dirty = true;
  }

  /** Mark only mask brush layers for re-rasterisation. */
  invalidateMasks() {
    this.maskKeys = [];
    this.dirty = true;
  }

  geometry(cropTool = false): Geometry {
    const W = this.srcW, H = this.srcH;
    const c = this.edits?.crop;
    if (!c) return { outW: W, outH: H, cx: W / 2, cy: H / 2, angle: 0 };
    const a = (c.angle * Math.PI) / 180;
    if (cropTool) {
      // whole rotated image, axis-aligned bounding box
      const cs = Math.abs(Math.cos(a)), sn = Math.abs(Math.sin(a));
      return { outW: W * cs + H * sn, outH: W * sn + H * cs, cx: W / 2, cy: H / 2, angle: a };
    }
    return { outW: c.w * W, outH: c.h * H, cx: c.cx * W, cy: c.cy * H, angle: a };
  }

  private uploadCurve(e: Edits) {
    const key = JSON.stringify(e.curve);
    if (key === this.curveKey) return;
    this.curveKey = key;
    const N = 1024;
    const m = curveEval(e.curve.master, N);
    const r = curveEval(e.curve.r, N), g = curveEval(e.curve.g, N), b = curveEval(e.curve.b, N);
    const data = new Float32Array(N * 4);
    const look = (lut: Float32Array, x: number) => {
      const f = Math.min(1, Math.max(0, x)) * (N - 1);
      const i = Math.floor(f);
      const t = f - i;
      return lut[i] * (1 - t) + lut[Math.min(N - 1, i + 1)] * t;
    };
    for (let i = 0; i < N; i++) {
      const v = m[i];
      data[i * 4] = look(r, v);
      data[i * 4 + 1] = look(g, v);
      data[i * 4 + 2] = look(b, v);
      data[i * 4 + 3] = 1;
    }
    const gl = this.gl;
    gl.bindTexture(gl.TEXTURE_2D, this.curveTex);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, N, 1, gl.RGBA, gl.FLOAT, data);
  }

  /** Fetch AI raster masks (and the sky mask) referenced by the edits. */
  async loadRasterMasks(photoId: number, e: Edits) {
    const keys = new Set<string>();
    for (const m of e.masks) for (const c of m.comps) if (c.type === "ai" && c.ai?.key) keys.add(c.ai.key);
    if (e.sky?.maskKey) keys.add(e.sky.maskKey);
    await Promise.all(
      [...keys]
        .filter((k) => !this.rasters.has(k))
        .map(async (k) => {
          try {
            const r = await fetch(maskUrl(photoId, k));
            if (!r.ok) return;
            this.rasters.set(k, await createImageBitmap(await r.blob()));
          } catch (err) {
            console.warn("mask", k, err);
          }
        }),
    );
    this.maskKeys = [];
    this.skyMaskKey = "";
    this.dirty = true;
  }

  hasRaster(key: string) {
    return this.rasters.has(key);
  }

  clearRasters() {
    for (const b of this.rasters.values()) b.close();
    this.rasters.clear();
    this.maskKeys = [];
    this.skyMaskKey = "";
  }

  /** Replacement sky image (or null to disable). */
  setSkyImage(key: string, img: ImageBitmap | null) {
    const gl = this.gl;
    this.skyKey = img ? key : "";
    this.dirty = true;
    if (!img) return;
    gl.bindTexture(gl.TEXTURE_2D, this.skyTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, img);
    this.skySize = { w: img.width, h: img.height };
  }

  /** Camera-JPEG look LUT (33^3 RGB, red fastest) or null. */
  setLook(key: string, lut: Float32Array | null) {
    const gl = this.gl;
    this.lutKey = lut ? key : "";
    this.dirty = true;
    if (!lut) return;
    gl.bindTexture(gl.TEXTURE_3D, this.lutTex);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    gl.texImage3D(gl.TEXTURE_3D, 0, gl.RGB16F, 33, 33, 33, 0, gl.RGB, gl.FLOAT, lut);
  }

  get lookKey() {
    return this.lutKey;
  }

  get skyImageKey() {
    return this.skyKey;
  }

  /** Flattened component list of all visible masks (max MAXC). */
  private flatComps(masks: Mask[]) {
    const out: { m: number; c: Mask["comps"][number] }[] = [];
    this.maskMap = [];
    let mi = 0;
    masks.forEach((mask, idx) => {
      this.maskMap[idx] = -1;
      if (!mask.visible || !mask.comps.length || mi >= MAXM) return;
      this.maskMap[idx] = mi;
      for (const c of mask.comps) if (out.length < MAXC) out.push({ m: mi, c });
      mi++;
    });
    return { comps: out, count: mi };
  }

  /** Rasterise brush strokes / AI masks into the texture array (only changed layers). */
  private uploadMasks(masks: Mask[]) {
    const gl = this.gl;
    const W = this.maskW, H = this.maskH;
    const { comps } = this.flatComps(masks);
    comps.forEach(({ c }, i) => {
      let key = "";
      if (c.type === "brush") key = "b" + JSON.stringify(c.strokes);
      else if (c.type === "ai" && c.ai) key = "a" + c.ai.key + (this.rasters.has(c.ai.key) ? "1" : "0");
      if (this.maskKeys[i] === key) return;
      this.maskKeys[i] = key;
      if (!key) return;
      const out = new Uint8Array(W * H * 2);
      if (c.type === "brush") {
        const add = rasterStrokes(c.strokes.filter((s) => !s.erase), W, H);
        const erase = rasterStrokes(c.strokes.filter((s) => s.erase), W, H);
        for (let p = 0, n = W * H; p < n; p++) {
          out[p * 2] = add ? add[p * 4 + 3] : 0;
          out[p * 2 + 1] = erase ? erase[p * 4 + 3] : 0;
        }
      } else {
        const img = this.rasters.get(c.ai!.key);
        if (img) {
          const ctx = this.maskCanvas.getContext("2d", { willReadFrequently: true })!;
          ctx.clearRect(0, 0, W, H);
          ctx.drawImage(img, 0, 0, W, H);
          const d = ctx.getImageData(0, 0, W, H).data;
          for (let p = 0, n = W * H; p < n; p++) out[p * 2] = d[p * 4];
        }
      }
      gl.bindTexture(gl.TEXTURE_2D_ARRAY, this.maskTex);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
      gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, 0, i, W, H, 1, gl.RG, gl.UNSIGNED_BYTE, out);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    });
  }

  private uploadSkyMask(e: Edits) {
    const key = e.sky?.maskKey ?? "";
    const img = key ? this.rasters.get(key) : undefined;
    const k = key + (img ? "1" : "0");
    if (k === this.skyMaskKey) return;
    this.skyMaskKey = k;
    if (!img) return;
    const gl = this.gl;
    gl.bindTexture(gl.TEXTURE_2D, this.skyMaskTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, img);
  }

  private setMaskUniforms(prog: Prog, masks: Mask[], withAdj: boolean) {
    const gl = this.gl;
    const { comps, count } = this.flatComps(masks);
    gl.uniform1i(this.u(prog, "uCompCount"), comps.length);
    gl.uniform1i(this.u(prog, "uMaskCount"), count);
    gl.uniform2f(this.u(prog, "uSrcPx"), this.srcW, this.srcH);
    const info = new Int32Array(MAXC * 4), geo = new Float32Array(MAXC * 4), geo2 = new Float32Array(MAXC * 4);
    comps.forEach(({ m, c }, i) => {
      const type = c.type === "linear" ? 1 : c.type === "radial" ? 2 : c.type === "brush" ? 3 : 4;
      const mode = c.mode === "add" ? 0 : c.mode === "subtract" ? 1 : 2;
      info.set([type, mode, c.invert ? 1 : 0, m], i * 4);
      geo.set(c.geo, i * 4);
      geo2.set([(c.angle * Math.PI) / 180, c.feather / 100, 0, 0], i * 4);
    });
    gl.uniform4iv(this.u(prog, "uCompInfo"), info);
    gl.uniform4fv(this.u(prog, "uCompGeo"), geo);
    gl.uniform4fv(this.u(prog, "uCompGeo2"), geo2);
    const amt = new Float32Array(MAXM);
    const A = new Float32Array(MAXM * 4), B = new Float32Array(MAXM * 4), C = new Float32Array(MAXM * 4);
    masks.forEach((mask, idx) => {
      const i = this.maskMap[idx];
      if (i === undefined || i < 0) return;
      amt[i] = mask.amount / 100;
      const a = mask.adj;
      A.set([a.exposure, a.contrast / 100, a.highlights / 100, a.shadows / 100], i * 4);
      B.set([a.temp / 100, a.tint / 100, a.saturation / 100, a.clarity / 100], i * 4);
      C.set([a.dehaze / 100, a.texture / 100, 0, 0], i * 4);
    });
    gl.uniform1fv(this.u(prog, "uMaskAmt"), amt);
    if (withAdj) {
      gl.uniform4fv(this.u(prog, "uMaskA"), A);
      gl.uniform4fv(this.u(prog, "uMaskB"), B);
      gl.uniform4fv(this.u(prog, "uMaskC"), C);
    }
    this.bindTex(prog, "uMaskTex", 7, this.maskTex, true);
  }

  /** Run the processing passes if edits changed. */
  process(force = false) {
    if (!this.src || !this.info || !this.edits || !this.prep) return;
    if (!this.dirty && !force) return;
    this.dirty = false;
    const gl = this.gl;
    const e = this.edits;
    const info = this.info;
    gl.bindVertexArray(this.vao);
    const long = Math.max(this.srcW, this.srcH);

    // --- prep ---
    let p = this.use("prep");
    this.bindTex(p, "uSrc", 0, this.src);
    gl.uniformMatrix3fv(this.u(p, "uCam2Rgb"), true, new Float32Array(info.camToRgb));
    let wb: number[] = [1, 1, 1];
    let gain = [1, 1, 1];
    if (info.isRaw) {
      wb = e.wbMode === "asShot" ? [...info.asShotWb] : wbMultipliers(info.xyzToCam, e.temp, e.tint);
      const mn = Math.min(wb[0], wb[1], wb[2]);
      wb = wb.map((x) => x / mn);
    } else if (e.temp !== 0 || e.tint !== 0) {
      const t = e.temp / 100, n = e.tint / 100;
      gain = [Math.exp(0.35 * t), Math.exp(-0.3 * n), Math.exp(-0.35 * t)];
      const l = gain[0] * 0.2627 + gain[1] * 0.678 + gain[2] * 0.0593;
      gain = gain.map((x) => x / l);
    }
    gl.uniform3fv(this.u(p, "uWb"), wb);
    gl.uniform3fv(this.u(p, "uGain"), gain);
    gl.uniform1i(this.u(p, "uIsRaw"), info.isRaw ? 1 : 0);
    const baseline = info.isRaw ? 0.35 : 0;
    gl.uniform1f(this.u(p, "uExposure"), Math.pow(2, e.exposure + baseline));
    const sky = e.sky;
    this.uploadSkyMask(e);
    const skyOn = !!sky && !!this.skyKey && this.skyKey === sky.path && this.rasters.has(sky.maskKey) && sky.amount > 0;
    gl.uniform1i(this.u(p, "uSkyOn"), skyOn ? 1 : 0);
    gl.uniform2f(this.u(p, "uSrcSize"), this.srcW, this.srcH);
    this.bindTex(p, "uSkyTex", 1, this.skyTex);
    this.bindTex(p, "uSkyMask", 2, this.skyMaskTex);
    if (sky && skyOn) {
      const W = this.srcW, H = this.srcH;
      const sw = W * (sky.scale / 100);
      const sh = sw * (this.skySize.h / this.skySize.w);
      const x0 = (W - sw) / 2 + (sky.offsetX / 100) * W * 0.5;
      const y0 = (sky.offsetY / 100) * H * 0.5;
      gl.uniform4f(this.u(p, "uSkyPos"), x0, y0, sw, sh);
      const t = sky.temp / 100;
      const g = [Math.exp(0.3 * t), 1, Math.exp(-0.3 * t)];
      const k = Math.pow(2, sky.exposure + sky.matched);
      gl.uniform3f(this.u(p, "uSkyGain"), g[0] * k, g[1] * k, g[2] * k);
      gl.uniform2f(this.u(p, "uSkyEdge"), 0.02 + (sky.edge / 100) * 0.45, sky.amount / 100);
    }
    this.draw(this.prep);

    // --- downsample + blurs ---
    p = this.use("down");
    this.bindTex(p, "uTex", 0, this.prep.tex);
    gl.uniform2f(this.u(p, "uTexel"), 1 / this.prep.w, 1 / this.prep.h);
    this.draw(this.d4);
    this.bindTex(p, "uTex", 0, this.d4!.tex);
    gl.uniform2f(this.u(p, "uTexel"), 1 / this.d4!.w, 1 / this.d4!.h);
    this.draw(this.d16);

    p = this.use("blur");
    const blur = (src: Target, tmp: Target, dst: Target, sigma: number, range: number) => {
      gl.uniform1f(this.u(p, "uSigma"), Math.max(0.5, sigma));
      gl.uniform1f(this.u(p, "uRange"), range);
      this.bindTex(p, "uTex", 0, src.tex);
      gl.uniform2f(this.u(p, "uDir"), 1 / src.w, 0);
      this.draw(tmp);
      this.bindTex(p, "uTex", 0, tmp.tex);
      gl.uniform2f(this.u(p, "uDir"), 0, 1 / tmp.h);
      this.draw(dst);
    };
    blur(this.d4!, this.d4b!, this.blurS!, (0.004 * long) / 4, 0);
    blur(this.d16!, this.d16b!, this.blurL!, (0.03 * long) / 16, 1.2);

    // --- main ---
    this.uploadCurve(e);
    this.uploadMasks(e.masks);
    p = this.use("main");
    this.bindTex(p, "uPrep", 0, this.prep.tex);
    this.bindTex(p, "uBlurS", 1, this.blurS!.tex);
    this.bindTex(p, "uBlurL", 2, this.blurL!.tex);
    this.bindTex(p, "uCurve", 3, this.curveTex);
    gl.uniform2f(this.u(p, "uTexel"), 1 / this.srcW, 1 / this.srcH);
    gl.uniform1i(this.u(p, "uToneMap"), info.isRaw ? 1 : 0);
    const lookOn = info.isRaw && e.profile?.kind === "jpeg" && !!e.profile.key && this.lutKey === e.profile.key;
    gl.uniform1f(this.u(p, "uLutAmt"), lookOn ? e.profile.amount / 100 : 0);
    gl.activeTexture(gl.TEXTURE6);
    gl.bindTexture(gl.TEXTURE_3D, this.lutTex);
    gl.uniform1i(this.u(p, "uLut"), 6);
    const f = (n: string, v: number) => gl.uniform1f(this.u(p, n), v);
    f("uContrast", e.contrast / 100);
    f("uHighlights", e.highlights / 100);
    f("uShadows", e.shadows / 100);
    f("uWhites", e.whites / 100);
    f("uBlacks", e.blacks / 100);
    f("uTexture", e.texture / 100);
    f("uClarity", e.clarity / 100);
    f("uDehaze", e.dehaze / 100);
    f("uVibrance", e.vibrance / 100);
    f("uSaturation", e.saturation / 100);
    gl.uniform1i(this.u(p, "uBW"), e.bw ? 1 : 0);
    gl.uniform1fv(this.u(p, "uHue"), e.hsl.hue.map((x) => x / 100));
    gl.uniform1fv(this.u(p, "uSat"), e.hsl.sat.map((x) => x / 100));
    gl.uniform1fv(this.u(p, "uLumA"), e.hsl.lum.map((x) => x / 100));
    const grade = (name: string, g: { h: number; s: number; l: number }) => {
      const a = ((g.h + 25) * Math.PI) / 180;
      const s = (g.s / 100) * 0.08;
      gl.uniform4f(this.u(p, name), Math.cos(a) * s, Math.sin(a) * s, g.l / 100, 0);
    };
    grade("uGradeS", e.grading.shadows);
    grade("uGradeM", e.grading.mids);
    grade("uGradeH", e.grading.highs);
    grade("uGradeG", e.grading.global);
    gl.uniform2f(this.u(p, "uGradeBB"), e.grading.blending / 100, e.grading.balance / 100);
    // sharpening radius scales with processing resolution relative to full size
    const resScale = this.srcW / Math.max(1, info.fullWidth);
    gl.uniform4f(
      this.u(p, "uSharp"),
      (e.sharpen / 150) * Math.min(1, 0.4 + resScale),
      Math.max(0.5, e.sharpenRadius * Math.max(resScale, 0.35)),
      e.sharpenDetail / 100,
      e.sharpenMasking / 100,
    );
    gl.uniform2f(this.u(p, "uNR"), e.nrLuma / 100, e.nrColor / 100);
    this.setMaskUniforms(p, e.masks, true);
    this.draw(this.graded);
  }

  /** Draw the processed image to a target (screen if null). */
  drawFinal(view: View, targetW: number, targetH: number, fbo: Target | null = null, flipY = true, bg = [0.11, 0.11, 0.115]) {
    if (!this.graded || !this.edits) return;
    const gl = this.gl;
    const e = this.edits;
    gl.bindVertexArray(this.vao);
    const p = this.use("final");
    this.bindTex(p, "uGraded", 0, this.graded.tex);
    const geo = this.geometry(view.cropTool);
    gl.uniform2f(this.u(p, "uCanvas"), targetW, targetH);
    gl.uniform2f(this.u(p, "uOffset"), view.offsetX, view.offsetY);
    gl.uniform1f(this.u(p, "uScale"), view.scale);
    gl.uniform2f(this.u(p, "uOut"), geo.outW, geo.outH);
    gl.uniform2f(this.u(p, "uCropC"), geo.cx, geo.cy);
    gl.uniform1f(this.u(p, "uAngle"), geo.angle);
    gl.uniform1i(this.u(p, "uFlipY"), flipY ? 1 : 0);
    gl.uniform3fv(this.u(p, "uBg"), bg);
    const vigOn = !view.cropTool;
    gl.uniform4f(this.u(p, "uVig"), vigOn ? e.vignette / 100 : 0, e.vigMidpoint / 100, e.vigRoundness / 100, e.vigFeather / 100);
    gl.uniform3f(this.u(p, "uGrain"), e.grain / 100, e.grainSize / 100, e.grainRough / 100);
    gl.uniform1f(this.u(p, "uSeed"), 0.37);
    gl.uniform1i(this.u(p, "uOverlay"), view.overlayMask >= 0 ? (this.maskMap[view.overlayMask] ?? -1) : -1);
    this.setMaskUniforms(p, e.masks, false);
    if (fbo) this.draw(fbo);
    else this.draw(null, targetW, targetH);
  }

  /** Render the final (cropped) image at the given size and return RGBA8 rows top-to-bottom. */
  renderPixels(maxLong: number): { w: number; h: number; data: Uint8Array } {
    this.process();
    const geo = this.geometry(false);
    const s = Math.min(1, maxLong / Math.max(geo.outW, geo.outH));
    const w = Math.max(1, Math.round(geo.outW * s)), h = Math.max(1, Math.round(geo.outH * s));
    const t = this.target(null, w, h, "u8");
    this.drawFinal({ scale: w / geo.outW, offsetX: 0, offsetY: 0, cropTool: false, overlayMask: -1 }, w, h, t, false);
    const gl = this.gl;
    const data = new Uint8Array(w * h * 4);
    gl.bindFramebuffer(gl.FRAMEBUFFER, t.fbo);
    gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, data);
    gl.deleteTexture(t.tex);
    gl.deleteFramebuffer(t.fbo);
    return { w, h, data };
  }

  /** Luminance + RGB histogram of the graded image (256 bins each). */
  histogram(): { r: Uint32Array; g: Uint32Array; b: Uint32Array; l: Uint32Array } | null {
    if (!this.graded) return null;
    const gl = this.gl;
    const geo = this.geometry(false);
    const s = Math.min(1, 256 / Math.max(geo.outW, geo.outH));
    const w = Math.max(1, Math.round(geo.outW * s)), h = Math.max(1, Math.round(geo.outH * s));
    const t = this.target(null, w, h, "u8");
    const e = this.edits!;
    const saved = { v: e.vignette };
    this.drawFinal({ scale: w / geo.outW, offsetX: 0, offsetY: 0, cropTool: false, overlayMask: -1 }, w, h, t, false);
    void saved;
    const data = new Uint8Array(w * h * 4);
    gl.bindFramebuffer(gl.FRAMEBUFFER, t.fbo);
    gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, data);
    gl.deleteTexture(t.tex);
    gl.deleteFramebuffer(t.fbo);
    const r = new Uint32Array(256), g = new Uint32Array(256), b = new Uint32Array(256), l = new Uint32Array(256);
    for (let i = 0; i < data.length; i += 4) {
      r[data[i]]++;
      g[data[i + 1]]++;
      b[data[i + 2]]++;
      l[Math.round(data[i] * 0.299 + data[i + 1] * 0.587 + data[i + 2] * 0.114)]++;
    }
    return { r, g, b, l };
  }

  dispose() {
    const ext = this.gl.getExtension("WEBGL_lose_context");
    ext?.loseContext();
  }
}

/** Rasterise brush strokes into an RGBA buffer (alpha = coverage). */
function rasterStrokes(strokes: { size: number; feather: number; flow: number; pts: number[] }[], W: number, H: number) {
  if (!strokes.length) return null;
  const c = new OffscreenCanvas(W, H);
  const ctx = c.getContext("2d")!;
  for (const s of strokes) {
    const r = Math.max(0.5, s.size * W);
    const inner = Math.max(0, 1 - s.feather);
    const dab = new OffscreenCanvas(Math.ceil(r * 2) + 2, Math.ceil(r * 2) + 2);
    const dctx = dab.getContext("2d")!;
    const grad = dctx.createRadialGradient(r + 1, r + 1, r * inner, r + 1, r + 1, r);
    grad.addColorStop(0, "rgba(255,255,255,1)");
    grad.addColorStop(1, "rgba(255,255,255,0)");
    dctx.fillStyle = grad;
    dctx.fillRect(0, 0, dab.width, dab.height);
    // per-stroke layer so flow doesn't accumulate within a stroke beyond its value
    const layer = new OffscreenCanvas(W, H);
    const lctx = layer.getContext("2d")!;
    const step = Math.max(1, r * 0.2);
    let px = -1, py = -1;
    for (let i = 0; i < s.pts.length; i += 2) {
      const x = s.pts[i] * W, y = s.pts[i + 1] * H;
      if (px < 0) {
        lctx.drawImage(dab, x - r - 1, y - r - 1);
      } else {
        const d = Math.hypot(x - px, y - py);
        const n = Math.max(1, Math.floor(d / step));
        for (let k = 1; k <= n; k++) {
          const t = k / n;
          lctx.drawImage(dab, px + (x - px) * t - r - 1, py + (y - py) * t - r - 1);
        }
      }
      px = x;
      py = y;
    }
    ctx.globalAlpha = s.flow;
    ctx.drawImage(layer, 0, 0);
    ctx.globalAlpha = 1;
  }
  return ctx.getImageData(0, 0, W, H).data;
}
