// White balance (Kelvin/tint <-> camera multipliers), curves and helpers.

type M3 = number[]; // row-major 3x3

function mulMV(m: M3, v: number[]): number[] {
  return [
    m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
    m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
    m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
  ];
}

/** CIE 1931 xy of the Planckian locus (Kim et al. cubic spline), 1667K..25000K. */
function planckXY(T: number): [number, number] {
  T = Math.min(25000, Math.max(1667, T));
  const t = 1e3 / T, t2 = t * t, t3 = t2 * t;
  const x = T <= 4000 ? -0.2661239 * t3 - 0.234358 * t2 + 0.8776956 * t + 0.17991 : -3.0258469 * t3 + 2.1070379 * t2 + 0.2226347 * t + 0.24039;
  const x2 = x * x, x3 = x2 * x;
  let y: number;
  if (T <= 2222) y = -1.1063814 * x3 - 1.3481102 * x2 + 2.18555832 * x - 0.20219683;
  else if (T <= 4000) y = -0.9549476 * x3 - 1.37418593 * x2 + 2.09137015 * x - 0.16748867;
  else y = 3.081758 * x3 - 5.8733867 * x2 + 3.75112997 * x - 0.37001483;
  return [x, y];
}

/** xy for temperature + tint (tint = Duv offset perpendicular to the locus, LR-like scale). */
export function kelvinTintToXY(T: number, tint: number): [number, number] {
  const toUV = (x: number, y: number) => {
    const d = -2 * x + 12 * y + 3;
    return [(4 * x) / d, (6 * y) / d];
  };
  const [x0, y0] = planckXY(T);
  const [x1, y1] = planckXY(T * 1.01);
  const [u0, v0] = toUV(x0, y0);
  const [u1, v1] = toUV(x1, y1);
  // normal to the locus
  let du = u1 - u0, dv = v1 - v0;
  const len = Math.hypot(du, dv) || 1;
  du /= len;
  dv /= len;
  const duv = -tint / 3000;
  // perpendicular pointing towards green for negative tint
  const u = u0 + dv * duv;
  const v = v0 - du * duv;
  const d = 2 * u - 8 * v + 4;
  return [(3 * u) / d, (2 * v) / d];
}

/** Camera WB multipliers (G = 1) for the given temperature/tint. */
export function wbMultipliers(xyzToCam: M3, T: number, tint: number): [number, number, number] {
  const [x, y] = kelvinTintToXY(T, tint);
  const XYZ = [x / y, 1, (1 - x - y) / y];
  const cam = mulMV(xyzToCam, XYZ);
  const m = cam.map((c) => 1 / Math.max(c, 1e-6));
  return [m[0] / m[1], 1, m[2] / m[1]];
}

/** Find temperature/tint that reproduce given multipliers (inverse of wbMultipliers). */
export function multipliersToKelvin(xyzToCam: M3, mul: number[]): { temp: number; tint: number } {
  const target = [Math.log(mul[0] / mul[1]), Math.log(mul[2] / mul[1])];
  const err = (T: number, tint: number) => {
    const m = wbMultipliers(xyzToCam, T, tint);
    const a = Math.log(m[0]) - target[0];
    const b = Math.log(m[2]) - target[1];
    return a * a + b * b;
  };
  let best = { T: 5500, tint: 0, e: Infinity };
  for (let lt = Math.log(2000); lt <= Math.log(15000); lt += 0.05) {
    for (let tn = -150; tn <= 150; tn += 10) {
      const e = err(Math.exp(lt), tn);
      if (e < best.e) best = { T: Math.exp(lt), tint: tn, e };
    }
  }
  // refine
  let stepT = 0.05, stepN = 10;
  for (let i = 0; i < 30; i++) {
    stepT *= 0.6;
    stepN *= 0.6;
    for (const [dt, dn] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
      const T = Math.exp(Math.log(best.T) + dt * stepT);
      const tn = best.tint + dn * stepN;
      const e = err(T, tn);
      if (e < best.e) best = { T, tint: tn, e };
    }
  }
  return { temp: Math.round(best.T / 10) * 10, tint: Math.round(Math.max(-150, Math.min(150, best.tint))) };
}

// ---------------------------------------------------------------------------
// Curves: monotone cubic (Fritsch–Carlson) interpolation into a LUT
// ---------------------------------------------------------------------------

export function curveEval(pts: [number, number][], n: number): Float32Array {
  const out = new Float32Array(n);
  const p = [...pts].sort((a, b) => a[0] - b[0]);
  if (p.length < 2) {
    for (let i = 0; i < n; i++) out[i] = i / (n - 1);
    return out;
  }
  const k = p.length;
  const dx: number[] = [], dy: number[] = [], m: number[] = [];
  for (let i = 0; i < k - 1; i++) {
    dx.push(Math.max(1e-6, p[i + 1][0] - p[i][0]));
    dy.push(p[i + 1][1] - p[i][1]);
    m.push(dy[i] / dx[i]);
  }
  const t: number[] = [m[0]];
  for (let i = 1; i < k - 1; i++) t.push(m[i - 1] * m[i] <= 0 ? 0 : (m[i - 1] + m[i]) / 2);
  t.push(m[k - 2]);
  for (let i = 0; i < k - 1; i++) {
    if (m[i] === 0) {
      t[i] = 0;
      t[i + 1] = 0;
      continue;
    }
    const a = t[i] / m[i], b = t[i + 1] / m[i];
    const s = a * a + b * b;
    if (s > 9) {
      const tau = 3 / Math.sqrt(s);
      t[i] = tau * a * m[i];
      t[i + 1] = tau * b * m[i];
    }
  }
  let seg = 0;
  for (let j = 0; j < n; j++) {
    const x = j / (n - 1);
    if (x <= p[0][0]) {
      out[j] = p[0][1];
      continue;
    }
    if (x >= p[k - 1][0]) {
      out[j] = p[k - 1][1];
      continue;
    }
    while (seg < k - 2 && x > p[seg + 1][0]) seg++;
    const h = dx[seg];
    const s = (x - p[seg][0]) / h;
    const s2 = s * s, s3 = s2 * s;
    const y =
      (2 * s3 - 3 * s2 + 1) * p[seg][1] +
      (s3 - 2 * s2 + s) * h * t[seg] +
      (-2 * s3 + 3 * s2) * p[seg + 1][1] +
      (s3 - s2) * h * t[seg + 1];
    out[j] = Math.min(1, Math.max(0, y));
  }
  return out;
}

// ---------------------------------------------------------------------------
// Half float decoding (for auto adjustments on the CPU)
// ---------------------------------------------------------------------------

let HALF: Float32Array | null = null;
export function halfTable(): Float32Array {
  if (HALF) return HALF;
  HALF = new Float32Array(65536);
  for (let h = 0; h < 65536; h++) {
    const s = h & 0x8000 ? -1 : 1;
    const e = (h >> 10) & 0x1f;
    const f = h & 0x3ff;
    let v: number;
    if (e === 0) v = (f / 1024) * Math.pow(2, -14);
    else if (e === 31) v = f ? NaN : Infinity;
    else v = (1 + f / 1024) * Math.pow(2, e - 15);
    HALF[h] = s * v;
  }
  return HALF;
}

export function clamp(v: number, a: number, b: number) {
  return Math.min(b, Math.max(a, v));
}
