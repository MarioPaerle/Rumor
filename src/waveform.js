// Rumor — the waveform. The picture is a direct reading of the sound:
//   EQ (+Q, cuts)   → the envelope across the width (left = low, right = high)
//   colour          → white = a fuzz of hairs; pink = ribbons of strings, each
//                     moving with its own 1/f (pink) spectrum of motion
//   stereo width    → how far the ribbons fan apart (mono = one line)
//   pan             → the envelope leans and the bundle drifts
//   resonators      → narrow teeth at the chord's harmonics; the strings draw
//                     together and ring as standing waves
//   filter          → its response shapes the envelope
//   distortion      → the trace itself is clipped, folded or quantised
//   reverb          → persistence of the trace (and size lengthens it)
//   breath          → the whole figure swells, in phase with the audio
//   volume / play   → amplitude; when silent everything settles into a still line
//   modulators      → everything above moves with them
// It is always drawn as dark ink on white; dark themes invert the canvas in CSS.
"use strict";

const cv = document.getElementById("wave");
const ctx = cv.getContext("2d", { alpha: false });
const CONSOLE_H = 236; // height of the controls along the bottom
let W = 0, H = 0, dpr = 1;

// Rows touched by recent frames. Older rows have been lifted back to white,
// so fading them again changes nothing.
const DIRTY_FRAMES = 90; // > 255 / 3, the lift per frame
const dirty = [];

function resizeCanvas() {
  dpr = window.devicePixelRatio || 1;
  W = window.innerWidth;
  H = window.innerHeight;
  cv.width = Math.round(W * dpr);
  cv.height = Math.round(H * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, W, H);
  dirty.length = 0;
}

function mulberry(a) {
  return () => {
    a |= 0; a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Per-strand constants, seeded so every string keeps its character.
const MAX_STRANDS = 180;
const FRACTAL = 5;
const strands = Array.from({ length: MAX_STRANDS }, (_, i) => {
  const r = mulberry(i * 7919 + 13);
  const sgn = () => (r() < 0.5 ? -1 : 1);
  // A 1/f spectrum of motion: each octave twice as fine, √2 weaker, faster.
  const comps = Array.from({ length: FRACTAL }, (_, o) => ({
    k: 0.9 * Math.pow(2, o) * (0.75 + r() * 0.5),
    a: 0.3 / Math.pow(2, o * 0.5),
    w: (0.7 + r() * 0.9) * Math.pow(1.75, o) * sgn(),
    wob: 0.2 + r() * 0.8,
    ph: r() * Math.PI * 2,
  }));
  return {
    amp: 0.55 + Math.pow(r(), 2.2) * 1.25,
    ph: r() * Math.PI * 2,
    ph2: r() * Math.PI * 2,
    modes: 1.5 + r() * 5.5,
    w1: 0.35 + r() * 0.9,
    w2: (0.8 + r() * 2.4) * sgn(),
    rk: 6 + r() * 14,
    rw: (2 + r() * 5) * sgn(),
    mig: 0.35 + r() * 0.9,
    comps,
  };
});

// Smooth 1-D value noise.
const NT = new Float32Array(1024).map(() => Math.random() * 2 - 1);
function vnoise(x) {
  const i = Math.floor(x), f = x - i;
  const a = NT[i & 1023], b = NT[(i + 1) & 1023];
  const u = f * f * (3 - 2 * f);
  return a + (b - a) * u;
}

const CHORDS = {
  unison: [0, 0, 0, 0], octave: [0, 12, -12, 24], fifth: [0, 7, 12, 19], major: [0, 4, 7, 12],
  minor: [0, 3, 7, 12], sus: [0, 5, 7, 12], seventh: [0, 4, 7, 10], cluster: [0, 1, 2, 3],
};

// Eased copy of everything the picture depends on. The drone* values are
// aggregates of the sounding resonators, not settings.
const V = {};
const VKEYS = ["palHue", "palSpan", "palSat", "palLight", "palDrift", "volume", "color", "eqQ", "lowCut", "highCut",
  "pan", "width", "reverbMix", "reverbSize", "vStrands", "vGrain", "vSpeed", "vTrail", "vWeight", "vHeight", "vTwist",
  "droneMix", "droneRoot", "droneFeedback", "filterFreq", "filterRes", "distDrive", "palSpread"];
const LOG_V = new Set(["lowCut", "highCut", "droneRoot", "filterFreq"]); // eased in log space, stored as logs
const Veq = new Float32Array(10);
let veqReady = false;
let sounding = []; // resonators currently heard
let filtOn = 0, distOn = 0, lastFilt = "lp", lastDist = "soft";
let Venv = 0, Vbreath = 1;
let time = 0;   // the slow clock of the carrier and the lobes
let tv = 0;     // a faster clock: the strings' own vibration
let tr = 0;     // the vibration clock tuned to the lead resonator
let hueAcc = 0; // palette drift

function easeVisual(dt) {
  const L0 = live();
  sounding = L0.resonators.filter((r) => r.on && r.mix > 0.001);
  const msum = sounding.reduce((a, r) => a + r.mix, 0);
  const lead = sounding.reduce((a, r) => (!a || r.mix > a.mix ? r : a), null);
  const L = {
    ...L0,
    droneMix: Math.min(1, msum),
    droneFeedback: msum ? sounding.reduce((a, r) => a + r.feedback * r.mix, 0) / msum : 0.5,
    droneRoot: lead ? lead.root : 110,
  };
  const k = 1 - Math.exp(-dt / 0.22);
  for (const key of VKEYS) {
    const target = LOG_V.has(key) ? Math.log(L[key]) : L[key];
    V[key] = V[key] === undefined ? target : lerp(V[key], target, k);
  }
  const ke = veqReady ? k : 1;
  veqReady = true;
  for (let i = 0; i < 10; i++) Veq[i] = lerp(Veq[i], L.eq[i], ke);
  // Modes switch off by fading, so keep drawing the last one used.
  const filtering = L.filterMode && L.filterMode !== "off";
  const distorting = L.distMode && L.distMode !== "off";
  if (filtering) lastFilt = L.filterMode;
  if (distorting) lastDist = L.distMode;
  filtOn = lerp(filtOn, filtering ? 1 : 0, k);
  distOn = lerp(distOn, distorting ? L.distMix : 0, k);
  // A drum stroke swells the line, even in silence.
  Venv = lerp(Venv, Math.max(meter.env, S.playing ? 0.12 : 0, Math.min(1, (meter.drum || 0) * 1.4)), 1 - Math.exp(-dt / 0.12));
  Vbreath = lerp(Vbreath, meter.breath, 1 - Math.exp(-dt / 0.08));
}

// The carrier: a slow interference of three travelling sines.
function wave(u, phase, ph2) {
  const a = Math.sin(2 * Math.PI * 1.22 * u + time * 1.1 + phase);
  const b = Math.sin(2 * Math.PI * 2.55 * u - time * 0.7 + phase * 1.65 + 1.7 + ph2);
  const c = 0.62 + 0.38 * Math.sin(2 * Math.PI * 0.43 * u + time * 0.33 + 0.6);
  return (a * 0.62 + b * 0.38) * c;
}

let NP = 0, env = null, carrier = null;
const cw = new Float32Array(FRACTAL);
const tau = 2 * Math.PI;
// What one frame shares between its parts.
const P = { cy: 0, Hs: 0, act: 0, life: 0, widthEff: 0, twist: 0, drift: 0, shapeY: null, colorful: false };
let yMin = 0, yMax = 0; // rows drawn this frame
let ribbonY = null; // every string's trace, string after string

const xs = (j) => -20 + (W + 40) * (j / (NP - 1));
const ink = (alpha) => `rgba(0,0,0,${alpha.toFixed(3)})`;

/** A spectrum across the width, drifting slowly. */
function spectrum(alpha, shift) {
  const g = ctx.createLinearGradient(0, 0, W, 0);
  const sat = Math.round(V.palSat * 100), lig = Math.round(V.palLight * 100);
  for (let k = 0; k <= 6; k++) {
    const t = k / 6;
    const hue = (((V.palHue + V.palSpan * t + shift + hueAcc) % 360) + 360) % 360;
    g.addColorStop(t, `hsla(${hue.toFixed(1)},${sat}%,${lig}%,${alpha.toFixed(3)})`);
  }
  return g;
}

// Stroking with a gradient is very slow in WebKit, so colour strokes are cut
// into short pieces, each in the solid colour the spectrum has where it lies.
const RUN = 12; // points of a string per piece
const SLICES = 48; // columns of hairs

function hslRgb(h, s, l) {
  const k = (n) => (n + h / 30) % 12, a = s * Math.min(l, 1 - l);
  const f = (n) => Math.round(255 * (l - a * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1))));
  return [f(0), f(8), f(4)];
}

/** The stops of `spectrum`, as RGB. */
function paletteStops(shift) {
  const stops = [];
  for (let k = 0; k <= 6; k++) {
    const hue = (((V.palHue + V.palSpan * (k / 6) + shift + hueAcc) % 360) + 360) % 360;
    stops.push(hslRgb(hue, V.palSat, V.palLight));
  }
  return stops;
}
/** The spectrum's colour at `x`, as the gradient would blend it. */
function colourAt(stops, x, alpha) {
  const t = clamp(x / W, 0, 1) * 6, i = Math.min(5, Math.floor(t)), f = t - i;
  const a = stops[i], b = stops[i + 1];
  return `rgba(${Math.round(a[0] + (b[0] - a[0]) * f)},${Math.round(a[1] + (b[1] - a[1]) * f)},${Math.round(a[2] + (b[2] - a[2]) * f)},${alpha.toFixed(3)})`;
}
function drawWave(dt) {
  easeVisual(dt);

  const act = Venv; // 0 silent .. 1 sounding
  time += dt * (0.35 + 2.1 * V.vSpeed * V.vSpeed + 0.4 * V.vSpeed) * (0.06 + 0.94 * act);
  tv += dt * (0.6 + 4.2 * V.vSpeed) * (0.08 + 0.92 * act);

  // ---- fade the previous frame (reverb = persistence)
  // Trails are tuned per 60th of a second: fewer frames fade more each, so they last as long.
  const frames60 = dt * 60;
  fadeTrails(Math.pow(clamp(0.08 + V.vTrail * 0.6 + V.reverbMix * (0.25 + 0.35 * V.reverbSize), 0, 0.95), frames60), frames60);
  yMin = Infinity;
  yMax = -Infinity;

  // ---- geometry
  const cy = (H - CONSOLE_H) * 0.5 + 40;
  const room = Math.min(cy - 70, H - CONSOLE_H - cy + 30);
  const amp = room * (0.42 + 0.7 * V.vHeight) * (0.25 + 0.75 * Math.sqrt(V.volume)) * Vbreath;
  const life = 0.05 + 0.95 * act; // when silent the amplitude collapses to a thread
  let Hs = amp * life * 1.55;

  NP = Math.max(90, Math.min(320, Math.round(W / 4.5)));
  if (!env || env.length !== NP) { env = new Float32Array(NP); carrier = new Float32Array(NP); }

  const peak = shapeEnvelope();
  const reach = peak * Hs * 1.05;
  if (reach > room) Hs *= room / reach;

  // Strong resonance pulls the strings together, as a tuned string would.
  const widthEff = clamp(V.width, 0, 1) * (0.15 + 0.85 * act) * (1 - 0.5 * V.droneMix * V.droneFeedback);
  tr += dt * (0.6 + 4.2 * V.vSpeed) * (0.08 + 0.92 * act) * Math.sqrt(Math.exp(V.droneRoot) / 110);
  const drift = V.pan * 0.35;

  // Shared carrier (centre of the bundle), itself ringing.
  for (let j = 0; j < NP; j++) {
    const u = j / (NP - 1) + drift * 0.15;
    carrier[j] = wave(u, 0, 0) + 0.14 * widthEff * Math.sin(Math.PI * u * 3.2 + 0.4) * Math.sin(tv * 1.3)
      + 0.08 * Math.sin(Math.PI * u * 7.1 + 1.1) * Math.sin(tv * -2.1 + 0.7);
  }

  // ---- colour: ink, or in colour themes a spectrum across the width, drifting slowly
  hueAcc = (hueAcc + dt * V.palDrift * 40) % 360;

  P.cy = cy; P.Hs = Hs; P.act = act; P.life = life; P.widthEff = widthEff; P.drift = drift;
  P.twist = widthEff * (0.5 + 3.4 * V.vTwist);
  P.shapeY = distortion();
  P.colorful = isColourTheme();
  drawRibbons();
  drawFuzz();
  drawThread();

  dirty.push([yMin, yMax]);
  if (dirty.length > DIRTY_FRAMES) dirty.shift();
}

/** Fade the rows recent frames drew on toward white. */
function fadeTrails(pers, frames60) {
  let top = Infinity, bottom = -Infinity;
  for (const [a, b] of dirty) { top = Math.min(top, a); bottom = Math.max(bottom, b); }
  top = Math.max(0, Math.floor(top - 3));
  bottom = Math.min(H, Math.ceil(bottom + 3));
  if (bottom <= top) return;
  ctx.globalCompositeOperation = "source-over";
  ctx.fillStyle = `rgba(255,255,255,${(1 - pers).toFixed(3)})`;
  ctx.fillRect(0, top, W, bottom - top);
  ctx.globalCompositeOperation = "lighter"; // lifts the 8-bit residue so trails always clear to white
  const lift = Math.min(255, Math.round(3 * frames60));
  ctx.fillStyle = `rgb(${lift},${lift},${lift})`;
  ctx.fillRect(0, top, W, bottom - top);
  ctx.globalCompositeOperation = "source-over";
}

/** The envelope: a physical-ish reading of the EQ in log-frequency. Returns its peak. */
function shapeEnvelope() {
  const sigma = 0.95 / clamp(V.eqQ, 0.3, 4);
  const lc = Math.exp(V.lowCut), hc = Math.exp(V.highCut);
  const sl = time * 0.16, i0 = Math.floor(sl), fr = sl - i0, sm = fr * fr * (3 - 2 * fr);
  // Resonator harmonics (chord voices × partials) as narrow teeth.
  const harm = [];
  if (V.droneMix > 0.002) {
    const top = Math.max(...sounding.map((r) => r.mix), 0.001);
    for (const r of sounding) {
      for (const iv of CHORDS[r.chord] || CHORDS.fifth) {
        const fv = r.root * Math.pow(2, iv / 12);
        for (let h = 1; h <= 12 && fv * h < 20000; h++) harm.push([Math.log2(fv * h), (r.mix / top) / Math.sqrt(h)]);
      }
    }
  }
  const tsig = 0.012 + 0.07 * (1 - V.droneFeedback);
  const fc = Math.exp(V.filterFreq), fres = V.filterRes;
  let peak = 0;
  for (let j = 0; j < NP; j++) {
    const u = j / (NP - 1);
    const f = 20 * Math.pow(1000, u);
    const lf = Math.log2(f);
    let db = 0;
    for (let i = 0; i < 10; i++) {
      const o = Math.log2(f / BANDS[i]);
      db += Veq[i] * Math.exp(-(o * o) / (2 * sigma * sigma));
    }
    let a = Math.pow(2, db / 8);
    a *= 1 / Math.sqrt(1 + Math.pow(lc / f, 4));
    a *= 1 / Math.sqrt(1 + Math.pow(f / hc, 4));
    a *= Math.pow(f / 640, -0.11 * V.color); // pink leans its weight to the low end
    a *= Math.max(0.05, 1 + V.pan * (u - 0.5) * 1.3);
    if (filtOn > 0.002) {
      const x = Math.log2(f / fc);
      const bump = 1 + fres * 3 * Math.exp(-(x * x) / (2 * Math.pow(0.3 - 0.22 * fres, 2)));
      let resp;
      if (lastFilt === "hp") resp = bump / Math.sqrt(1 + Math.pow(fc / f, 4));
      else if (lastFilt === "bp") resp = (1 + fres) * Math.exp(-(x * x) / (2 * Math.pow(1.3 - 1.1 * fres, 2)));
      else resp = bump / Math.sqrt(1 + Math.pow(f / fc, 4));
      a *= lerp(1, resp, filtOn);
    }
    if (harm.length) {
      let teeth = 0;
      for (const [lh, w] of harm) { const x = lf - lh; teeth += w * Math.exp(-(x * x) / (2 * tsig * tsig)); }
      a *= lerp(1, 0.3 + Math.min(teeth, 1.3), V.droneMix);
    }
    // The lobes reshape in place (not a scroll): blend two noise slices.
    const nA = vnoise(u * 2.4 + i0 * 17.3), nB = vnoise(u * 2.4 + (i0 + 1) * 17.3);
    a *= 0.86 + 0.36 * lerp(nA, nB, sm);
    env[j] = a;
    if (a > peak) peak = a;
  }
  const norm = peak > 1.6 ? 1.6 / peak : 1;
  for (let j = 0; j < NP; j++) env[j] *= norm;
  return peak * norm;
}

/** The distortion as a shaper of the trace, or null when it is off. */
function distortion() {
  if (distOn < 0.002) return null;
  const dk = 1 + 3.5 * V.distDrive, dq = 0.32 - 0.26 * V.distDrive, tdk = Math.tanh(dk);
  const mode = lastDist, mix = distOn;
  return (x) => {
    let y;
    if (mode === "hard") y = clamp(x * dk, -0.85, 0.85);
    else if (mode === "fold") y = Math.sin(x * dk * 1.6) * 0.85;
    else if (mode === "crush") y = Math.round(x / dq) * dq;
    else y = (Math.tanh(x * dk) / tdk) * 0.95;
    return x + (y - x) * mix;
  };
}

/** Ribbons (pink): every string lives on its own. */
function drawRibbons() {
  const { cy, Hs, act, life, widthEff, twist, drift, shapeY, colorful } = P;
  const nStr = strandCount(V.vStrands);
  const pinkness = V.color;
  const ribbonAlpha = clamp(10 / nStr, 0.05, 0.36) * (0.55 + 0.9 * V.vWeight) * (0.18 + 0.82 * pinkness) * (0.45 + 0.55 * life);
  const rough = (1 - pinkness) * V.vGrain; // white makes even the lines fray
  // Pink owns the strings' independent 1/f motion; the shared shape gives way to it.
  const fractalAmt = (0.25 + 0.95 * pinkness) * (0.25 + 0.75 * widthEff) * (0.55 + 0.9 * V.vTwist) * (0.3 + 0.7 * act);
  const shared = 1 - 0.4 * pinkness * widthEff;
  if (!ribbonY || ribbonY.length < nStr * NP) ribbonY = new Float32Array(MAX_STRANDS * NP);
  let top = Infinity, bottom = -Infinity;
  for (let s = 0; s < nStr; s++) {
    const st = strands[s % MAX_STRANDS];
    const sp = nStr > 1 ? (s / (nStr - 1)) * 2 - 1 : 0;
    const m = lerp(1, st.amp, 0.3 + 0.7 * widthEff) * (1 - Math.abs(sp) * 0.22 * widthEff);
    // It swells, wanders through the bundle, rings on its own harmonic,
    // carries ripples, and moves with a 1/f spectrum.
    const swell = 0.7 + 0.3 * Math.sin(tv * st.w1 + st.ph);
    const phase = sp * twist + Math.sin(time * st.mig + st.ph2) * 1.4 * widthEff;
    const ring = (0.1 + 0.3 * V.vTwist) * (0.25 + 0.75 * widthEff) * (1 + 0.8 * V.droneMix)
      * Math.sin(lerp(tv, tr, V.droneMix) * st.w2 + st.ph);
    const modes = lerp(st.modes, Math.round(st.modes), V.droneMix);
    const rAmp = (0.02 + 0.1 * V.vGrain) * (0.4 + 0.6 * widthEff);
    for (let o = 0; o < FRACTAL; o++) {
      const c = st.comps[o];
      cw[o] = c.a * fractalAmt * (0.35 + 0.65 * Math.sin(tv * c.wob + c.ph) * Math.sin(tv * c.wob * 0.61 + c.ph * 1.3));
    }
    const base = s * NP;
    for (let j = 0; j < NP; j++) {
      const u = j / (NP - 1) + drift * 0.15;
      const w = wave(u, phase, st.ph * widthEff * 0.25);
      const standing = ring * Math.sin(Math.PI * u * modes + st.ph2 * (1 - V.droneMix));
      const ripple = rAmp * Math.sin(tau * u * st.rk - tv * st.rw + st.ph);
      let fractal = 0;
      for (let o = 0; o < FRACTAL; o++) {
        const c = st.comps[o];
        fractal += cw[o] * Math.sin(tau * u * c.k + tv * c.w + c.ph);
      }
      const jitter = rough > 0 ? (Math.random() - 0.5) * rough * 0.5 : 0;
      let o = env[j] * (w * m * swell * shared + standing + ripple + fractal + jitter * (0.3 + widthEff));
      if (shapeY) o = shapeY(o);
      const y = cy + Hs * o;
      ribbonY[base + j] = y;
      if (y < top) top = y;
      if (y > bottom) bottom = y;
    }
  }
  if (!(bottom >= top)) return;
  if (top < yMin) yMin = top;
  if (bottom > yMax) yMax = bottom;

  ctx.lineWidth = 0.45 + V.vWeight * 1.05;
  ctx.lineJoin = "round";
  if (!colorful) {
    ctx.strokeStyle = ink(ribbonAlpha);
    for (let s = 0; s < nStr; s++) strokeTrace(s * NP, 0, NP - 1);
    return;
  }
  // In colour every string is cut into pieces; strings cut at different points.
  const glow = S.theme === "colour-dark" ? 1.8 : 1.25;
  const alpha = Math.min(1, ribbonAlpha * glow);
  const palettes = [0, 1, 2].map((g) => paletteStops(g * V.palSpread * 120));
  for (let s = 0; s < nStr; s++) {
    const stops = palettes[s % 3];
    for (let a = 0, b = (s * 5) % RUN || RUN; a < NP - 1; a = b, b += RUN) {
      if (b > NP - 1) b = NP - 1;
      ctx.strokeStyle = colourAt(stops, (xs(a) + xs(b)) / 2, alpha);
      strokeTrace(s * NP, a, b);
    }
  }
}

/** Stroke points `a`..`b` of the string whose trace starts at `base` in ribbonY. */
function strokeTrace(base, a, b) {
  ctx.beginPath();
  ctx.moveTo(xs(a), ribbonY[base + a]);
  for (let j = a + 1; j <= b; j++) ctx.lineTo(xs(j), ribbonY[base + j]);
  ctx.stroke();
}

/** Fuzz (white): thousands of short hairs scattered through the envelope. */
function drawFuzz() {
  const { cy, Hs, act, life, widthEff, shapeY, colorful } = P;
  const whiteness = 1 - V.color;
  const hairsPerCol = Math.round((6 + 72 * V.vGrain) * whiteness * (0.25 + 0.75 * life));
  if (hairsPerCol <= 0) return;
  const colStep = 2.2;
  const layers = [0.09, 0.17, 0.32].map((a) => a * (0.6 + 0.8 * V.vWeight) * (0.4 + 0.6 * whiteness));
  const K = colorful ? SLICES : 1; // in colour each layer of hairs is cut into columns
  const paths = Array.from({ length: 3 * K }, () => new Path2D());
  const spreadK = Hs * (0.16 + 0.42 * widthEff);
  const hairLen = 4 + 30 * (0.3 + V.vGrain) * (0.4 + 0.6 * act);
  let top = Infinity, bottom = -Infinity;
  for (let x = -4; x < W + 4; x += colStep) {
    const fj = ((x + 20) / (W + 40)) * (NP - 1);
    const j0 = Math.max(0, Math.min(NP - 2, Math.floor(fj)));
    const t = fj - j0;
    const e = env[j0] + (env[j0 + 1] - env[j0]) * t;
    const c = carrier[j0] + (carrier[j0 + 1] - carrier[j0]) * t;
    const yc = cy + Hs * (shapeY ? shapeY(e * c) : e * c);
    const n = Math.round(hairsPerCol * clamp(e, 0.15, 1.6));
    const slice = Math.min(K - 1, Math.max(0, Math.floor(((x + 4) / (W + 8)) * K)));
    for (let h = 0; h < n; h++) {
      const g = (Math.random() + Math.random() + Math.random() - 1.5) * 1.15;
      const y = yc + g * spreadK * e;
      const L = (0.6 + Math.pow(Math.random(), 3) * 1.8) * hairLen * Math.min(1.3, e) * (1 - Math.abs(g) * 0.25);
      const dir = Math.random() < 0.5 ? -1 : 1;
      const xx = x + (Math.random() - 0.5) * colStep;
      const p = paths[((h + (Math.random() * 3) | 0) % 3) * K + slice];
      const y2 = y + dir * L;
      p.moveTo(xx, y);
      p.lineTo(xx + (Math.random() - 0.5) * 1.2, y2);
      if (y < top) top = y;
      if (y > bottom) bottom = y;
      if (y2 < top) top = y2;
      if (y2 > bottom) bottom = y2;
    }
  }
  ctx.lineWidth = 0.5 + V.vWeight * 0.5;
  for (let i = 0; i < 3; i++) {
    const stops = colorful ? paletteStops(i * 30) : null;
    const alpha = colorful ? Math.min(1, layers[i] * 1.2) : layers[i];
    for (let k = 0; k < K; k++) {
      ctx.strokeStyle = colorful ? colourAt(stops, ((k + 0.5) / K) * (W + 8) - 4, alpha) : ink(alpha);
      ctx.stroke(paths[i * K + k]);
    }
  }
  if (top < yMin) yMin = top;
  if (bottom > yMax) yMax = bottom;
}

/** The still thread, visible as the sound leaves. */
function drawThread() {
  const { cy, Hs, life, colorful } = P;
  if (life >= 0.6) return;
  const ta = 0.55 * (1 - life / 0.6);
  ctx.strokeStyle = colorful ? spectrum(ta, 0) : ink(ta);
  ctx.lineWidth = 0.8;
  ctx.beginPath();
  for (let j = 0; j < NP; j++) {
    const y = cy + env[j] * Hs * carrier[j];
    if (y < yMin) yMin = y;
    if (y > yMax) yMax = y;
    if (j === 0) ctx.moveTo(xs(j), y); else ctx.lineTo(xs(j), y);
  }
  ctx.stroke();
}
