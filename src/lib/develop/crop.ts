import { ASPECTS, type Crop } from "../edits";

/** Is every corner of the crop inside the W x H source image? */
export function cropValid(c: Crop, W: number, H: number) {
  const a = (c.angle * Math.PI) / 180;
  const cs = Math.cos(a), sn = Math.sin(a);
  const hw = (c.w * W) / 2, hh = (c.h * H) / 2;
  for (const [qx, qy] of [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]) {
    const x = c.cx * W + cs * qx - sn * qy;
    const y = c.cy * H + sn * qx + cs * qy;
    if (x < -0.5 || y < -0.5 || x > W + 0.5 || y > H + 0.5) return false;
  }
  return c.w > 0.01 && c.h > 0.01;
}

/** Move from a valid crop towards a desired one as far as possible. */
export function clampCrop(from: Crop, to: Crop, W: number, H: number): Crop {
  if (cropValid(to, W, H)) return to;
  const lerp = (t: number): Crop => ({
    ...to,
    cx: from.cx + (to.cx - from.cx) * t,
    cy: from.cy + (to.cy - from.cy) * t,
    w: from.w + (to.w - from.w) * t,
    h: from.h + (to.h - from.h) * t,
  });
  let lo = 0, hi = 1;
  for (let i = 0; i < 20; i++) {
    const m = (lo + hi) / 2;
    if (cropValid(lerp(m), W, H)) lo = m;
    else hi = m;
  }
  return lerp(lo);
}

/** Shrink around the centre (moving the centre inwards if needed) until the crop fits. */
export function fitCrop(c: Crop, W: number, H: number): Crop {
  if (cropValid(c, W, H)) return c;
  // first try pulling the centre towards the image centre, then shrink
  let lo = 0, hi = 1;
  const at = (m: number): Crop => ({
    ...c,
    w: c.w * m,
    h: c.h * m,
    cx: 0.5 + (c.cx - 0.5) * m,
    cy: 0.5 + (c.cy - 0.5) * m,
  });
  for (let i = 0; i < 24; i++) {
    const m = (lo + hi) / 2;
    if (cropValid(at(m), W, H)) lo = m;
    else hi = m;
  }
  return at(lo);
}

export function aspectValue(c: Crop, W: number, H: number): number | null {
  if (c.aspect === "orig") return W / H;
  return ASPECTS.find((a) => a.id === c.aspect)?.r ?? null;
}

/** Apply an aspect ratio by shrinking the larger side around the centre. */
export function applyAspect(c: Crop, W: number, H: number): Crop {
  const r = aspectValue(c, W, H);
  if (!r) return c;
  let w = c.w * W, h = c.h * H;
  if (w / h > r) w = h * r;
  else h = w / r;
  return fitCrop({ ...c, w: w / W, h: h / H }, W, H);
}

export function defaultCrop(): Crop {
  return { cx: 0.5, cy: 0.5, w: 1, h: 1, angle: 0, aspect: "orig" };
}
