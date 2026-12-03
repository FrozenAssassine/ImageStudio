// Automatic white balance / tone from image statistics (no AI), on proxy pixels.
import type { DevelopInfo } from "../api";
import type { Edits } from "../edits";
import { halfTable, multipliersToKelvin, wbMultipliers } from "../color";

/** Gray-world white balance for RAW pixels; null if there is nothing to measure. */
export function computeAutoWb(pixels: Uint16Array, info: DevelopInfo): { temp: number; tint: number } | null {
  if (!info.isRaw) return null;
  const H = halfTable();
  let r = 0, g = 0, b = 0, n = 0;
  const step = Math.max(1, Math.floor(pixels.length / 3 / 60000)) * 3;
  for (let i = 0; i < pixels.length; i += step) {
    const R = H[pixels[i]], G = H[pixels[i + 1]], B = H[pixels[i + 2]];
    const m = Math.max(R, G, B);
    if (m > 0.9 || m < 0.02) continue;
    r += R;
    g += G;
    b += B;
    n++;
  }
  if (!n) return null;
  const mul = [g / r, 1, g / b];
  return multipliersToKelvin(info.xyzToCam, mul);
}

/** Set exposure, contrast, highlights, shadows, whites, blacks and vibrance of `e`. */
export function computeAutoTone(pixels: Uint16Array, info: DevelopInfo, e: Edits) {
  const H = halfTable();
  const m = info.camToRgb;
  let wb = [1, 1, 1];
  if (info.isRaw) {
    wb = e.wbMode === "asShot" ? [...info.asShotWb] : wbMultipliers(info.xyzToCam, e.temp, e.tint);
    const mn = Math.min(...wb);
    wb = wb.map((x) => x / mn);
  }
  const logs: number[] = [];
  const step = Math.max(1, Math.floor(pixels.length / 3 / 40000)) * 3;
  for (let i = 0; i < pixels.length; i += step) {
    let c0 = H[pixels[i]] * wb[0], c1 = H[pixels[i + 1]] * wb[1], c2 = H[pixels[i + 2]] * wb[2];
    if (info.isRaw) {
      c0 = Math.min(c0, 1);
      c1 = Math.min(c1, 1);
      c2 = Math.min(c2, 1);
    }
    const r = m[0] * c0 + m[1] * c1 + m[2] * c2;
    const g = m[3] * c0 + m[4] * c1 + m[5] * c2;
    const b = m[6] * c0 + m[7] * c1 + m[8] * c2;
    const y = 0.2627 * r + 0.678 * g + 0.0593 * b;
    logs.push(Math.log2(Math.max(y, 1e-5)));
  }
  logs.sort((a, b) => a - b);
  const q = (f: number) => logs[Math.min(logs.length - 1, Math.floor(f * logs.length))];
  const median = q(0.5), lo = q(0.02), hi = q(0.985);
  const baseline = info.isRaw ? 0.35 : 0;
  const target = Math.log2(0.16);
  const exp = Math.max(-3, Math.min(3, target - (median + baseline)));
  e.exposure = Math.round(exp * 100) / 100;
  const hiAfter = hi + exp + baseline;
  const loAfter = lo + exp + baseline;
  e.highlights = Math.round(Math.max(-80, Math.min(0, -(hiAfter - Math.log2(0.9)) * 30)));
  e.shadows = Math.round(Math.max(0, Math.min(60, (Math.log2(0.01) - loAfter) * 12)));
  const range = hi - lo;
  e.contrast = Math.round(Math.max(-30, Math.min(30, (8 - range) * 6)));
  e.whites = 0;
  e.blacks = 0;
  e.vibrance = Math.max(e.vibrance, 10);
}
