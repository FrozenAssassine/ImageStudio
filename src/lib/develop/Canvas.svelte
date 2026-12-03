<script lang="ts">
  import { onMount } from "svelte";
  import { dev, attachCanvas, detachCanvas, getRenderer, commit, preview, loadFullRes, addComponent, applyRetouch, applyClone } from "./dev.svelte";
  import type { Mask, MaskComp, Crop } from "../edits";
  import { clampCrop, fitCrop, aspectValue } from "./crop";
  import { toast } from "../state.svelte";

  let wrap: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let cw = $state(800);
  let ch = $state(600);
  let dpr = $state(window.devicePixelRatio || 1);
  let pan = $state({ x: 0, y: 0 });
  let raf = 0;
  let histTimer: number | undefined;
  let tick = $state(0); // bumps after each render so overlays recompute
  let hoverPin = $state(-1);
  let cursor = $state<{ x: number; y: number } | null>(null);

  onMount(() => {
    try {
      attachCanvas(canvas);
    } catch (e) {
      dev.error = String(e);
    }
    const ro = new ResizeObserver(() => {
      cw = wrap.clientWidth;
      ch = wrap.clientHeight;
      dpr = window.devicePixelRatio || 1;
      schedule();
    });
    ro.observe(wrap);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(raf);
      detachCanvas();
    };
  });

  // --- view transform -------------------------------------------------------

  const cropTool = $derived(dev.tool === "crop");

  function geo() {
    const r = getRenderer();
    return r && r.srcW ? r.geometry(cropTool) : null;
  }

  function viewParams() {
    const g = geo();
    const W = cw * dpr, H = ch * dpr;
    if (!g) return { scale: 1, offsetX: 0, offsetY: 0, g: null };
    const pad = 24 * dpr;
    let scale: number;
    if (dev.zoom === "fit" || cropTool) {
      scale = Math.min((W - pad * 2) / g.outW, (H - pad * 2) / g.outH);
      return { scale, offsetX: (W - g.outW * scale) / 2, offsetY: (H - g.outH * scale) / 2, g };
    }
    const r = getRenderer()!;
    scale = (dev.zoomK * (r.info?.fullWidth ?? r.srcW)) / r.srcW;
    const ox = (W - g.outW * scale) / 2 + pan.x * dpr;
    const oy = (H - g.outH * scale) / 2 + pan.y * dpr;
    return { scale, offsetX: ox, offsetY: oy, g };
  }

  /** css px -> normalized source coords */
  function toSrc(x: number, y: number): [number, number] {
    const v = viewParams();
    const r = getRenderer();
    if (!v.g || !r) return [0, 0];
    const ox = (x * dpr - v.offsetX) / v.scale - v.g.outW / 2;
    const oy = (y * dpr - v.offsetY) / v.scale - v.g.outH / 2;
    const c = Math.cos(v.g.angle), s = Math.sin(v.g.angle);
    const sx = v.g.cx + c * ox - s * oy;
    const sy = v.g.cy + s * ox + c * oy;
    return [sx / r.srcW, sy / r.srcH];
  }

  /** normalized source coords -> css px */
  function toView(u: number, w: number): [number, number] {
    const v = viewParams();
    const r = getRenderer();
    if (!v.g || !r) return [0, 0];
    const dx = u * r.srcW - v.g.cx, dy = w * r.srcH - v.g.cy;
    const c = Math.cos(-v.g.angle), s = Math.sin(-v.g.angle);
    const ox = c * dx - s * dy + v.g.outW / 2;
    const oy = s * dx + c * dy + v.g.outH / 2;
    return [(v.offsetX + ox * v.scale) / dpr, (v.offsetY + oy * v.scale) / dpr];
  }

  // --- rendering ------------------------------------------------------------

  function schedule() {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(render);
  }

  function render() {
    const r = getRenderer();
    if (!r || !canvas) return;
    const W = Math.round(cw * dpr), H = Math.round(ch * dpr);
    if (canvas.width !== W || canvas.height !== H) {
      canvas.width = W;
      canvas.height = H;
    }
    if (!r.srcW) return;
    r.process();
    const v = viewParams();
    const overlay = dev.activeMask >= 0 && (dev.showOverlay || hoverPin === dev.activeMask) ? dev.activeMask : hoverPin;
    void overlay;
    r.drawFinal({ scale: v.scale, offsetX: v.offsetX, offsetY: v.offsetY, cropTool, overlayMask: overlay }, W, H);
    tick++;
    clearTimeout(histTimer);
    histTimer = window.setTimeout(() => {
      dev.histogram = r.histogram();
      r.drawFinal({ scale: v.scale, offsetX: v.offsetX, offsetY: v.offsetY, cropTool, overlayMask: overlay }, W, H);
    }, 180);
  }

  $effect(() => {
    // dependencies that require a redraw
    void dev.version;
    void dev.zoom;
    void dev.zoomK;
    void dev.tool;
    void dev.activeMask;
    void dev.showOverlay;
    void hoverPin;
    void pan.x;
    void pan.y;
    void cw;
    void ch;
    schedule();
  });

  $effect(() => {
    if (dev.zoom === "100") loadFullRes();
  });
  // returning to "fit" resets the pan so the next centred zoom starts in the middle
  $effect(() => {
    if (dev.zoom === "fit") pan = { x: 0, y: 0 };
  });
  $effect(() => {
    void dev.photoId;
    pan = { x: 0, y: 0 };
  });

  // --- crop -----------------------------------------------------------------

  function aspectRatio(c: Crop) {
    const r = getRenderer()!;
    return aspectValue(c, r.srcW, r.srcH);
  }

  /** crop rect in view (css px) for the crop tool: axis-aligned */
  function cropRectView() {
    const c = dev.edits.crop;
    const r = getRenderer();
    if (!c || !r || !r.srcW) return null;
    const [x, y] = toView(c.cx, c.cy);
    const v = viewParams();
    const w = (c.w * r.srcW * v.scale) / dpr, h = (c.h * r.srcH * v.scale) / dpr;
    return { x: x - w / 2, y: y - h / 2, w, h };
  }

  // --- pointer interactions -------------------------------------------------

  type Drag =
    | { kind: "pan"; sx: number; sy: number; px: number; py: number; moved: boolean }
    | { kind: "crop"; handle: string; sx: number; sy: number; start: Crop }
    | { kind: "linear"; part: "p1" | "p2" | "mid" | "new"; sx: number; sy: number; start: number[] }
    | { kind: "radial"; part: "c" | "rx" | "ry" | "new" | "rot"; sx: number; sy: number; start: number[]; angle: number }
    | { kind: "brush" }
    | { kind: "retouch" }
    | { kind: "clone" };
  let drag: Drag | null = null;

  function pos(e: PointerEvent): [number, number] {
    const b = wrap.getBoundingClientRect();
    return [e.clientX - b.left, e.clientY - b.top];
  }

  const activeMask = $derived(dev.activeMask >= 0 ? dev.edits.masks[dev.activeMask] : null);
  const activeComp = $derived(activeMask && dev.activeComp >= 0 ? (activeMask.comps[dev.activeComp] ?? null) : null);
  const brushing = $derived(
    !cropTool && (dev.tool === "brush" || dev.tool === "retouch" || dev.tool === "clone" || (dev.tool === "none" && activeComp?.type === "brush")),
  );

  function down(e: PointerEvent) {
    if (e.button !== 0 && e.button !== 1) return;
    const [x, y] = pos(e);
    wrap.setPointerCapture(e.pointerId);
    const [u, v] = toSrc(x, y);

    if (e.button === 1 || (dev.zoom === "100" && dev.tool === "none" && activeComp?.type !== "brush")) {
      drag = { kind: "pan", sx: x, sy: y, px: pan.x, py: pan.y, moved: false };
      return;
    }

    if (dev.tool === "crop" && dev.edits.crop) {
      const rc = cropRectView();
      if (!rc) return;
      const tol = 10;
      const nearL = Math.abs(x - rc.x) < tol, nearR = Math.abs(x - (rc.x + rc.w)) < tol;
      const nearT = Math.abs(y - rc.y) < tol, nearB = Math.abs(y - (rc.y + rc.h)) < tol;
      const inX = x > rc.x - tol && x < rc.x + rc.w + tol, inY = y > rc.y - tol && y < rc.y + rc.h + tol;
      let handle = "";
      if (inX && inY) {
        handle = (nearT ? "t" : nearB ? "b" : "") + (nearL ? "l" : nearR ? "r" : "");
        if (!handle) handle = "move";
      } else handle = "rotate";
      drag = { kind: "crop", handle, sx: x, sy: y, start: { ...dev.edits.crop } };
      return;
    }

    if (dev.tool === "clone") {
      if (dev.aiBusy) return;
      if (e.altKey) {
        dev.cloneSrc = [u, v];
        dev.cloneOffset = null;
        return;
      }
      if (!dev.cloneSrc) {
        toast("Kopierstempel: erst mit Alt+Klick die Quelle festlegen");
        return;
      }
      if (!dev.cloneOffset) dev.cloneOffset = [dev.cloneSrc[0] - u, dev.cloneSrc[1] - v];
      dev.cloneStrokes.push({ erase: false, size: dev.brush.size, feather: dev.brush.feather, flow: 1, pts: [u, v] });
      drag = { kind: "clone" };
      return;
    }

    if (dev.tool === "retouch") {
      if (dev.aiBusy) return;
      dev.retouchStrokes.push({ erase: false, size: dev.brush.size, feather: 0, flow: 1, pts: [u, v] });
      drag = { kind: "retouch" };
      return;
    }

    // pins select masks
    if (hoverPin >= 0) {
      dev.activeMask = hoverPin;
      dev.activeComp = 0;
      const c = dev.edits.masks[hoverPin].comps[0];
      if (c?.type === "linear") drag = { kind: "linear", part: "mid", sx: x, sy: y, start: [...c.geo] };
      else if (c?.type === "radial") drag = { kind: "radial", part: "c", sx: x, sy: y, start: [...c.geo], angle: c.angle };
      return;
    }

    const c = activeComp;
    if (dev.tool === "brush" || (dev.tool === "none" && c?.type === "brush")) {
      let target = c;
      if (!target || target.type !== "brush" || dev.addMode) target = addComponent("brush");
      const erase = dev.brush.erase !== e.altKey;
      target.strokes.push({ erase, size: dev.brush.size, feather: dev.brush.feather, flow: dev.brush.flow, pts: [u, v] });
      drag = { kind: "brush" };
      preview();
      return;
    }

    // handles of the active component
    if (c && c.type === "linear") {
      const [x1, y1] = toView(c.geo[0], c.geo[1]);
      const [x2, y2] = toView(c.geo[2], c.geo[3]);
      const near = (ax: number, ay: number) => Math.hypot(x - ax, y - ay) < 10;
      const mx = (x1 + x2) / 2, my = (y1 + y2) / 2;
      const part = near(x1, y1) ? "p1" : near(x2, y2) ? "p2" : near(mx, my) ? "mid" : null;
      if (part) {
        drag = { kind: "linear", part, sx: x, sy: y, start: [...c.geo] };
        return;
      }
    }
    if (c && c.type === "radial") {
      const hs = radialHandles(c);
      const near = (p: [number, number]) => Math.hypot(x - p[0], y - p[1]) < 10;
      const part = near(hs.c) ? "c" : near(hs.rx) ? "rx" : near(hs.ry) ? "ry" : near(hs.rot) ? "rot" : null;
      if (part) {
        drag = { kind: "radial", part, sx: x, sy: y, start: [...c.geo], angle: c.angle };
        return;
      }
    }

    if (dev.tool === "linear") {
      addComponent("linear", [u, v, u, v]);
      drag = { kind: "linear", part: "new", sx: x, sy: y, start: [u, v, u, v] };
      return;
    }
    if (dev.tool === "radial") {
      addComponent("radial", [u, v, 0.001, 0.001]);
      drag = { kind: "radial", part: "new", sx: x, sy: y, start: [u, v, 0, 0], angle: 0 };
      return;
    }

    if (dev.tool === "none") {
      drag = { kind: "pan", sx: x, sy: y, px: pan.x, py: pan.y, moved: false };
    }
  }

  function radialHandles(c: MaskComp) {
    const r = getRenderer()!;
    const a = (c.angle * Math.PI) / 180;
    const [cx, cy] = [c.geo[0], c.geo[1]];
    const pt = (dx: number, dy: number) => {
      const px = (dx * Math.cos(a) - dy * Math.sin(a)) / r.srcW;
      const py = (dx * Math.sin(a) + dy * Math.cos(a)) / r.srcH;
      return toView(cx + px, cy + py);
    };
    const RX = c.geo[2] * r.srcW, RY = c.geo[3] * r.srcH;
    return { c: toView(cx, cy), rx: pt(RX, 0), ry: pt(0, -RY), rot: pt(0, -RY - 30 * (r.srcW / 1000)) };
  }

  function move(e: PointerEvent) {
    const [x, y] = pos(e);
    cursor = { x, y };
    if (!drag) {
      updateHover(x, y);
      return;
    }
    const r = getRenderer();
    if (!r) return;
    if (drag.kind === "pan") {
      if (Math.hypot(x - drag.sx, y - drag.sy) > 3) drag.moved = true;
      if (dev.zoom === "100") pan = { x: drag.px + x - drag.sx, y: drag.py + y - drag.sy };
      return;
    }
    if (drag.kind === "crop") {
      cropDrag(drag, x, y, e.shiftKey);
      return;
    }
    const [u, v] = toSrc(x, y);
    if (drag.kind === "clone") {
      const s = dev.cloneStrokes[dev.cloneStrokes.length - 1];
      if (s) s.pts.push(u, v);
      return;
    }
    if (drag.kind === "retouch") {
      const s = dev.retouchStrokes[dev.retouchStrokes.length - 1];
      if (s) s.pts.push(u, v);
      return;
    }
    const c = activeComp;
    if (!c) return;
    if (drag.kind === "brush") {
      const s = c.strokes[c.strokes.length - 1];
      s.pts.push(u, v);
      preview();
      return;
    }
    const [su, sv] = toSrc(drag.sx, drag.sy);
    if (drag.kind === "linear") {
      const g = drag.start;
      if (drag.part === "new") c.geo = [g[0], g[1], u, v];
      else if (drag.part === "p1") c.geo = [u, v, g[2], g[3]];
      else if (drag.part === "p2") c.geo = [g[0], g[1], u, v];
      else {
        const du = u - su, dv = v - sv;
        c.geo = [g[0] + du, g[1] + dv, g[2] + du, g[3] + dv];
      }
      preview();
    } else if (drag.kind === "radial") {
      const g = drag.start;
      const a = (c.angle * Math.PI) / 180;
      const dx = (u - g[0]) * r.srcW, dy = (v - g[1]) * r.srcH;
      const lx = Math.cos(-a) * dx - Math.sin(-a) * dy;
      const ly = Math.sin(-a) * dx + Math.cos(-a) * dy;
      if (drag.part === "new") {
        const rad = Math.max(4, Math.hypot(dx, dy));
        const rx = e.shiftKey ? rad : Math.max(4, Math.abs(dx));
        const ry = e.shiftKey ? rad : Math.max(4, Math.abs(dy));
        c.geo = [g[0], g[1], rx / r.srcW, ry / r.srcH];
      } else if (drag.part === "c") {
        c.geo = [g[0] + (u - su), g[1] + (v - sv), g[2], g[3]];
      } else if (drag.part === "rx") {
        c.geo = [g[0], g[1], Math.max(4, Math.abs(lx)) / r.srcW, g[3]];
      } else if (drag.part === "ry") {
        c.geo = [g[0], g[1], g[2], Math.max(4, Math.abs(ly)) / r.srcH];
      } else if (drag.part === "rot") {
        c.angle = Math.round(((Math.atan2(dy, dx) * 180) / Math.PI + 90) * 10) / 10;
      }
      preview();
    }
  }

  function cropDrag(d: Extract<Drag, { kind: "crop" }>, x: number, y: number, free: boolean) {
    const r = getRenderer()!;
    const v = viewParams();
    const s = d.start;
    const k = dpr / v.scale;
    const dxs = (x - d.sx) * k, dys = (y - d.sy) * k;
    const W = r.srcW, H = r.srcH;
    const a = (s.angle * Math.PI) / 180;
    const cs = Math.cos(a), sn = Math.sin(a);
    if (d.handle === "rotate") {
      const [cx, cy] = toView(s.cx, s.cy);
      const a0 = Math.atan2(d.sy - cy, d.sx - cx), a1 = Math.atan2(y - cy, x - cx);
      let ang = s.angle - ((a1 - a0) * 180) / Math.PI;
      ang = Math.max(-45, Math.min(45, Math.round(ang * 10) / 10));
      dev.edits.crop = fitCrop({ ...s, angle: ang }, r.srcW, r.srcH);
      preview();
      return;
    }
    let left = (-s.w * W) / 2, right = (s.w * W) / 2, top = (-s.h * H) / 2, bottom = (s.h * H) / 2;
    if (d.handle === "move") {
      left += dxs;
      right += dxs;
      top += dys;
      bottom += dys;
    } else {
      if (d.handle.includes("l")) left += dxs;
      if (d.handle.includes("r")) right += dxs;
      if (d.handle.includes("t")) top += dys;
      if (d.handle.includes("b")) bottom += dys;
      const ratio = free ? null : aspectRatio(s);
      if (ratio) {
        const w = right - left, h = bottom - top;
        const horizontalOnly = !d.handle.includes("t") && !d.handle.includes("b");
        const verticalOnly = !d.handle.includes("l") && !d.handle.includes("r");
        if (horizontalOnly || (!verticalOnly && Math.abs(dxs) >= Math.abs(dys))) {
          const nh = w / ratio;
          if (d.handle.includes("t")) top = bottom - nh;
          else if (d.handle.includes("b")) bottom = top + nh;
          else {
            const mid = (top + bottom) / 2;
            top = mid - nh / 2;
            bottom = mid + nh / 2;
          }
        } else {
          const nw = h * ratio;
          if (d.handle.includes("l")) left = right - nw;
          else if (d.handle.includes("r")) right = left + nw;
          else {
            const mid = (left + right) / 2;
            left = mid - nw / 2;
            right = mid + nw / 2;
          }
        }
      }
    }
    if (right - left < 16 || bottom - top < 16) return;
    const ox = (left + right) / 2, oy = (top + bottom) / 2;
    const ncx = s.cx * W + cs * ox - sn * oy;
    const ncy = s.cy * H + sn * ox + cs * oy;
    const target: Crop = { ...s, cx: ncx / W, cy: ncy / H, w: (right - left) / W, h: (bottom - top) / H };
    dev.edits.crop = clampCrop(s, target, W, H);
    preview();
  }

  async function up(e: PointerEvent) {
    const d = drag;
    drag = null;
    try {
      wrap.releasePointerCapture(e.pointerId);
    } catch {}
    if (!d) return;
    if (d.kind === "pan") {
      if (!d.moved && dev.tool === "none") {
        if (dev.activeMask >= 0) {
          dev.activeMask = -1;
          dev.activeComp = -1;
          return;
        }
        const [x, y] = pos(e);
        if (dev.zoom === "fit") zoomAt(x, y, 1);
        else dev.zoom = "fit";
      }
      return;
    }
    if (d.kind === "clone") {
      applyClone();
      return;
    }
    if (d.kind === "retouch") {
      // like Lightroom: removal is applied as soon as the stroke/click is released
      if (!dev.retouchPrompt.trim()) applyRetouch();
      return;
    }
    if (d.kind === "crop") await commit(d.handle === "rotate" ? "Ausrichten" : "Zuschneiden");
    else if (d.kind === "brush") await commit("Pinselstrich");
    else if (d.kind === "linear") await commit(d.part === "new" ? "Linearer Verlauf" : "Verlauf bearbeitet");
    else if (d.kind === "radial") await commit(d.part === "new" ? "Radialverlauf" : "Radialverlauf bearbeitet");
  }

  let cropCursor = $state("default");
  const CROP_CURSORS: Record<string, string> = {
    tl: "nwse-resize", br: "nwse-resize", tr: "nesw-resize", bl: "nesw-resize",
    t: "ns-resize", b: "ns-resize", l: "ew-resize", r: "ew-resize", move: "move", rotate: "alias",
  };
  function cropHandleAt(x: number, y: number) {
    const rc = cropRectView();
    if (!rc) return "";
    const tol = 10;
    const nearL = Math.abs(x - rc.x) < tol, nearR = Math.abs(x - (rc.x + rc.w)) < tol;
    const nearT = Math.abs(y - rc.y) < tol, nearB = Math.abs(y - (rc.y + rc.h)) < tol;
    const inX = x > rc.x - tol && x < rc.x + rc.w + tol, inY = y > rc.y - tol && y < rc.y + rc.h + tol;
    if (!(inX && inY)) return "rotate";
    return (nearT ? "t" : nearB ? "b" : "") + (nearL ? "l" : nearR ? "r" : "") || "move";
  }

  function updateHover(x: number, y: number) {
    if (cropTool) {
      cropCursor = CROP_CURSORS[cropHandleAt(x, y)] ?? "default";
      return;
    }
    let hp = -1;
    if (dev.tool === "retouch" || dev.tool === "clone") {
      if (hoverPin !== -1) hoverPin = -1;
      return;
    }
    dev.edits.masks.forEach((m, i) => {
      const [px, py] = pinPos(m, i);
      if (Math.hypot(x - px, y - py) < 9) hp = i;
    });
    if (hp !== hoverPin) hoverPin = hp;
  }

  function pinPos(m: Mask, i: number): [number, number] {
    const c = m.comps.find((k) => k.type !== "ai") ?? m.comps[0];
    if (!c) return [-100, -100];
    if (c.type === "linear") return toView((c.geo[0] + c.geo[2]) / 2, (c.geo[1] + c.geo[3]) / 2);
    if (c.type === "radial") return toView(c.geo[0], c.geo[1]);
    if (c.type === "brush") {
      const s = c.strokes[0];
      return s ? toView(s.pts[0], s.pts[1]) : [-100, -100];
    }
    // AI selections: pins along the top-left edge
    return toView(0.03 + i * 0.03, 0.04);
  }

  /** current zoom relative to full resolution */
  function currentK() {
    const r = getRenderer();
    if (!r || !r.srcW) return 1;
    return viewParams().scale / ((r.info?.fullWidth ?? r.srcW) / r.srcW);
  }

  /** Zoom to factor k (1 = 100 %) keeping the image point under (x, y) fixed. */
  function zoomAt(x: number, y: number, k: number) {
    const r = getRenderer();
    const v = viewParams();
    if (!r || !v.g) return;
    const fitV = (() => {
      const z = dev.zoom;
      dev.zoom = "fit";
      const f = viewParams();
      dev.zoom = z;
      return f;
    })();
    const fullScale = (r.info?.fullWidth ?? r.srcW) / r.srcW;
    const fitK = fitV.scale / fullScale;
    if (k <= fitK * 1.001) {
      dev.zoom = "fit";
      return;
    }
    k = Math.min(16, k);
    // output-space point under the cursor
    const ox = (x * dpr - v.offsetX) / v.scale;
    const oy = (y * dpr - v.offsetY) / v.scale;
    const scale = k * fullScale;
    const W = cw * dpr, H = ch * dpr;
    const offX = x * dpr - ox * scale;
    const offY = y * dpr - oy * scale;
    pan = { x: (offX - (W - v.g.outW * scale) / 2) / dpr, y: (offY - (H - v.g.outH * scale) / 2) / dpr };
    dev.zoomK = k;
    dev.zoom = "100";
  }

  function wheel(e: WheelEvent) {
    if (e.ctrlKey) return; // UI zoom
    e.preventDefault();
    if (brushing && !e.altKey) {
      dev.brush.size = Math.min(0.4, Math.max(0.003, dev.brush.size * (e.deltaY < 0 ? 1.1 : 1 / 1.1)));
      return;
    }
    const [x, y] = [e.clientX - wrap.getBoundingClientRect().left, e.clientY - wrap.getBoundingClientRect().top];
    zoomAt(x, y, currentK() * (e.deltaY < 0 ? 1.2 : 1 / 1.2));
  }

  // overlay geometry (recomputed after each render)
  const overlay = $derived.by(() => {
    void tick;
    void cw;
    void ch;
    const r = getRenderer();
    if (!r || !r.srcW) return null;
    const masks = dev.edits.masks.map((m, i) => ({ m, i, pin: pinPos(m, i) }));
    let lin: null | { p1: [number, number]; p2: [number, number]; n1: number[]; n2: number[]; mid: [number, number] } = null;
    let rad: null | { c: [number, number]; rx: [number, number]; ry: [number, number]; rot: [number, number]; pts: string; inner: string } = null;
    const c = activeComp;
    if (c && c.type === "linear" && !cropTool) {
      const p1 = toView(c.geo[0], c.geo[1]);
      const p2 = toView(c.geo[2], c.geo[3]);
      const dx = p2[0] - p1[0], dy = p2[1] - p1[1];
      const len = Math.hypot(dx, dy) || 1;
      const nx = (-dy / len) * 3000, ny = (dx / len) * 3000;
      lin = {
        p1,
        p2,
        mid: [(p1[0] + p2[0]) / 2, (p1[1] + p2[1]) / 2],
        n1: [p1[0] - nx, p1[1] - ny, p1[0] + nx, p1[1] + ny],
        n2: [p2[0] - nx, p2[1] - ny, p2[0] + nx, p2[1] + ny],
      };
    }
    if (c && c.type === "radial" && !cropTool) {
      const hs = radialHandles(c);
      const a = (c.angle * Math.PI) / 180;
      const ellipse = (k: number) => {
        const pts: string[] = [];
        for (let t = 0; t <= 64; t++) {
          const th = (t / 64) * Math.PI * 2;
          const ex = Math.cos(th) * c.geo[2] * r.srcW * k, ey = Math.sin(th) * c.geo[3] * r.srcH * k;
          const px = (ex * Math.cos(a) - ey * Math.sin(a)) / r.srcW;
          const py = (ex * Math.sin(a) + ey * Math.cos(a)) / r.srcH;
          const v = toView(c.geo[0] + px, c.geo[1] + py);
          pts.push(`${v[0]},${v[1]}`);
        }
        return pts.join(" ");
      };
      rad = { ...hs, pts: ellipse(1), inner: ellipse(Math.max(0.02, 1 - c.feather / 100)) };
    }
    const crop = cropTool ? cropRectView() : null;
    // pending retouch strokes
    const v = viewParams();
    const retouch = dev.retouchStrokes.map((s) => ({
      d: Array.from({ length: s.pts.length / 2 }, (_, k) => {
        const p = toView(s.pts[k * 2], s.pts[k * 2 + 1]);
        return `${k ? "L" : "M"}${p[0].toFixed(1)} ${p[1].toFixed(1)}`;
      }).join(" "),
      w: (s.size * r.srcW * v.scale * 2) / dpr,
      dot: s.pts.length === 2 ? toView(s.pts[0], s.pts[1]) : null,
    }));
    const clone = dev.cloneStrokes.map((s) => ({
      d: Array.from({ length: s.pts.length / 2 }, (_, k) => {
        const p = toView(s.pts[k * 2], s.pts[k * 2 + 1]);
        return `${k ? "L" : "M"}${p[0].toFixed(1)} ${p[1].toFixed(1)}`;
      }).join(" "),
      w: (s.size * r.srcW * v.scale * 2) / dpr,
      dot: s.pts.length === 2 ? toView(s.pts[0], s.pts[1]) : null,
    }));
    // clone source marker: follows the cursor once the offset is fixed
    let cloneSrc: [number, number] | null = null;
    if (dev.tool === "clone") {
      if (dev.cloneOffset && cursor) {
        const [cu, cv] = toSrc(cursor.x, cursor.y);
        cloneSrc = toView(cu + dev.cloneOffset[0], cv + dev.cloneOffset[1]);
      } else if (dev.cloneSrc) cloneSrc = toView(dev.cloneSrc[0], dev.cloneSrc[1]);
    }
    return { masks, lin, rad, crop, retouch, clone, cloneSrc };
  });

  const brushRadiusPx = $derived.by(() => {
    void tick;
    const r = getRenderer();
    if (!r || !r.srcW) return 10;
    const v = viewParams();
    return (dev.brush.size * r.srcW * v.scale) / dpr;
  });

  const cursorStyle = $derived(
    cropTool
      ? cropCursor
      : brushing
      ? "none"
      : dev.tool === "linear" || dev.tool === "radial"
        ? "crosshair"
        : dev.zoom === "100"
          ? "grab"
          : "zoom-in",
  );
</script>


<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="wrap"
  bind:this={wrap}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
  onpointerleave={() => (cursor = null)}
  onwheel={wheel}
  style:cursor={cursorStyle}
>
  <canvas bind:this={canvas} style:width="{cw}px" style:height="{ch}px"></canvas>

  {#if overlay}
    <svg class="ov" width={cw} height={ch}>
      {#if overlay.crop}
        {@const c = overlay.crop}
        <path
          d="M0 0H{cw}V{ch}H0Z M{c.x} {c.y}V{c.y + c.h}H{c.x + c.w}V{c.y}Z"
          fill="rgba(0,0,0,0.55)"
          fill-rule="evenodd"
        />
        <rect x={c.x} y={c.y} width={c.w} height={c.h} fill="none" stroke="#eee" stroke-width="1" />
        {#each [1, 2] as k}
          <line x1={c.x + (c.w * k) / 3} y1={c.y} x2={c.x + (c.w * k) / 3} y2={c.y + c.h} stroke="rgba(255,255,255,0.35)" />
          <line x1={c.x} y1={c.y + (c.h * k) / 3} x2={c.x + c.w} y2={c.y + (c.h * k) / 3} stroke="rgba(255,255,255,0.35)" />
        {/each}
        {#each [[c.x, c.y], [c.x + c.w, c.y], [c.x, c.y + c.h], [c.x + c.w, c.y + c.h]] as [hx, hy]}
          <rect x={hx - 4} y={hy - 4} width="8" height="8" fill="#eee" />
        {/each}
        {#each [[c.x + c.w / 2, c.y], [c.x + c.w / 2, c.y + c.h], [c.x, c.y + c.h / 2], [c.x + c.w, c.y + c.h / 2]] as [hx, hy]}
          <rect x={hx - 3} y={hy - 3} width="6" height="6" fill="#ccc" />
        {/each}
      {/if}

      {#if overlay.lin}
        {@const l = overlay.lin}
        <line x1={l.n1[0]} y1={l.n1[1]} x2={l.n1[2]} y2={l.n1[3]} stroke="rgba(255,255,255,0.8)" stroke-width="1" />
        <line x1={l.n2[0]} y1={l.n2[1]} x2={l.n2[2]} y2={l.n2[3]} stroke="rgba(255,255,255,0.45)" stroke-width="1" stroke-dasharray="4 4" />
        <line x1={l.p1[0]} y1={l.p1[1]} x2={l.p2[0]} y2={l.p2[1]} stroke="rgba(255,255,255,0.6)" />
        <circle cx={l.p1[0]} cy={l.p1[1]} r="5" class="h" />
        <circle cx={l.p2[0]} cy={l.p2[1]} r="5" class="h" />
      {/if}

      {#if overlay.rad}
        {@const r = overlay.rad}
        <polyline points={r.pts} fill="none" stroke="rgba(255,255,255,0.85)" />
        <polyline points={r.inner} fill="none" stroke="rgba(255,255,255,0.35)" stroke-dasharray="3 4" />
        <circle cx={r.rx[0]} cy={r.rx[1]} r="4.5" class="h" />
        <circle cx={r.ry[0]} cy={r.ry[1]} r="4.5" class="h" />
        <circle cx={r.rot[0]} cy={r.rot[1]} r="3.5" class="h small" />
      {/if}

      {#if !cropTool}
        {#each overlay.masks as { i, pin }}
          <circle
            cx={pin[0]}
            cy={pin[1]}
            r={i === dev.activeMask ? 6 : 5}
            class="pin"
            class:act={i === dev.activeMask}
            class:hov={i === hoverPin}
          />
        {/each}
      {/if}

      {#each overlay.retouch as rs}
        {#if rs.dot}
          <circle cx={rs.dot[0]} cy={rs.dot[1]} r={rs.w / 2} fill="rgba(220,60,60,0.45)" />
        {:else}
          <path d={rs.d} fill="none" stroke="rgba(220,60,60,0.45)" stroke-width={rs.w} stroke-linecap="round" stroke-linejoin="round" />
        {/if}
      {/each}

      {#each overlay.clone as rs}
        {#if rs.dot}
          <circle cx={rs.dot[0]} cy={rs.dot[1]} r={rs.w / 2} fill="rgba(70,140,230,0.35)" />
        {:else}
          <path d={rs.d} fill="none" stroke="rgba(70,140,230,0.35)" stroke-width={rs.w} stroke-linecap="round" stroke-linejoin="round" />
        {/if}
      {/each}
      {#if overlay.cloneSrc}
        {@const s = overlay.cloneSrc}
        <circle cx={s[0]} cy={s[1]} r={brushRadiusPx} fill="none" stroke="rgba(255,255,255,0.6)" stroke-dasharray="3 3" />
        <line x1={s[0] - 6} y1={s[1]} x2={s[0] + 6} y2={s[1]} stroke="#eee" />
        <line x1={s[0]} y1={s[1] - 6} x2={s[0]} y2={s[1] + 6} stroke="#eee" />
      {/if}

      {#if cursor && brushing}
        <circle cx={cursor.x} cy={cursor.y} r={brushRadiusPx} fill="none" stroke="rgba(255,255,255,0.8)" />
        <circle
          cx={cursor.x}
          cy={cursor.y}
          r={brushRadiusPx * (1 - dev.brush.feather)}
          fill="none"
          stroke="rgba(255,255,255,0.35)"
        />
        {#if dev.brush.erase && dev.tool !== "retouch"}
          <text x={cursor.x + 6} y={cursor.y - 6} fill="#eee" font-size="11">−</text>
        {/if}
      {/if}
    </svg>
  {/if}

  {#if dev.aiBusy}
    <div class="status">
      {({ mask: "KI-Auswahl wird berechnet", denoise: "KI-Rauschentfernung", remove: "Entfernen", clone: "Kopierstempel", generate: "Generatives Füllen", look: "Kamera-Farben werden gelernt" } as Record<string, string>)[dev.aiBusy.task] ?? "KI"}…
      {#if dev.aiBusy.total > 1}{Math.round((dev.aiBusy.done / dev.aiBusy.total) * 100)} %{/if}
    </div>
  {:else if dev.loading}<div class="status">Lade…</div>{/if}
  {#if dev.error}<div class="status err">{dev.error}</div>{/if}
  {#if dev.before}<div class="badge">Vorher</div>{/if}
</div>

<style>
  .wrap {
    position: absolute;
    inset: 0;
    overflow: hidden;
    background: #161617;
    touch-action: none;
  }
  canvas {
    position: absolute;
    inset: 0;
    display: block;
  }
  .ov {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .h {
    fill: #f2f2f2;
    stroke: #222;
    stroke-width: 1;
  }
  .pin {
    fill: #3a3a3e;
    stroke: #eee;
    stroke-width: 1.5;
  }
  .pin.act {
    fill: #eee;
    stroke: #222;
  }
  .pin.hov {
    stroke-width: 2.5;
  }
  .status {
    position: absolute;
    top: 10px;
    left: 50%;
    transform: translateX(-50%);
    background: rgba(30, 30, 32, 0.85);
    padding: 3px 10px;
    border-radius: 3px;
    color: var(--text-2);
  }
  .status.err {
    color: var(--danger);
    max-width: 80%;
  }
  .badge {
    position: absolute;
    top: 10px;
    right: 12px;
    background: rgba(30, 30, 32, 0.85);
    padding: 3px 10px;
    border-radius: 3px;
  }
</style>
