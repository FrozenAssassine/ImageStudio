// GLSL ES 3.0 shaders for the processing pipeline.
//
//  source (camera RGB, f16)
//    -> prep    : white balance, camera matrix -> linear Rec.2020, exposure; alpha = log2(Y)
//    -> down4 / down16 + separable (edge-aware) blurs   : local tone base layers
//    -> main    : NR, sharpening, masks, dehaze, tone, tonemap, curves, HSL, grading -> sRGB (RGBA8)
//    -> final   : crop/rotate, zoom/pan, vignette, grain, mask overlay -> screen / export

export const VS = `#version 300 es
in vec2 aPos;
out vec2 vUv;
void main() {
  vUv = aPos * 0.5 + 0.5;
  gl_Position = vec4(aPos, 0.0, 1.0);
}`;

const HEAD = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2DArray;
precision highp sampler3D;
in vec2 vUv;
out vec4 outColor;
const vec3 LUM = vec3(0.2627, 0.6780, 0.0593);
float lum(vec3 c) { return dot(c, LUM); }
`;

export const PREP_FS = HEAD + `
uniform sampler2D uSrc;
uniform mat3 uCam2Rgb;
uniform vec3 uWb;
uniform bool uIsRaw;
uniform float uExposure;
uniform vec3 uGain;
uniform bool uSkyOn;
uniform sampler2D uSkyTex;   // replacement sky, sRGB
uniform sampler2D uSkyMask;  // R = sky probability
uniform vec4 uSkyPos;        // x0, y0 (in source px), width, height (px)
uniform vec3 uSkyGain;       // linear gain incl. exposure match + temperature
uniform vec2 uSkyEdge;       // edge softness, amount
uniform vec2 uSrcSize;
const mat3 SRGB_TO_2020 = mat3(0.6274040, 0.0690970, 0.0163916,
                               0.3292820, 0.9195400, 0.0880132,
                               0.0433136, 0.0113612, 0.8955950);
float lin1(float x) { return x <= 0.04045 ? x / 12.92 : pow((x + 0.055) / 1.055, 2.4); }
void main() {
  vec3 c = texture(uSrc, vUv).rgb;
  if (uIsRaw) {
    c = min(c * uWb, vec3(1.0));
  }
  vec3 rgb = max(uCam2Rgb * c, vec3(0.0));
  rgb *= uGain * uExposure;
  if (uSkyOn) {
    vec2 P = vUv * uSrcSize;
    vec2 suv = (P - uSkyPos.xy) / uSkyPos.zw;
    suv = clamp(suv, vec2(0.001), vec2(0.999));
    vec3 s = texture(uSkyTex, suv).rgb;
    s = SRGB_TO_2020 * vec3(lin1(s.r), lin1(s.g), lin1(s.b));
    s *= uSkyGain * uExposure;
    float m = texture(uSkyMask, vUv).r;
    float e = uSkyEdge.x;
    m = smoothstep(0.5 - e, 0.5 + e, m) * uSkyEdge.y;
    rgb = mix(rgb, s, m);
  }
  outColor = vec4(rgb, log2(max(lum(rgb), 1e-5)));
}`;

export const DOWN_FS = HEAD + `
uniform sampler2D uTex;
uniform vec2 uTexel; // source texel size
void main() {
  // 4 bilinear taps = 4x4 box
  vec4 a = texture(uTex, vUv + uTexel * vec2(-1.0, -1.0));
  vec4 b = texture(uTex, vUv + uTexel * vec2( 1.0, -1.0));
  vec4 c = texture(uTex, vUv + uTexel * vec2(-1.0,  1.0));
  vec4 d = texture(uTex, vUv + uTexel * vec2( 1.0,  1.0));
  outColor = (a + b + c + d) * 0.25;
}`;

export const BLUR_FS = HEAD + `
uniform sampler2D uTex;
uniform vec2 uDir;      // texel step along blur direction
uniform float uSigma;   // in texels
uniform float uRange;   // edge-aware range sigma in stops (0 = plain gaussian)
void main() {
  vec4 c0 = texture(uTex, vUv);
  vec4 acc = c0;
  float wsum = 1.0;
  int r = int(min(ceil(uSigma * 3.0), 48.0));
  float inv = 1.0 / (2.0 * uSigma * uSigma);
  float rinv = uRange > 0.0 ? 1.0 / (2.0 * uRange * uRange) : 0.0;
  for (int i = 1; i <= 48; i++) {
    if (i > r) break;
    float fi = float(i);
    float w = exp(-fi * fi * inv);
    vec4 s1 = texture(uTex, vUv + uDir * fi);
    vec4 s2 = texture(uTex, vUv - uDir * fi);
    float d1 = s1.a - c0.a, d2 = s2.a - c0.a;
    float w1 = w * exp(-d1 * d1 * rinv);
    float w2 = w * exp(-d2 * d2 * rinv);
    acc += s1 * w1 + s2 * w2;
    wsum += w1 + w2;
  }
  outColor = acc / wsum;
}`;

/** Shared mask evaluation (source-normalized coordinates).
 *  Masks are built from components combined with add (max), subtract and intersect. */
const MASKS = `
#define MAXM 8
#define MAXC 16
uniform int uCompCount;
uniform ivec4 uCompInfo[MAXC];  // type(1 linear,2 radial,3 brush,4 raster), mode(0 add,1 sub,2 isect), invert, mask
uniform vec4 uCompGeo[MAXC];
uniform vec4 uCompGeo2[MAXC];   // angle(rad), feather
uniform int uMaskCount;
uniform float uMaskAmt[MAXM];
uniform sampler2DArray uMaskTex; // layer i = component i (R add / raster value, G erase)
uniform vec2 uSrcPx;            // source size in pixels (for aspect)

float compValue(int i, vec2 p) {
  ivec4 info = uCompInfo[i];
  vec4 g = uCompGeo[i];
  vec4 g2 = uCompGeo2[i];
  vec2 P = p * uSrcPx;
  float w = 0.0;
  if (info.x == 1) {
    vec2 a = g.xy * uSrcPx, b = g.zw * uSrcPx;
    vec2 ab = b - a;
    float t = dot(P - a, ab) / max(dot(ab, ab), 1e-6);
    w = 1.0 - smoothstep(0.0, 1.0, t);
  } else if (info.x == 2) {
    vec2 c = g.xy * uSrcPx;
    vec2 rad = max(g.zw * uSrcPx, vec2(1.0));
    vec2 d = P - c;
    float ca = cos(-g2.x), sa = sin(-g2.x);
    d = vec2(ca * d.x - sa * d.y, sa * d.x + ca * d.y);
    float r = length(d / rad);
    float f = clamp(g2.y, 0.001, 1.0);
    w = 1.0 - smoothstep(1.0 - f, 1.0, r);
  } else if (info.x == 3) {
    vec4 b = texture(uMaskTex, vec3(p, float(i)));
    w = clamp(b.r, 0.0, 1.0) * (1.0 - b.g);
  } else if (info.x == 4) {
    w = texture(uMaskTex, vec3(p, float(i))).r;
  }
  if (info.z == 1) w = 1.0 - w;
  return w;
}

void maskWeights(vec2 p, out float W[MAXM]) {
  for (int m = 0; m < MAXM; m++) W[m] = 0.0;
  for (int i = 0; i < MAXC; i++) {
    if (i >= uCompCount) break;
    ivec4 info = uCompInfo[i];
    float v = compValue(i, p);
    int m = info.w;
    if (info.y == 0) W[m] = max(W[m], v);
    else if (info.y == 1) W[m] *= 1.0 - v;
    else W[m] *= v;
  }
  for (int m = 0; m < MAXM; m++) W[m] *= uMaskAmt[m];
}
`;

export const MAIN_FS = HEAD + MASKS + `
uniform sampler2D uPrep;
uniform sampler2D uBlurS;
uniform sampler2D uBlurL;
uniform sampler2D uCurve;   // 1024x1 RGBA32F: master∘R, master∘G, master∘B
uniform vec2 uTexel;        // prep texel size
uniform bool uToneMap;
uniform sampler3D uLut;     // camera-JPEG look (replaces the default tone mapping)
uniform float uLutAmt;

uniform float uContrast, uHighlights, uShadows, uWhites, uBlacks;
uniform float uTexture, uClarity, uDehaze, uVibrance, uSaturation;
uniform bool uBW;
uniform float uHue[8], uSat[8], uLumA[8];
uniform vec4 uGradeS, uGradeM, uGradeH, uGradeG; // a, b, l, -
uniform vec2 uGradeBB;  // blending, balance
uniform vec4 uSharp;    // amount, radius(px), detail, masking
uniform vec2 uNR;       // luma, color

uniform vec4 uMaskA[MAXM]; // exposure, contrast, highlights, shadows
uniform vec4 uMaskB[MAXM]; // temp, tint, saturation, clarity
uniform vec4 uMaskC[MAXM]; // dehaze, texture

const mat3 TO_SRGB = mat3(1.6604910, -0.1245505, -0.0181508,
                          -0.5876411, 1.1328999, -0.1005789,
                          -0.0728499, -0.0083494, 1.1187297);

vec3 oklab(vec3 c) {
  float l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
  float m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
  float s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
  l = sign(l) * pow(abs(l), 1.0 / 3.0);
  m = sign(m) * pow(abs(m), 1.0 / 3.0);
  s = sign(s) * pow(abs(s), 1.0 / 3.0);
  return vec3(0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
              1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
              0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s);
}
vec3 oklabInv(vec3 c) {
  float l = c.x + 0.3963377774 * c.y + 0.2158037573 * c.z;
  float m = c.x - 0.1055613458 * c.y - 0.0638541728 * c.z;
  float s = c.x - 0.0894841775 * c.y - 1.2914855480 * c.z;
  l = l * l * l; m = m * m * m; s = s * s * s;
  return vec3(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
             -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
             -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s);
}
float toGamma(float x) { return x <= 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1.0 / 2.4) - 0.055; }
float toLinear(float x) { return x <= 0.04045 ? x / 12.92 : pow((x + 0.055) / 1.055, 2.4); }
vec3 toGamma3(vec3 c) { return vec3(toGamma(c.r), toGamma(c.g), toGamma(c.b)); }
vec3 toLinear3(vec3 c) { return vec3(toLinear(c.r), toLinear(c.g), toLinear(c.b)); }

float curveAt(float x, int ch) {
  float f = clamp(x, 0.0, 1.0) * 1023.0;
  int i = int(floor(f));
  float t = f - float(i);
  float a = texelFetch(uCurve, ivec2(i, 0), 0)[ch];
  float b = texelFetch(uCurve, ivec2(min(i + 1, 1023), 0), 0)[ch];
  return mix(a, b, t);
}

float aces(float x) {
  return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

vec3 wbGain(float temp, float tint) {
  vec3 g = vec3(exp(0.35 * temp), exp(-0.30 * tint), exp(-0.35 * temp));
  return g / lum(g);
}

void main() {
  vec2 p = vUv;
  vec4 c0 = texture(uPrep, p);
  vec3 rgb = c0.rgb;

  // --- luminance noise reduction (5x5 bilateral on log luminance) ---
  if (uNR.x > 0.0) {
    float sr = mix(0.05, 0.9, uNR.x);
    float inv = 1.0 / (2.0 * sr * sr);
    vec3 acc = vec3(0.0);
    float ws = 0.0;
    for (int y = -2; y <= 2; y++) {
      for (int x = -2; x <= 2; x++) {
        vec4 s = texture(uPrep, p + vec2(float(x), float(y)) * uTexel);
        float d = s.a - c0.a;
        float w = exp(-d * d * inv) * exp(-float(x * x + y * y) / 4.5);
        acc += s.rgb * w;
        ws += w;
      }
    }
    vec3 den = acc / ws;
    // keep colour from the original, replace luminance structure
    rgb = mix(rgb, den, uNR.x);
  }

  // --- sharpening (unsharp mask on luminance) ---
  if (uSharp.x > 0.0) {
    vec2 o = uTexel * uSharp.y;
    float y0 = lum(rgb);
    float yb = (lum(texture(uPrep, p + vec2(o.x, 0.0)).rgb) + lum(texture(uPrep, p - vec2(o.x, 0.0)).rgb) +
                lum(texture(uPrep, p + vec2(0.0, o.y)).rgb) + lum(texture(uPrep, p - vec2(0.0, o.y)).rgb)) * 0.25;
    float d = y0 - yb;
    float rel = abs(d) / max(y0 + yb, 1e-4);
    float edge = smoothstep(uSharp.w * 0.08, uSharp.w * 0.08 + 0.02, rel);
    float lim = mix(0.05, 1.0, uSharp.z) * max(y0, 1e-4);
    d = clamp(d, -lim, lim);
    float yn = max(y0 + uSharp.x * 2.0 * d * mix(1.0, edge, step(0.001, uSharp.w)), 0.0);
    rgb *= yn / max(y0, 1e-6);
  }

  // --- local adjustments (masks) ---
  vec4 A = vec4(0.0), B = vec4(0.0), C = vec4(0.0);
  if (uMaskCount > 0) {
    float W[MAXM];
    maskWeights(p, W);
    for (int i = 0; i < MAXM; i++) {
      if (i >= uMaskCount) break;
      A += uMaskA[i] * W[i];
      B += uMaskB[i] * W[i];
      C += uMaskC[i] * W[i];
    }
  }
  float eLocal = A.x;
  rgb *= exp2(eLocal);
  if (B.x != 0.0 || B.y != 0.0) rgb *= wbGain(B.x, B.y);

  vec4 bs = texture(uBlurS, p);
  vec4 bl = texture(uBlurL, p);
  bs.a += eLocal;
  bl.a += eLocal;
  bs.rgb *= exp2(eLocal);
  bl.rgb *= exp2(eLocal);

  // --- colour noise reduction: take chroma from the small blur ---
  if (uNR.y > 0.0) {
    float y = lum(rgb);
    float ys = max(lum(bs.rgb), 1e-6);
    rgb = mix(rgb, bs.rgb * (y / ys), uNR.y);
  }

  // --- dehaze ---
  float dehaze = clamp(uDehaze + C.x, -1.0, 1.0);
  if (dehaze != 0.0) {
    float yl = max(exp2(bl.a), 1e-5);
    float veil = min(min(bl.r, bl.g), bl.b);
    if (dehaze > 0.0) {
      float k = dehaze * 0.9;
      float v = min(veil * k, yl * 0.9);
      rgb = max(rgb - v, vec3(0.0)) * (yl / (yl - v));
    } else {
      rgb = mix(rgb, vec3(lum(rgb)) * 0.5 + yl * 0.5, -dehaze * 0.5);
    }
  }

  // --- tone: shadows/highlights on the local base, clarity/texture on detail layers ---
  float contrast = uContrast + A.y;
  float highlights = uHighlights + A.z;
  float shadows = uShadows + A.w;
  float clarity = uClarity + B.w;
  float texture_ = uTexture + C.y;
  float Y = max(lum(rgb), 1e-5);
  float L = log2(Y);
  float Ls = bs.a, Lb = bl.a;
  const float MID = -2.4739; // log2(0.18)
  float b = Lb - MID;
  float wS = 1.0 - smoothstep(-5.0, 1.0, b);
  float wH = smoothstep(-0.5, 3.0, b);
  float Lb2 = Lb + shadows * 1.6 * wS + highlights * (highlights < 0.0 ? 2.0 : 1.2) * wH;
  float midW = clamp(1.0 - abs(b) / 7.0, 0.0, 1.0);
  float Ln = Lb2 + (Ls - Lb) * (1.0 + clarity * 1.2 * midW) + (L - Ls) * (1.0 + texture_ * 1.0);
  Ln = MID + (Ln - MID) * (1.0 + contrast * 0.4);
  rgb *= exp2(Ln - L);

  // --- tone mapping to display ---
  float n = max(max(rgb.r, rgb.g), rgb.b);
  if (uToneMap) {
    vec3 pre = rgb;
    float k = 0.8;
    float t = aces(n * k);
    rgb *= t / max(n, 1e-6);
    float hd = smoothstep(1.5, 12.0, n * k);
    rgb = mix(rgb, vec3(max(max(rgb.r, rgb.g), rgb.b)), hd * 0.7);
    if (uLutAmt > 0.0) {
      vec3 s = clamp((log2(max(pre, vec3(1e-6)) / 0.18) + 10.0) / 14.0, 0.0, 1.0);
      vec3 l = texture(uLut, s * (32.0 / 33.0) + 0.5 / 33.0).rgb;
      rgb = mix(rgb, max(l, vec3(0.0)), uLutAmt);
    }
  } else if (n > 1.0) {
    rgb /= n;
    rgb = mix(rgb, vec3(1.0), clamp((n - 1.0) * 0.5, 0.0, 1.0));
  }

  // --- whites / blacks ---
  float bp = -uBlacks * 0.03;
  float wp = 1.0 - uWhites * 0.2;
  rgb = max((rgb - bp) / (wp - bp), vec3(0.0));

  // --- to linear sRGB, curves (in gamma space) ---
  vec3 s = TO_SRGB * rgb;
  vec3 gm = toGamma3(clamp(s, 0.0, 1.0));
  gm = vec3(curveAt(gm.r, 0), curveAt(gm.g, 1), curveAt(gm.b, 2));
  s = toLinear3(gm);

  // --- colour: OKLCh ---
  vec3 lab = oklab(s);
  float Cc = length(lab.yz);
  float h = atan(lab.z, lab.y); // radians
  float hd = degrees(h);
  if (hd < 0.0) hd += 360.0;

  // HSL bands
  const float centers[8] = float[8](25.0, 55.0, 100.0, 145.0, 195.0, 255.0, 295.0, 335.0);
  float hueAdj = 0.0, satAdj = 0.0, lumAdj = 0.0;
  for (int i = 0; i < 8; i++) {
    float c = centers[i];
    float prev = centers[(i + 7) % 8];
    float next = centers[(i + 1) % 8];
    float dPrev = mod(c - prev + 360.0, 360.0);
    float dNext = mod(next - c + 360.0, 360.0);
    float d = mod(hd - c + 540.0, 360.0) - 180.0;
    float w = d >= 0.0 ? 1.0 - clamp(d / dNext, 0.0, 1.0) : 1.0 - clamp(-d / dPrev, 0.0, 1.0);
    w = w * w * (3.0 - 2.0 * w);
    hueAdj += w * uHue[i];
    satAdj += w * uSat[i];
    lumAdj += w * uLumA[i];
  }
  float chromaW = smoothstep(0.0, 0.08, Cc);
  h += radians(hueAdj * 30.0) * chromaW;
  Cc *= max(0.0, 1.0 + satAdj);
  lab.x *= 1.0 + lumAdj * 0.3 * chromaW;

  // vibrance / saturation (+ local saturation)
  float sat = uSaturation + B.z;
  float skin = 1.0 - 0.6 * exp(-pow((hd - 55.0) / 25.0, 2.0));
  Cc *= max(0.0, 1.0 + sat);
  Cc *= max(0.0, 1.0 + uVibrance * (1.0 - smoothstep(0.0, 0.18, Cc)) * (uVibrance > 0.0 ? skin : 1.0));

  vec2 ab = vec2(cos(h), sin(h)) * Cc;

  // colour grading
  float Lx = lab.x;
  float center = 0.5 - uGradeBB.y * 0.25;
  float bw = mix(0.1, 0.45, uGradeBB.x);
  float gS = 1.0 - smoothstep(center - bw, center + bw * 0.3, Lx);
  float gH = smoothstep(center - bw * 0.3, center + bw, Lx);
  float gM = clamp(1.0 - gS - gH, 0.0, 1.0);
  ab += uGradeS.xy * gS + uGradeM.xy * gM + uGradeH.xy * gH + uGradeG.xy;
  lab.x += (uGradeS.z * gS + uGradeM.z * gM + uGradeH.z * gH + uGradeG.z) * 0.12;

  if (uBW) ab = vec2(0.0);
  lab.yz = ab;
  s = oklabInv(lab);

  // gamut: pull out-of-range colours towards their luminance
  float yy = dot(s, vec3(0.2126, 0.7152, 0.0722));
  float mn = min(min(s.r, s.g), s.b);
  if (mn < 0.0) s = mix(vec3(yy), s, yy / max(yy - mn, 1e-6));
  float mx = max(max(s.r, s.g), s.b);
  if (mx > 1.0) s = mix(vec3(min(yy, 1.0)), s, clamp((1.0 - min(yy, 1.0)) / max(mx - min(yy, 1.0), 1e-6), 0.0, 1.0));

  outColor = vec4(toGamma3(clamp(s, 0.0, 1.0)), 1.0);
}`;

export const FINAL_FS = HEAD + MASKS + `
uniform sampler2D uGraded;
uniform vec2 uCanvas;     // target size in px
uniform vec2 uOffset;     // top-left of output image on the target (px)
uniform float uScale;     // target px per output px
uniform vec2 uOut;        // output (cropped) size in source px
uniform vec2 uCropC;      // crop centre in source px
uniform float uAngle;     // radians
uniform bool uFlipY;
uniform vec3 uBg;
uniform vec4 uVig;        // amount, midpoint, roundness, feather
uniform vec3 uGrain;      // amount, size, roughness
uniform float uSeed;
uniform int uOverlay;     // mask index to visualise, -1 = none

float hash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32 + uSeed);
  return fract(p.x * p.y);
}
float vnoise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), u.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), u.x), u.y);
}
float toLinear(float x) { return x <= 0.04045 ? x / 12.92 : pow((x + 0.055) / 1.055, 2.4); }
float toGamma(float x) { return x <= 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1.0 / 2.4) - 0.055; }

void main() {
  vec2 frag = gl_FragCoord.xy;
  if (uFlipY) frag.y = uCanvas.y - frag.y;
  vec2 o = (frag - uOffset) / uScale;   // output px
  if (o.x < 0.0 || o.y < 0.0 || o.x > uOut.x || o.y > uOut.y) { outColor = vec4(uBg, 1.0); return; }
  vec2 q = o - uOut * 0.5;
  float ca = cos(uAngle), sa = sin(uAngle);
  vec2 sp = uCropC + vec2(ca * q.x - sa * q.y, sa * q.x + ca * q.y);
  vec2 uv = sp / uSrcPx;
  if (uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0) { outColor = vec4(uBg * 0.6, 1.0); return; }
  vec3 g = texture(uGraded, uv).rgb;
  vec3 lin = vec3(toLinear(g.r), toLinear(g.g), toLinear(g.b));

  if (uVig.x != 0.0) {
    vec2 nq = q / (uOut * 0.5);
    float aspect = uOut.x / uOut.y;
    float round_ = (uVig.z + 1.0) * 0.5;
    vec2 sc = mix(vec2(1.0), aspect > 1.0 ? vec2(aspect, 1.0) : vec2(1.0, 1.0 / aspect), round_);
    vec2 v = nq * sc / max(sc.x, sc.y);
    float pw = mix(4.0, 2.0, round_);
    float d = pow(pow(abs(v.x), pw) + pow(abs(v.y), pw), 1.0 / pw);
    float m = mix(0.2, 1.1, uVig.y);
    float f = mix(0.05, 1.0, uVig.w);
    float w = smoothstep(m - f * 0.5, m + f * 0.5, d);
    if (uVig.x < 0.0) lin *= 1.0 + uVig.x * w;
    else lin = mix(lin, vec3(1.0), uVig.x * w);
  }

  vec3 outc = vec3(toGamma(lin.r), toGamma(lin.g), toGamma(lin.b));

  if (uGrain.x > 0.0) {
    float sz = mix(0.6, 3.0, uGrain.y);
    vec2 gp = o / sz;
    float nz = vnoise(gp) * (1.0 - uGrain.z * 0.5) + hash(gp) * uGrain.z * 0.5;
    float lv = dot(outc, vec3(0.299, 0.587, 0.114));
    outc += (nz - 0.5) * uGrain.x * 0.22 * (1.0 - abs(lv - 0.5));
  }

  if (uOverlay >= 0) {
    float W[MAXM];
    maskWeights(uv, W);
    float w = W[uOverlay];
    outc = mix(outc, vec3(0.9, 0.15, 0.15), w * 0.55);
  }
  outColor = vec4(clamp(outc, 0.0, 1.0), 1.0);
}`;
