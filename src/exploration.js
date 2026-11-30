// Rumor — exploration: Esplora (a new sound), Varia (small moves), Indietro (undo).
// Every change glides from the current sound to the next one.
"use strict";

// Never touched by exploration: transport, timing and the look.
const KEEP = ["playing", "volume", "theme", "fade", "sleep", "eqRange"];
const LOG_KEYS = new Set(["eqQ", "lowCut", "highCut", "filterFreq", "distTone", "breathRate"]);
const MAX_UNDO = 40;
const undoStack = [];
let morphId = null; // identifies the running morph; a new one cancels it

const rnd = Math.random;
const pick = (a) => a[Math.floor(rnd() * a.length)];
const chance = (p) => rnd() < p;
const between = (a, b) => a + (b - a) * rnd();
const logBetween = (a, b) => a * Math.pow(b / a, rnd());
const gauss = () => (rnd() + rnd() + rnd() - 1.5) / 0.5;

/** A random but coherent sound: every module has a sensible range and a chance of being on. */
function randomSound() {
  const n = clone(S);
  n.color = chance(0.25) ? between(0, 0.4) : between(0.5, 1);
  // EQ: two or three soft hills and valleys rather than independent bands.
  const R = S.eqRange;
  const bumps = Array.from({ length: 2 + Math.floor(rnd() * 2) }, () => [between(0, 9), between(-1, 1) * R * 0.75, between(0.8, 2.2)]);
  n.eq = BANDS.map((_, i) => Math.round(clamp(bumps.reduce((a, [c, g, w]) => a + g * Math.exp(-((i - c) ** 2) / (2 * w * w)), 0), -R, R) * 10) / 10);
  n.eqQ = logBetween(0.6, 2.4);
  n.lowCut = chance(0.7) ? 20 : logBetween(25, 300);
  n.highCut = chance(0.55) ? 20000 : logBetween(2500, 20000);
  n.width = between(0.3, 1);
  n.pan = chance(0.3) ? between(-0.35, 0.35) : 0;
  // Resonators make the drones. Sometimes two, a fifth or an octave apart.
  n.resonators = [];
  if (chance(0.65)) {
    const count = chance(0.35) ? 2 : 1;
    const base = 440 * Math.pow(2, Math.round(between(-33, -8)) / 12);
    const scale = chance(0.5) ? "libera" : pick(["pentatonica", "maggiore", "minore", "cromatica"]);
    for (let k = 0; k < count; k++) {
      n.resonators.push({
        id: k + 1, on: true,
        mix: count === 1 ? between(0.4, 0.95) : between(0.3, 0.7),
        root: base * (k ? pick([1.5, 2, 3, 4]) : 1),
        feedback: between(0.45, 0.95), bright: between(0.2, 0.85), detune: between(0, 0.5),
        chord: pick(["unisono", "ottava", "quinta", "quinta", "maggiore", "minore", "sospeso", "settima", "cluster"]),
        scale,
      });
    }
  }
  const filt = chance(0.5);
  n.filterMode = filt ? pick(["lp", "lp", "lp", "bp", "bp", "hp"]) : "off";
  n.filterFreq = logBetween(200, 6000);
  n.filterRes = between(0, 0.75);
  const dist = chance(0.4);
  n.distMode = dist ? pick(["soft", "soft", "hard", "fold", "fold", "crush"]) : "off";
  n.distDrive = between(0.1, 0.65);
  n.distTone = logBetween(2000, 20000);
  n.distMix = between(0.3, 0.9);
  n.reverbMix = chance(0.25) ? 0 : between(0.1, 0.65);
  n.reverbSize = between(0.4, 0.95);
  n.reverbDamp = between(0.2, 0.8);
  n.reverbPredelay = between(0, 90);
  n.breathDepth = chance(0.4) ? between(0.2, 0.7) : 0;
  n.breathRate = logBetween(0.04, 0.2);
  n.vTwist = between(0.2, 0.9);
  n.vSpeed = between(0.2, 0.7);
  n.vTrail = between(0.15, 0.7);
  n.vGrain = between(0.3, 0.8);
  n.mods = randomGestures(n, filt, dist);
  for (const k of KEEP) n[k] = S[k];
  return n;
}

/** Small moves around the current sound. */
function nearbySound() {
  const n = clone(S);
  for (const [k, [lo, hi, log]] of Object.entries(TARGETS)) {
    if (KEEP.includes(k) || k.startsWith("v") || typeof n[k] !== "number") continue;
    n[k] = log ? clamp(n[k] * Math.pow(hi / lo, gauss() * 0.04), lo, hi) : clamp(n[k] + gauss() * 0.05 * (hi - lo), lo, hi);
  }
  n.eq = n.eq.map((v) => Math.round(clamp(v + gauss() * 1.2, -S.eqRange, S.eqRange) * 10) / 10);
  for (const m of n.mods) {
    m.rate = clamp(m.rate * Math.pow(2, gauss() * 0.25), 0.01, 8);
    m.depth = clamp(m.depth + gauss() * 0.05, 0, 1);
  }
  for (const r of n.resonators) {
    for (const key of ["mix", "feedback", "bright", "detune"]) r[key] = clamp(r[key] + gauss() * 0.05, 0, 1);
    if (chance(0.15)) r.root = clamp(r.root * Math.pow(2, pick([-7, -5, 5, 7]) / 12), 27.5, 880);
  }
  return n;
}

/** Palette families: from one hue to the whole rainbow. */
function randomPalette(n) {
  const family = pick(["mono", "mono", "analoga", "analoga", "arcobaleno", "pastello", "notte", "duotono"]);
  const sign = () => pick([-1, 1]);
  n.palHue = rnd() * 360;
  n.palDrift = chance(0.35) ? 0 : between(0.03, 0.4);
  n.palSpread = between(0, 0.5);
  if (family === "mono") { n.palSpan = between(-12, 12); n.palSat = between(0.35, 1); n.palLight = between(0.3, 0.55); n.palSpread = between(0, 0.12); }
  else if (family === "analoga") { n.palSpan = sign() * between(30, 90); n.palSat = between(0.5, 0.95); n.palLight = between(0.35, 0.55); }
  else if (family === "arcobaleno") { n.palSpan = sign() * between(240, 360); n.palSat = between(0.7, 1); n.palLight = between(0.4, 0.55); }
  else if (family === "pastello") { n.palSpan = sign() * between(60, 200); n.palSat = between(0.35, 0.65); n.palLight = between(0.62, 0.75); }
  else if (family === "notte") { n.palSpan = sign() * between(20, 120); n.palSat = between(0.5, 0.9); n.palLight = between(0.18, 0.32); }
  else { n.palSpan = sign() * between(150, 200); n.palSat = between(0.6, 1); n.palLight = between(0.38, 0.52); n.palSpread = between(0.4, 0.9); }
  return n;
}

/**
 * Modulation as musical gestures. Each gesture knows its target, shape and speed,
 * so fast ones (tremolo, wah, autopan) and melodic ones (steps on a resonator's
 * pitch) come up as often as slow drifts.
 */
function randomGestures(n, filt, dist) {
  const R = n.resonators;
  const anyRes = () => pick(R);
  // [weight, build]; a weight of 0 makes the gesture unavailable.
  const G = [
    [R.length ? 4 : 0, () => {
      const r = anyRes();
      if (r.scale === "libera") r.scale = pick(["pentatonica", "pentatonica", "minore", "maggiore"]);
      return { target: `res${r.id}.root`, shape: "steps", rate: logBetween(0.2, 3), depth: between(0.1, 0.3), loopLen: chance(0.6) ? pick([3, 4, 5, 6, 8, 12, 16]) : 0, mutate: between(0, 0.35), dist: pick(["uniform", "center"]) };
    }],
    [R.length ? 2 : 0, () => ({ target: `res${anyRes().id}.root`, shape: "perlin", rate: logBetween(0.03, 0.3), depth: between(0.03, 0.12), octaves: 1 + Math.floor(rnd() * 3) })],
    [R.length ? 2 : 0, () => ({ target: `res${anyRes().id}.bright`, shape: pick(["perlin", "smooth", "sine"]), rate: logBetween(0.05, 0.6), depth: between(0.2, 0.6) })],
    [R.length ? 1.5 : 0, () => ({ target: `res${anyRes().id}.mix`, shape: pick(["perlin", "sine", "triangle"]), rate: logBetween(0.03, 0.4), depth: between(0.2, 0.5), polarity: "down" })],
    [R.length > 1 ? 1 : 0, () => ({ target: `res${anyRes().id}.detune`, shape: "perlin", rate: logBetween(0.05, 0.5), depth: between(0.2, 0.6) })],
    // Tremolo, pulse and slow swells on the volume.
    [2, () => ({ target: "volume", shape: pick(["sine", "sine", "triangle"]), rate: logBetween(2, 9), depth: between(0.15, 0.45), polarity: "down" })],
    [1.5, () => ({ target: "volume", shape: pick(["square", "saw", "steps"]), rate: logBetween(0.4, 4), depth: between(0.25, 0.6), polarity: "down", chance: between(0.6, 1), jitter: chance(0.5) ? between(0.1, 0.5) : 0 })],
    [1, () => ({ target: "volume", shape: "perlin", rate: logBetween(0.05, 0.4), depth: between(0.15, 0.4), polarity: "down" })],
    // Filter: slow breath or fast wah.
    [filt ? 2.5 : 0.5, () => ({ target: "filterFreq", shape: pick(["perlin", "smooth", "sine"]), rate: logBetween(0.03, 0.4), depth: between(0.15, 0.45) })],
    [filt ? 1.5 : 0, () => ({ target: "filterFreq", shape: pick(["sine", "triangle", "saw"]), rate: logBetween(1.5, 7), depth: between(0.08, 0.25) })],
    [filt ? 1 : 0, () => ({ target: "filterRes", shape: "perlin", rate: logBetween(0.05, 0.5), depth: between(0.2, 0.5) })],
    // Space.
    [1.5, () => ({ target: "pan", shape: pick(["sine", "perlin"]), rate: logBetween(0.03, 0.5), depth: between(0.2, 0.6) })],
    [1, () => ({ target: "pan", shape: pick(["sine", "square", "triangle"]), rate: logBetween(1.5, 6), depth: between(0.2, 0.5) })],
    [1, () => ({ target: "width", shape: "perlin", rate: logBetween(0.05, 0.5), depth: between(0.2, 0.5) })],
    [1, () => ({ target: "reverbMix", shape: pick(["perlin", "smooth"]), rate: logBetween(0.03, 0.3), depth: between(0.15, 0.4) })],
    // Tone.
    [2, () => ({ target: "eq", shape: pick(["perlin", "perlin", "smooth", "steps"]), rate: logBetween(0.05, 1), depth: between(0.15, 0.45), walk: chance(0.5) ? 1 : between(0.2, 0.6) })],
    [1, () => ({ target: "color", shape: pick(["perlin", "smooth", "sine"]), rate: logBetween(0.03, 0.5), depth: between(0.2, 0.6) })],
    [dist ? 1.5 : 0, () => ({ target: "distDrive", shape: pick(["perlin", "smooth", "sine", "steps"]), rate: logBetween(0.05, 2), depth: between(0.2, 0.5) })],
    [1, () => ({ target: "breathDepth", shape: "perlin", rate: logBetween(0.03, 0.2), depth: between(0.2, 0.6), polarity: "up" })],
    // Picture.
    [isColourTheme() ? 1.5 : 0, () => ({ target: "palHue", shape: pick(["perlin", "saw", "smooth"]), rate: logBetween(0.02, 0.3), depth: between(0.1, 0.5) })],
    [0.8, () => ({ target: "vTwist", shape: "perlin", rate: logBetween(0.05, 0.5), depth: between(0.2, 0.5) })],
  ];
  const count = chance(0.12) ? 0 : 1 + Math.floor(rnd() * 4);
  const mods = [];
  const used = new Set();
  for (let k = 0; k < count; k++) {
    const pool = G.filter((g) => g[0] > 0 && !used.has(g));
    if (!pool.length) break;
    // Weighted draw without repetition.
    let x = rnd() * pool.reduce((a, g) => a + g[0], 0);
    let g = pool[0];
    for (const c of pool) { x -= c[0]; if (x <= 0) { g = c; break; } }
    used.add(g);
    mods.push({ ...MOD_DEFAULTS, phase: rnd(), ...g[1](), id: mods.length + 1, on: true });
  }
  // Sometimes one more modulator that moves another one's speed or depth.
  if (mods.length && chance(0.3)) {
    const t = pick(mods);
    mods.push({ ...MOD_DEFAULTS, id: mods.length + 1, on: true, shape: "perlin", target: `mod${t.id}.${pick(["rate", "depth"])}`, rate: logBetween(0.02, 0.15), depth: between(0.2, 0.5) });
  }
  return mods;
}

/** Glide from the current sound to `target`. Discrete choices switch at once. */
function morphTo(target, ms = 1500, remember = true) {
  if (remember) {
    undoStack.push(clone(S));
    if (undoStack.length > MAX_UNDO) undoStack.shift();
  }
  renderUndo();
  const from = clone(S);
  for (const k of Object.keys(target)) if (typeof target[k] !== "number" && k !== "eq") S[k] = clone(target[k]);
  renderMods();
  refreshModFlags();
  const id = (morphId = {});
  tween(ms, easeInOut, (e) => {
    if (morphId !== id) return false;
    for (const key of Object.keys(target)) {
      if (typeof target[key] !== "number" || KEEP.includes(key)) continue;
      const a = from[key], b = target[key];
      S[key] = LOG_KEYS.has(key) && a > 0 && b > 0 ? Math.exp(lerp(Math.log(a), Math.log(b), e)) : lerp(a, b, e);
    }
    S.eq = from.eq.map((a, i) => lerp(a, target.eq[i], e));
    // Resonators present on both sides glide; new ones simply appear.
    S.resonators.forEach((r, i) => {
      const a = from.resonators.find((x) => x.id === r.id), b = target.resonators[i];
      if (!a || !b) return;
      for (const key of ["mix", "feedback", "bright", "detune"]) r[key] = lerp(a[key], b[key], e);
      r.root = Math.exp(lerp(Math.log(a.root), Math.log(b.root), e));
    });
    syncDisplay();
    refreshAll(true);
    sendSettings();
  });
}

function renderUndo() {
  $("#undo").classList.toggle("off", !undoStack.length);
}

function explore() {
  if (!S) return;
  const n = randomSound();
  if (isColourTheme()) randomPalette(n);
  morphTo(n, 1600);
}

function vary() {
  if (S) morphTo(nearbySound(), 900);
}

function undo() {
  if (!undoStack.length) return;
  morphTo(undoStack.pop(), 900, false);
}

function explorePalette() {
  morphTo(randomPalette(clone(S)), 1200);
}
