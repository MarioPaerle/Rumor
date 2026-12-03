// Rumor — exploration: Explore, Drift, Vary and Back.
"use strict";

// Never touched by exploration: transport, timing and the look.
const KEEP = ["playing", "volume", "theme", "motion", "fade", "sleep", "eqRange", "exploreOff"];

// What Explore and Vary may change. A group the listener switches off is left as it is.
const EXPLORE_GROUPS = [
  ["tone", "Tone"],
  ["resonances", "Resonances"],
  ["filter", "Filter"],
  ["distortion", "Distortion"],
  ["space", "Space"],
  ["drums", "Drums"],
  ["modulation", "Modulation"],
  ["pitch", "Pitch moves"],
  ["volume", "Volume moves"],
  ["fast", "Fast moves"],
  ["picture", "Picture"],
];
const allowed = (group) => !(S.exploreOff || []).includes(group);
const FAST = 1.2; // Hz: above this a modulator counts as a fast move

// Slow arcs: axes Explore settles and then lets rise and fall, ten to twenty times
// slower than everything else. Vary leaves them alone.
const ARC_AXES = [
  ["bpm", "BPM", "bpm", [0.1, 0.18]],
  ["pitch", "Pitch", "transpose", [0.08, 0.2]],
  ["colour", "Colour", "color", [0.15, 0.3]],
  ["filter", "Filter", "filterFreq", [0.08, 0.15]],
  ["reverb", "Reverb", "reverbMix", [0.15, 0.3]],
];
const arcOn = (axis) => (S.arcs || []).includes(axis);
/** Settings an arc axis holds still under Vary. */
function arcKeys() {
  return new Set(ARC_AXES.filter(([axis]) => arcOn(axis)).map(([, , key]) => key));
}

/** A slow arc over `axis`: the Arch shape (random ramps that would rather rise then fall). */
function arcMod(axis, mods, id) {
  const [, , target, [lo, hi]] = ARC_AXES.find(([a]) => a === axis);
  const rates = mods.filter((m) => !m.arc && !m.target.startsWith("mod")).map((m) => m.rate).sort((a, b) => a - b);
  const typical = rates.length ? rates[Math.floor(rates.length / 2)] : 0.1;
  return {
    ...MOD_DEFAULTS, id, on: true, arc: true, shape: "arch", target,
    rate: clamp(typical / between(10, 20), 1 / 240, 1 / 30),
    depth: between(lo, hi), jitter: between(0.2, 0.5), phase: 0, seed: 1 + Math.floor(rnd() * 99999),
  };
}

/** Replace the arcs in `n` with fresh ones for every chosen axis that applies to it. */
function withArcs(n) {
  const mods = n.mods.filter((m) => !m.arc);
  for (const [axis] of ARC_AXES) {
    if (!arcOn(axis) || (axis === "filter" && n.filterMode === "off")) continue;
    if (mods.length >= MAX_MODS) break;
    mods.push(arcMod(axis, mods, mods.reduce((a, m) => Math.max(a, m.id), 0) + 1));
  }
  n.mods = mods;
  return n;
}

/** Which explore group a setting belongs to. */
function groupOf(key) {
  if (key === "color" || key.startsWith("eq") || key.endsWith("Cut")) return "tone";
  if (key === "volume") return "volume";
  if (key.startsWith("filter")) return "filter";
  if (key.startsWith("dist")) return "distortion";
  if (key.startsWith("pal") || /^v[A-Z]/.test(key)) return "picture";
  if (key === "bpm" || key.startsWith("drum")) return "drums";
  if (key === "transpose") return "pitch";
  return "space"; // width, pan, reverb, breath
}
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
function randomSound(choices = null) {
  const n = clone(S);
  // The palette leans toward Dune and Blade Runner 2049: dark, low, wide, brassy, in vast rooms.
  n.color = choices ? rnd() : chance(0.15) ? between(0, 0.4) : between(0.55, 1);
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
  const count = choices?.resonances ?? (chance(0.65) ? (chance(0.35) ? 2 : 1) : 0);
  if (count) {
    const base = 440 * Math.pow(2, Math.round(between(-38, -14)) / 12);
    const scale = chance(0.5) ? "free" : pick(["pentatonic", "major", "minor", "chromatic"]);
    for (let k = 0; k < count; k++) {
      n.resonators.push({
        id: k + 1, on: true,
        mix: count === 1 ? between(0.4, 0.95) : between(0.3, 0.7),
        root: base * (k ? pick([1.5, 2, 3, 4]) : 1),
        feedback: between(0.45, 0.95), bright: between(0.2, 0.85), detune: between(0, 0.5),
        chord: chance(0.12) ? "shepard" : pick(["octave", "fifth", "fifth", "minor", "minor", "minor", "sus", "sus", "cluster", "major", "seventh", "unison"]),
        rise: round2(pick([-1, 1, 1]) * between(0.3, 0.7)),
        scale,
      });
    }
  }
  n.filterMode = choices?.filterMode ?? (chance(0.55) ? pick(["lp", "lp", "lp", "lp", "bp", "hp"]) : "off");
  n.filterFreq = logBetween(200, 6000);
  n.filterRes = between(0, 0.75);
  n.distMode = choices?.distMode ?? (chance(0.55) ? pick(["soft", "soft", "soft", "fold", "fold", "hard", "crush"]) : "off");
  n.distDrive = between(0.2, 0.6);
  n.distTone = logBetween(1500, 9000);
  n.distMix = between(0.3, 0.9);
  n.reverbMix = (choices?.reverb ?? !chance(0.12)) ? between(0.3, 0.75) : 0;
  n.reverbSize = between(0.65, 0.98);
  n.reverbDamp = between(0.2, 0.8);
  n.reverbPredelay = between(0, 90);
  n.breathDepth = (choices?.breath ?? chance(0.4)) ? between(0.2, 0.7) : 0;
  n.breathRate = logBetween(0.04, 0.2);
  n.vTwist = between(0.2, 0.9);
  n.vSpeed = between(0.2, 0.7);
  n.vTrail = between(0.15, 0.7);
  n.vGrain = between(0.3, 0.8);
  if (choices) {
    n.reverbWidth = between(0.3, 1);
    n.vStrands = between(0.3, 0.8);
    n.vWeight = between(0.25, 0.75);
    n.vHeight = between(0.3, 0.85);
  }
  for (const k of Object.keys(n)) {
    if (typeof n[k] === "number" || k === "eq" || k === "filterMode" || k === "distMode") {
      if (!allowed(groupOf(k))) n[k] = clone(S[k]);
    }
  }
  // Drift keeps the drums it found: strokes don't glide.
  n.drums = choices || !allowed("drums") ? clone(S.drums || []) : randomDrums(n);
  if (!choices && allowed("pitch")) randomHarmony(n);
  if (!allowed("resonances") || (choices && !allowed("pitch"))) n.resonators = clone(S.resonators);
  if (!allowed("modulation")) n.mods = clone(S.mods);
  else if (choices) n.mods = choices.modulation ? randomDriftMods(n) : [];
  else n.mods = randomGestures(n, n.filterMode !== "off", n.distMode !== "off");
  for (const k of KEEP) n[k] = S[k];
  if (choices) {
    n.harmony = S.harmony;
    n.progression = clone(S.progression || []);
    // Drift keeps the arcs it found.
    const arcs = S.mods.filter((m) => m.arc);
    n.mods = n.mods.slice(0, MAX_MODS - arcs.length);
    let id = n.mods.reduce((a, m) => Math.max(a, m.id), 0);
    n.mods = n.mods.concat(arcs.map((m) => ({ ...clone(m), id: ++id })));
  } else {
    n.transpose = 0;
    withArcs(n);
  }
  if (S.mode === "simple") simplify(n);
  return n;
}

/** Simple mode: no drums, patterns, harmony or arcs; nothing the simple panels can't show. */
function simplify(n) {
  n.drums = [];
  n.harmony = "off";
  n.filterMode = "off";
  n.distMode = "off";
  n.mods = n.mods.filter((m) => !m.arc && !(m.sync > 0) && !m.target.startsWith("drum") && !m.target.startsWith("mod") && m.target !== "bpm");
  n.mods.forEach((m, i) => { m.id = i + 1; });
  return n;
}

// ------------------------------------------------------------------ harmony

// Progressions in the dark, slow-moving vein of Dune and Blade Runner 2049:
// [semitones above the root, chord] for each step.
const PROGRESSIONS = {
  dune: [[0, "minor"], [8, "major"], [0, "minor"], [1, "major"]], // i - bVI - i - bII
  2049: [[0, "minor"], [8, "major"], [3, "major"], [10, "major"]], // i - bVI - bIII - bVII
  lament: [[0, "minor"], [10, "major"], [8, "major"], [7, "major"]], // i - bVII - bVI - V
  phrygian: [[0, "minor"], [1, "major"]], // i - bII
  mediant: [[0, "minor"], [4, "minor"], [0, "minor"], [8, "minor"]], // chromatic mediants
  drone: [[0, "fifth"], [5, "fifth"], [0, "fifth"], [10, "sus"]], // i - iv - i - bVII
};
// Moves away from the tonic, weighted toward the darker ones.
const DARK_MOVES = [
  [8, "major", 3], [10, "major", 3], [1, "major", 2], [5, "minor", 2], [3, "major", 2],
  [4, "minor", 1.5], [8, "minor", 1.5], [7, "minor", 1], [10, "sus", 1], [0, "sus", 1],
];
const toSteps = (list) => list.map(([shift, chord]) => ({ shift, chord }));

function darkMove(not) {
  const pool = DARK_MOVES.filter(([s, c]) => !(not && s === not.shift && c === not.chord));
  let x = rnd() * pool.reduce((a, m) => a + m[2], 0);
  for (const [shift, chord, w] of pool) { x -= w; if (x <= 0) return { shift, chord }; }
  return { shift: pool[0][0], chord: pool[0][1] };
}

/** A progression made up on the spot: it starts home, wanders to dark places, keeps coming back. */
function randomProgression() {
  const len = pick([2, 4, 4, 4, 8]);
  const steps = [{ shift: 0, chord: chance(0.75) ? "minor" : "fifth" }];
  for (let i = 1; i < len; i++) {
    steps.push(i % 2 === 0 && chance(0.4) ? { ...steps[0] } : darkMove(steps[i - 1]));
  }
  return steps;
}

/** Vary a progression: one chord, never the first, moves somewhere else. */
function mutateProgression(steps) {
  const s = clone(steps);
  if (s.length > 1) { const i = 1 + Math.floor(rnd() * (s.length - 1)); s[i] = darkMove(s[i]); }
  return s;
}

function setProgression(n, name) {
  n.harmony = name;
  n.chordBeats ??= 16;
  n.portamento ??= 1.5;
  n.glideSpread ??= 0.6;
  n.progression = name === "off" ? [] : name === "random" ? randomProgression() : toSteps(PROGRESSIONS[name]);
}

/** Explore: sometimes the resonances get a progression to move through. */
function randomHarmony(n) {
  if (!n.resonators.length || !chance(0.45)) { n.harmony = "off"; n.progression = []; return; }
  setProgression(n, pick(["dune", "2049", "lament", "phrygian", "mediant", "drone", "random", "random"]));
  n.chordBeats = pick([8, 16, 16, 32]);
  // Glides from a near jump to a slow slide; each change of chord draws its own.
  n.portamento = round2(logBetween(0.03, 3));
  n.glideSpread = round2(rnd());
  if (!n.drums?.length) n.bpm = Math.round(between(60, 100));
}

/** Small moves around the current sound. */
// How far Vary moves, as a share of each control's travel: enough to hear, not a new sound.
const VARY = 0.12;

function nearbySound() {
  const n = clone(S);
  const held = arcKeys();
  const pitchHeld = held.has("transpose");
  for (const [k, [lo, hi, log]] of Object.entries(TARGETS)) {
    if (KEEP.includes(k) || held.has(k) || k === "transpose" || k.startsWith("v") || typeof n[k] !== "number" || !allowed(groupOf(k))) continue;
    n[k] = log ? clamp(n[k] * Math.pow(hi / lo, gauss() * VARY * 0.8), lo, hi) : clamp(n[k] + gauss() * VARY * (hi - lo), lo, hi);
  }
  if (allowed("tone")) n.eq = n.eq.map((v) => Math.round(clamp(v + gauss() * 2.5, -S.eqRange, S.eqRange) * 10) / 10);
  if (allowed("modulation")) {
    for (const m of n.mods) {
      if (m.sync > 0 || m.arc) continue;
      m.rate = clamp(m.rate * Math.pow(2, gauss() * 0.5), 0.01, allowed("fast") ? 8 : Math.max(m.rate, FAST));
      m.depth = clamp(m.depth + gauss() * VARY, 0, 1);
    }
    // Now and then one movement is swapped for another.
    if (n.mods.length && chance(0.35)) {
      const fresh = randomGestures(n, n.filterMode !== "off", n.distMode !== "off").find((m) => !m.target.startsWith("mod") && !held.has(m.target));
      const swappable = n.mods.filter((m) => !m.arc && !m.target.startsWith("mod"));
      if (fresh && swappable.length) {
        const old = pick(swappable);
        Object.assign(old, { ...fresh, id: old.id });
      }
    }
  }
  if (allowed("resonances")) {
    for (const r of n.resonators) {
      for (const key of ["mix", "feedback", "bright", "detune"]) r[key] = clamp(r[key] + gauss() * VARY, 0, 1);
      if (allowed("pitch") && !pitchHeld && chance(0.3)) r.root = clamp(r.root * Math.pow(2, pick([-7, -5, 5, 7]) / 12), 27.5, 880);
    }
  }
  if (n.progression?.length) {
    n.portamento = clamp(n.portamento * Math.pow(2, gauss() * 0.7), 0.02, 8);
    n.glideSpread = clamp(n.glideSpread + gauss() * VARY, 0, 1);
  }
  if (allowed("pitch") && !pitchHeld && n.progression?.length && chance(0.2)) {
    n.progression = mutateProgression(n.progression);
    if (n.harmony !== "random") n.harmony = "custom";
  }
  if (allowed("drums")) {
    for (const d of n.drums || []) {
      for (const key of ["tone", "bend", "hardness", "strike", "slap", "body", "bass", "drive", "loose", "spread", "send"]) d[key] = clamp(d[key] + gauss() * VARY, 0, 1);
      d.decay = clamp(d.decay * Math.pow(2, gauss() * 0.4), 0.2, 12);
      if (d.steps?.length && chance(0.7)) {
        d.steps = mutateSteps(d.steps);
        if (d.pattern !== "random") d.pattern = "custom";
      }
      if (d.pattern === "risset") d.rissetBars = clamp(d.rissetBars * Math.pow(2, gauss() * 0.4), 2, 64);
      if (allowed("pitch") && !pitchHeld) d.pitch = clamp(d.pitch * Math.pow(2, gauss() * 2 / 12), 20, 160);
    }
  }
  return n;
}

// ------------------------------------------------------------------ rhythm

// One bar of sixteenths each: the strength of every step, 0 = rest.
const STEP_PATTERNS = {
  heartbeat: [1, 0, 0, 0.7, 0, 0, 0, 0, 1, 0, 0, 0.7, 0, 0, 0, 0],
  gallop: [1, 0, 0.55, 0.7, 0.9, 0, 0.55, 0.7, 0.9, 0, 0.55, 0.7, 0.9, 0, 0.55, 0.7],
  tresillo: [1, 0, 0, 0.8, 0, 0, 0.8, 0, 1, 0, 0, 0.8, 0, 0, 0.8, 0],
  march: [1, 0, 0, 0, 0.6, 0, 0.6, 0, 1, 0, 0, 0, 0.6, 0.6, 0.6, 0],
  ostinato: [1, 0, 0, 0.8, 0, 0, 0.8, 0, 0, 0.8, 0, 0, 1, 0, 0.6, 0.6],
};
const round2 = (v) => Math.round(v * 100) / 100;

/**
 * A new rhythm that still sounds like drumming: the downbeat always lands, beats
 * are likelier than off-beats, off-beats than sixteenths, strong steps are louder,
 * and a second bar now and then ends in a fill.
 */
function randomSteps(density = between(0.25, 0.65)) {
  const bar = () => {
    const s = new Array(16).fill(0);
    for (let i = 0; i < 16; i++) {
      const weight = i % 8 === 0 ? 0.95 : i % 4 === 0 ? 0.65 : i % 2 === 0 ? 0.35 : 0.16;
      if (chance(Math.min(1, weight * density * 1.7))) s[i] = round2(i % 4 === 0 ? between(0.75, 1) : between(0.4, 0.8));
    }
    s[0] = 1;
    return s;
  };
  const one = bar();
  if (!chance(0.45)) return one;
  const two = one.slice();
  for (let i = 12; i < 16; i++) two[i] = chance(0.6) ? round2(between(0.45, 0.9)) : 0;
  return one.concat(two);
}

/** Vary a rhythm a little: a step or two moves, the accents breathe. The downbeat stays. */
function mutateSteps(steps) {
  const s = steps.map((v) => (v ? round2(clamp(v + gauss() * 0.1, 0.3, 1)) : 0));
  for (let k = 0; k < 1 + Math.floor(rnd() * 2); k++) {
    const i = 1 + Math.floor(rnd() * (s.length - 1));
    s[i] = s[i] ? 0 : round2(between(0.4, 0.8));
  }
  s[0] = s[0] || 1;
  return s;
}

/** A rhythm for drum number `k` of a group: the first keeps the pulse, the others answer. */
function randomPattern(k) {
  const pick1 = k === 0
    ? pick(["pulse", "pulse", "heartbeat", "march", "ostinato", "tresillo", "random", "random", "risset"])
    : pick(["random", "random", "gallop", "tresillo", "pulse", "heartbeat"]);
  if (pick1 === "pulse") return { pattern: "pulse", steps: [], every: k === 0 ? pick([2, 4, 4, 8]) : pick([1, 2, 0.5]) };
  if (pick1 === "risset") return { pattern: "risset", steps: [], rissetBars: Math.round(logBetween(8, 32)), rissetDir: chance(0.75) ? 1 : -1 };
  if (pick1 === "random") return { pattern: "random", steps: randomSteps() };
  return { pattern: pick1, steps: STEP_PATTERNS[pick1].slice() };
}

/** Big drums, sometimes: deep, long, in a large hall, with a pattern of their own. */
function randomDrums(n) {
  if (!chance(0.45)) return [];
  n.bpm = Math.round(between(60, 112));
  n.drumHallMix = between(0.5, 0.85);
  n.drumHallSize = between(0.7, 1);
  n.drumHallDecay = between(4, 10);
  n.drumHallDamp = between(0.3, 0.6);
  n.drumHallPredelay = between(20, 80);
  const count = pick([1, 1, 1, 2, 2, 3]);
  const base = logBetween(28, 70);
  return Array.from({ length: count }, (_, k) => ({
    ...DRUM_DEFAULTS,
    id: k + 1,
    pitch: clamp(base * [1, 1.5, 1.25][k], 20, 160),
    decay: between(2, 6),
    tone: between(0.1, 0.5),
    bass: between(0.3, 0.8),
    bend: between(0.05, 0.4),
    hardness: between(0.2, 0.7),
    strike: between(0.3, 0.7),
    slap: between(0.2, 0.6),
    body: between(0.3, 0.7),
    drive: between(0.2, 0.7),
    ensemble: pick([3, 4, 5, 6, 6, 8]),
    loose: between(0.2, 0.6),
    spread: between(0.4, 0.9),
    send: between(0.5, 0.9),
    level: between(0.6, 0.9),
    pan: [0, -0.45, 0.45][k],
    ...randomPattern(k),
  }));
}

/** Palette families: from one hue to the whole rainbow. */
function randomPalette(n) {
  const family = pick(["mono", "mono", "analogous", "analogous", "rainbow", "pastel", "night", "duotone"]);
  const sign = () => pick([-1, 1]);
  n.palHue = rnd() * 360;
  n.palDrift = chance(0.35) ? 0 : between(0.03, 0.4);
  n.palSpread = between(0, 0.5);
  if (family === "mono") { n.palSpan = between(-12, 12); n.palSat = between(0.35, 1); n.palLight = between(0.3, 0.55); n.palSpread = between(0, 0.12); }
  else if (family === "analogous") { n.palSpan = sign() * between(30, 90); n.palSat = between(0.5, 0.95); n.palLight = between(0.35, 0.55); }
  else if (family === "rainbow") { n.palSpan = sign() * between(240, 360); n.palSat = between(0.7, 1); n.palLight = between(0.4, 0.55); }
  else if (family === "pastel") { n.palSpan = sign() * between(60, 200); n.palSat = between(0.35, 0.65); n.palLight = between(0.62, 0.75); }
  else if (family === "night") { n.palSpan = sign() * between(20, 120); n.palSat = between(0.5, 0.9); n.palLight = between(0.18, 0.32); }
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
  // [weight, build, group]; a weight of 0 makes the gesture unavailable.
  const G = [
    [R.length ? 4 : 0, () => {
      const r = anyRes();
      if (r.scale === "free") r.scale = pick(["pentatonic", "pentatonic", "minor", "major"]);
      return { target: `res${r.id}.root`, shape: "steps", rate: logBetween(0.2, 3), depth: between(0.1, 0.3), loopLen: chance(0.6) ? pick([3, 4, 5, 6, 8, 12, 16]) : 0, mutate: between(0, 0.35), dist: pick(["uniform", "center"]) };
    }, "pitch"],
    [R.length ? 2 : 0, () => ({ target: `res${anyRes().id}.root`, shape: "perlin", rate: logBetween(0.03, 0.3), depth: between(0.03, 0.12), octaves: 1 + Math.floor(rnd() * 3) }), "pitch"],
    [R.length ? 2 : 0, () => ({ target: `res${anyRes().id}.bright`, shape: pick(["perlin", "smooth", "sine"]), rate: logBetween(0.05, 0.6), depth: between(0.2, 0.6) })],
    [R.length ? 1.5 : 0, () => ({ target: `res${anyRes().id}.mix`, shape: pick(["perlin", "sine", "triangle"]), rate: logBetween(0.03, 0.4), depth: between(0.2, 0.5), polarity: "down" })],
    [R.length > 1 ? 1 : 0, () => ({ target: `res${anyRes().id}.detune`, shape: "perlin", rate: logBetween(0.05, 0.5), depth: between(0.2, 0.6) })],
    // Tremolo, pulse and slow swells on the volume.
    [2, () => ({ target: "volume", shape: pick(["sine", "sine", "triangle"]), rate: logBetween(2, 9), depth: between(0.15, 0.45), polarity: "down" }), "volume"],
    [1.5, () => ({ target: "volume", shape: pick(["square", "saw", "steps"]), rate: logBetween(0.4, 4), depth: between(0.25, 0.6), polarity: "down", chance: between(0.6, 1), jitter: chance(0.5) ? between(0.1, 0.5) : 0 }), "volume"],
    [1, () => ({ target: "volume", shape: "perlin", rate: logBetween(0.05, 0.4), depth: between(0.15, 0.4), polarity: "down" }), "volume"],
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
    // Drums: a swelling hall, a darker or brighter skin, a pitch that sinks over the bars.
    [n.drums?.length ? 1.5 : 0, () => ({ target: "drumHallMix", shape: pick(["perlin", "sine"]), rate: 0.1, sync: pick([8, 16]), depth: between(0.15, 0.4) }), "drums"],
    [n.drums?.length ? 1.5 : 0, () => ({ target: `drum${pick(n.drums).id}.tone`, shape: pick(["steps", "perlin", "triangle"]), rate: 0.2, sync: pick([2, 4, 8]), depth: between(0.15, 0.4) }), "drums"],
    [n.drums?.length && allowed("drums") ? 1 : 0, () => ({ target: `drum${pick(n.drums).id}.pitch`, shape: pick(["saw", "steps", "perlin"]), rate: 0.1, sync: pick([4, 8, 16]), depth: between(0.04, 0.12) }), "pitch"],
    // Picture.
    [isColourTheme() ? 1.5 : 0, () => ({ target: "palHue", shape: pick(["perlin", "saw", "smooth"]), rate: logBetween(0.02, 0.3), depth: between(0.1, 0.5) }), "picture"],
    [0.8, () => ({ target: "vTwist", shape: "perlin", rate: logBetween(0.05, 0.5), depth: between(0.2, 0.5) }), "picture"],
  ];
  const count = chance(0.12) ? 0 : 1 + Math.floor(rnd() * 4);
  const mods = [];
  const used = new Set();
  for (let k = 0; k < count; k++) {
    const pool = G.filter((g) => g[0] > 0 && !used.has(g) && (!g[2] || allowed(g[2])));
    if (!pool.length) break;
    // Weighted draw without repetition.
    let x = rnd() * pool.reduce((a, g) => a + g[0], 0);
    let g = pool[0];
    for (const c of pool) { x -= c[0]; if (x <= 0) { g = c; break; } }
    used.add(g);
    const m = { ...MOD_DEFAULTS, phase: rnd(), ...g[1](), id: mods.length + 1, on: true };
    if (!allowed("fast") && m.rate > FAST) m.rate = logBetween(0.03, FAST);
    mods.push(m);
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
  stopDrift();
  if (remember) rememberSound();
  else renderUndo();
  const from = clone(S);
  for (const k of Object.keys(target)) if (typeof target[k] !== "number" && k !== "eq") S[k] = clone(target[k]);
  renderMods();
  renderDrums();
  renderHarmony();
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
    // Drums present on both sides glide too.
    (S.drums || []).forEach((d, i) => {
      const a = (from.drums || []).find((x) => x.id === d.id), b = target.drums?.[i];
      if (!a || !b) return;
      for (const key of Object.keys(b)) if (typeof b[key] === "number" && key !== "id" && key !== "every") d[key] = lerp(a[key], b[key], e);
    });
    syncDisplay();
    refreshAll(true);
    sendSettings();
  });
}

function rememberSound() {
  undoStack.push(clone(S));
  if (undoStack.length > MAX_UNDO) undoStack.shift();
  renderUndo();
}

function renderUndo() {
  $("#undo").classList.toggle("off", !undoStack.length);
}

// Drift visits every enabled combination of module states once per shuffled
// cycle. The values within each combination are freshly sampled.
function driftChoices() {
  const dimensions = [
    ["filterMode", "filter", ["off", "lp", "bp", "hp"]],
    ["distMode", "distortion", ["off", "soft", "hard", "fold", "crush"]],
    ["resonances", "resonances", allowed("pitch") ? [0, 1, 2, 3, 4] : []],
    ["reverb", "space", [false, true]],
    ["breath", "space", [false, true]],
    ["modulation", "modulation", [false, true]],
  ];
  let choices = [{}];
  for (const [key, group, values] of dimensions) {
    if (values.length && allowed(group)) {
      choices = choices.flatMap((choice) => values.map((value) => ({ ...choice, [key]: value })));
    }
  }
  for (let i = choices.length - 1; i > 0; i--) {
    const j = Math.floor(rnd() * (i + 1));
    [choices[i], choices[j]] = [choices[j], choices[i]];
  }
  return choices;
}

const isToneTarget = (target) => target === "eq" || TONE_KEYS.includes(target);

function randomDriftMods(sound) {
  const targets = ["eq", ...Object.keys(TARGETS)].filter((key) => {
    const group = groupOf(key);
    if (!allowed(group) || (key.startsWith("pal") && !isColourTheme())) return false;
    if (group === "filter" && sound.filterMode === "off") return false;
    if (group === "distortion" && sound.distMode === "off") return false;
    if (key.startsWith("reverb") && !sound.reverbMix) return false;
    return !key.startsWith("breath") || sound.breathDepth > 0;
  });
  if (allowed("resonances")) {
    for (const r of sound.resonators) {
      const keys = allowed("pitch") ? ["mix", "bright", "detune", "feedback", "root"] : ["mix", "bright", "detune", "feedback"];
      targets.push(...keys.map((key) => `res${r.id}.${key}`));
    }
  }
  const mods = [];
  const count = 1 + Math.floor(rnd() * MAX_MODS);
  while (mods.length < count && targets.length) {
    const [target] = targets.splice(Math.floor(rnd() * targets.length), 1);
    mods.push({
      ...MOD_DEFAULTS,
      id: mods.length + 1, on: true, target,
      shape: pick(["sine", "triangle", "square", "saw", "smooth", "steps", "perlin"]),
      rate: logBetween(0.02, allowed("fast") && chance(0.25) ? 5 : 0.6),
      depth: target.endsWith(".root") ? between(0.003, 0.015) : isToneTarget(target) ? between(0.02, 0.1) : between(0.05, 0.3),
      polarity: target === "volume" ? "down" : "both",
      phase: rnd(), seed: Math.floor(rnd() * 0x100000000),
    });
    if (chance(0.25)) {
      const key = allowed("fast") ? pick(["rate", "depth"]) : "depth";
      targets.push(`mod${mods.length}.${key}`);
    }
  }
  return mods;
}

const DRIFT_TICK_MS = 50;
let drift = null;

function stopDrift() {
  if (!drift) return;
  clearInterval(drift.timer);
  drift = null;
  $("#drift").setAttribute("aria-pressed", "false");
  $("#vary").setAttribute("aria-pressed", "false");
}

/**
 * Drift roams through very different sounds; Vary wanders around this one, from one
 * nearby point to the next. Both glide without pause, patterns included.
 */
function toggleDrift(mode = "drift") {
  const was = drift?.mode;
  stopDrift();
  if (was === mode || !S) return;
  morphId = null;
  $(mode === "vary" ? "#vary" : "#drift").setAttribute("aria-pressed", "true");
  drift = { mode, timer: setInterval(tickDrift, DRIFT_TICK_MS), last: performance.now(), choices: [], transition: null, started: false };
}

function beginDriftTransition() {
  const from = clone(S);
  let to;
  if (drift.mode === "vary") {
    to = nearbySound();
  } else {
    if (!drift.choices.length) drift.choices = driftChoices();
    to = randomSound(nearestChoice(from));
    gentleStep(from, to);
    if (isColourTheme() && allowed("picture")) randomPalette(to);
  }
  return {
    from, to, elapsed: 0, duration: Number($("#driftInterval").value) * 1000,
    keys: Object.keys(to).filter((key) => typeof to[key] === "number" && !KEEP.includes(key) && from[key] !== to[key]),
    resonators: resonatorVoicing(from) !== resonatorVoicing(to),
    mods: modVoicing(from) !== modVoicing(to),
    drums: drumVoicing(from) !== drumVoicing(to),
    swapped: false,
  };
}

/** What makes modulators different movements; their speed and depth can glide. */
const modVoicing = (s) => JSON.stringify(s.mods.map(({ id, target, shape, sync, arc, polarity, seed }) => [id, target, shape, sync, arc, polarity, seed]));
/** What makes drums different instruments; everything else, patterns included, can glide. */
const drumVoicing = (s) => JSON.stringify((s.drums || []).map(({ id, on, pattern, every }) => [id, on, pattern === "risset" || pattern === "pulse" || pattern === "hand" ? pattern : "steps", every]));

/** Two step patterns as equal-length lists, the shorter repeated. */
function alignSteps(a, b) {
  const n = Math.max(a.length, b.length);
  const at = (s, i) => (s.length ? s[i % s.length] : 0);
  return [Array.from({ length: n }, (_, i) => at(a, i)), Array.from({ length: n }, (_, i) => at(b, i))];
}

/** Glide drums of the same kind: every number, and the strength of every step. */
function glideDrums(from, to, e, done) {
  S.drums.forEach((d, i) => {
    const a = from.drums[i], b = to.drums[i];
    for (const key of Object.keys(b)) {
      if (typeof b[key] !== "number" || key === "id" || key === "every") continue;
      d[key] = done ? b[key] : lerp(a[key], b[key], e);
    }
    if (b.steps?.length || a.steps?.length) {
      const [sa, sb] = alignSteps(a.steps || [], b.steps || []);
      // Steps fade in and out one by one: one rhythm turns into the next.
      d.steps = done ? (b.steps || []).slice() : sa.map((x, j) => Math.round(lerp(x, sb[j], e) * 1000) / 1000);
    }
    if (done) d.pattern = b.pattern;
  });
}

// Drift wanders rather than jumps. Each step takes the next combination that
// differs least from the current one, moves only part of the way toward the new
// tone, and keeps the resonances on their notes most of the time.
const DRIFT_TONE = 0.3; // share of the way toward a new tone per step
const PITCH_MOVE = 0.15; // chance a step moves the resonances by a fourth or a fifth
const TONE_KEYS = ["color", "eqQ", "lowCut", "highCut", "filterFreq", "filterRes", "distTone"];
const GLIDING_RES_KEYS = ["mix", "feedback", "bright", "detune"];

function nearestChoice(from) {
  const now = {
    filterMode: from.filterMode, distMode: from.distMode, resonances: from.resonators.length,
    reverb: from.reverbMix > 0, breath: from.breathDepth > 0, modulation: from.mods.length > 0,
  };
  const distance = (c) => Object.keys(c).reduce((d, k) => d + (k === "resonances" ? Math.abs(c[k] - now[k]) : c[k] !== now[k]), 0);
  let best = 0;
  drift.choices.forEach((c, i) => { if (distance(c) < distance(drift.choices[best])) best = i; });
  return drift.choices.splice(best, 1)[0];
}

function gentleStep(from, to) {
  for (const k of TONE_KEYS) {
    const a = from[k], b = to[k];
    to[k] = LOG_KEYS.has(k) && a > 0 && b > 0 ? Math.exp(lerp(Math.log(a), Math.log(b), DRIFT_TONE)) : lerp(a, b, DRIFT_TONE);
  }
  to.eq = from.eq.map((a, i) => Math.round(lerp(a, to.eq[i], DRIFT_TONE) * 10) / 10);
  if (!from.resonators.length || !to.resonators.length || !allowed("pitch") || !allowed("resonances")) return;
  const first = from.resonators[0];
  let shift = chance(PITCH_MOVE) ? 2 ** (pick([-7, -5, 5, 7]) / 12) : 1;
  if (first.root * shift < 27.5 || first.root * shift > 880) shift = 1 / shift;
  to.resonators.forEach((r, k) => {
    const old = from.resonators[k];
    r.root = (old ? old.root : first.root * pick([1.5, 2])) * shift;
    r.scale = first.scale;
    if (shift === 1) r.chord = old ? old.chord : first.chord;
  });
}

/** What makes resonators sound like different notes; the rest can glide. */
const resonatorVoicing = (s) => JSON.stringify(s.resonators.map(({ id, on, root, chord, scale }) => [id, on, root, chord, scale]));

function tickDrift() {
  const now = performance.now();
  // Keep the glide smooth if the computer has just woken or a timer fired late.
  const dt = Math.min(now - drift.last, 2 * DRIFT_TICK_MS);
  drift.last = now;
  if (!S.playing) return;
  if (!drift.started) {
    rememberSound();
    drift.started = true;
  }
  const move = (drift.transition ||= beginDriftTransition());
  move.elapsed += dt;
  const progress = clamp(move.elapsed / move.duration, 0, 1);
  applyDriftTransition(move, progress);
  if (progress === 1) drift.transition = null;
}

function applyDriftTransition(move, progress) {
  const { from, to, keys } = move;
  const e = easeInOut(progress);
  for (const key of keys) {
    const a = from[key], b = to[key];
    if (progress === 1) S[key] = b;
    else if (key === "palHue") {
      const delta = ((b - a + 540) % 360) - 180;
      S[key] = (a + delta * e + 360) % 360;
    } else {
      S[key] = LOG_KEYS.has(key) && a > 0 && b > 0 ? Math.exp(lerp(Math.log(a), Math.log(b), e)) : lerp(a, b, e);
    }
  }
  S.eq = progress === 1 ? to.eq.slice() : from.eq.map((a, i) => lerp(a, to.eq[i], e));
  // The DSP eases the wet signal to dry in Off mode. Give it time to settle
  // before changing algorithms, so a filter or distortion can change quietly.
  for (const key of ["filterMode", "distMode"]) {
    if (from[key] !== to[key] && progress >= 0.45) {
      S[key] = progress < 0.55 ? "off" : to[key];
    }
  }
  // Fade out the old resonators and modulators before swapping their topology.
  const incoming = progress >= 0.5;
  const fade = incoming
    ? easeInOut(clamp((progress - 0.55) / 0.45, 0, 1))
    : 1 - easeInOut(clamp(progress / 0.45, 0, 1));
  const source = incoming ? to : from;
  if (from.distMode !== to.distMode) S.distMix = source.distMix * fade;
  if (!move.resonators) {
    S.resonators.forEach((r, i) => {
      for (const k of GLIDING_RES_KEYS) r[k] = lerp(from.resonators[i][k], to.resonators[i][k], e);
      r.rise = lerp(from.resonators[i].rise ?? 0, to.resonators[i].rise ?? 0, e);
    });
  }
  if (!move.mods) {
    S.mods.forEach((m, i) => {
      if (m.arc) return;
      const a = from.mods[i], b = to.mods[i];
      m.depth = lerp(a.depth, b.depth, e);
      m.rate = Math.exp(lerp(Math.log(a.rate), Math.log(b.rate), e));
    });
  }
  if (!move.drums) glideDrums(from, to, e, progress === 1);
  const swap = incoming && !move.swapped;
  if (swap) move.swapped = true;
  if (swap && move.drums) S.drums = clone(to.drums);
  for (const [key, amount] of [["resonators", "mix"], ["mods", "depth"]]) {
    if (!move[key]) continue;
    if (swap) S[key] = clone(source[key]);
    // Slow arcs carry on through the swap.
    S[key].forEach((item, i) => { if (!item.arc) item[amount] = source[key][i][amount] * fade; });
  }
  sendDriftSettings();
  refreshDriftDisplay(swap || progress === 1);
}

function explore() {
  if (!S) return;
  const n = randomSound();
  if (isColourTheme() && allowed("picture")) randomPalette(n);
  morphTo(n, 1600);
}


function undo() {
  if (!undoStack.length) return;
  morphTo(undoStack.pop(), 900, false);
}

function explorePalette() {
  morphTo(randomPalette(clone(S)), 1200);
}

/** The little menu under Explore: which groups it may change, and which axes get slow arcs. */
function renderExploreMenu() {
  const off = S.exploreOff || [];
  $("#exploreMenu").innerHTML = EXPLORE_GROUPS.map(([g, label]) => `<button data-g="${g}" class="${off.includes(g) ? "off" : "on"}">${label}</button>`).join("")
    + `<button class="all" data-g="">All</button>`
    + `<span class="menu-head">Slow arcs</span>`
    + ARC_AXES.map(([axis, label]) => `<button data-arc="${axis}" class="${arcOn(axis) ? "on" : "off"}">${label}</button>`).join("");
  $("#exploreFilter").textContent = off.length ? `Explore filters · ${off.length} off` : "Explore filters";
  $("#exploreFilter").classList.toggle("active", off.length > 0);
}

/** Give an axis a slow arc now (or take it away); Explore keeps the choice. */
function toggleArc(axis) {
  const [, , key] = ARC_AXES.find(([a]) => a === axis);
  const on = !arcOn(axis);
  S.arcs = ARC_AXES.map(([a]) => a).filter((a) => (a === axis ? on : arcOn(a)));
  S.mods = S.mods.filter((m) => !(m.arc && m.target === key));
  if (on && S.mods.length < MAX_MODS) S.mods.push(arcMod(axis, S.mods, S.mods.reduce((a, m) => Math.max(a, m.id), 0) + 1));
  renderExploreMenu();
  renderMods();
  sendSettings();
}

function toggleExploreGroup(g) {
  const off = new Set(S.exploreOff || []);
  if (!g) off.clear();
  else if (off.has(g)) off.delete(g);
  else off.add(g);
  S.exploreOff = EXPLORE_GROUPS.map(([k]) => k).filter((k) => off.has(k));
  if (drift) {
    drift.choices = [];
    drift.transition = null;
  }
  renderExploreMenu();
  sendSettings(false);
}
