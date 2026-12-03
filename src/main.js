// Rumor — the interface: state, controls, panels, modulators and resonators.
// exploration.js (Explore / Vary / Back) and waveform.js (the picture) are
// plain scripts loaded before this one; they share globals and only define
// functions and constants, so this file wires everything up and boots.
"use strict";

// ------------------------------------------------------------------ helpers

const $ = (s) => document.querySelector(s);
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const lerp = (a, b, t) => a + (b - a) * t;
const clone = (o) => JSON.parse(JSON.stringify(o));
const easeInOut = (k) => (k < 0.5 ? 4 * k * k * k : 1 - Math.pow(-2 * k + 2, 3) / 2);
const easeOut = (k) => 1 - Math.pow(1 - k, 3);

/**
 * Call `step(eased progress)` about 60 times a second for `ms`; stop early if it returns false.
 * A timer rather than animation frames: a glide must finish even when frames are slowed or the window is hidden.
 */
function tween(ms, ease, step) {
  const t0 = performance.now();
  const tick = () => {
    const k = clamp((performance.now() - t0) / ms, 0, 1);
    if (step(ease(k)) === false) return;
    if (k < 1) setTimeout(tick, 16);
  };
  setTimeout(tick, 0);
}

/** Pointer drag with capture: `start(e)` on press, `move(e)` while held, `end()` on release. */
function onDrag(el, { start, move, end }) {
  el.addEventListener("pointerdown", (e) => {
    el.setPointerCapture(e.pointerId);
    start?.(e);
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      end?.();
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  });
}

const pct = (v) => `${Math.round(v * 100)}%`;
const orOff = (word) => (v) => (v < 0.005 ? word : pct(v));
const hz = (v) => (v >= 1000 ? `${(v / 1000).toFixed(v >= 10000 ? 1 : 2)} kHz` : `${Math.round(v)} Hz`);
const colourName = (v) => (v < 0.01 ? "white" : v > 0.99 ? "pink" : `${Math.round(v * 100)}% pink`);
const strandCount = (v) => Math.round(12 + v * v * 168);
const NOTE = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
const noteName = (f) => {
  const n = Math.round(12 * Math.log2(f / 440)) + 57;
  return `${NOTE[((n % 12) + 12) % 12]}${Math.floor(n / 12)}`;
};
const ROMAN = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII"];

// ------------------------------------------------------------------ bridge & state

const bridge = {
  invoke: (cmd, args) => window.__TAURI__.core.invoke(cmd, args),
  listen: (event, fn) => window.__TAURI__.event.listen(event, (e) => fn(e.payload)),
};

const BANDS = [31.25, 62.5, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
const BAND_LABEL = ["31", "62", "125", "250", "500", "1", "2", "4", "8", "16"];

// Values a double-click restores.
const DEFAULTS = {
  volume: 0.55, color: 1, width: 0.85, eqQ: 1.1, eqRange: 12, lowCut: 20, highCut: 20000,
  filterFreq: 1200, filterRes: 0.3, distDrive: 0.3, distTone: 8000, distMix: 1,
  pan: 0, reverbMix: 0, reverbSize: 0.6, reverbDamp: 0.5, reverbWidth: 1, reverbPredelay: 20,
  breathDepth: 0, breathRate: 0.08, fade: 1.5, sleep: 0,
  vStrands: 0.55, vGrain: 0.5, vSpeed: 0.5, vTrail: 0.35, vWeight: 0.5, vHeight: 0.6, vTwist: 0.5,
  palHue: 350, palSpan: 280, palSat: 0.88, palLight: 0.46, palDrift: 0.25, palSpread: 0.33,
};

// Settings a modulator can move: [min, max, log, label, group].
const TARGETS = {
  volume: [0, 1, false, "Volume", "Sound"],
  bpm: [40, 200, true, "Tempo", "Sound"],
  transpose: [-12, 12, false, "Transpose", "Sound"],
  color: [0, 1, false, "Colour", "Sound"],
  pan: [-1, 1, false, "Pan", "Sound"],
  width: [0, 1, false, "Stereo width", "Sound"],
  reverbMix: [0, 1, false, "Reverb", "Space"],
  reverbSize: [0, 1, false, "Room", "Space"],
  reverbDamp: [0, 1, false, "Damping", "Space"],
  reverbWidth: [0, 1, false, "Tail width", "Space"],
  reverbPredelay: [0, 200, false, "Pre-delay", "Space"],
  breathDepth: [0, 1, false, "Breath", "Space"],
  breathRate: [0.02, 0.5, true, "Breath period", "Space"],
  filterFreq: [30, 18000, true, "Filter frequency", "Filter"],
  filterRes: [0, 1, false, "Filter resonance", "Filter"],
  distDrive: [0, 1, false, "Drive", "Distortion"],
  distTone: [500, 20000, true, "Distortion tone", "Distortion"],
  distMix: [0, 1, false, "Distortion mix", "Distortion"],
  eqQ: [0.3, 4, true, "Q", "Equaliser"],
  lowCut: [20, 1000, true, "Low cut", "Equaliser"],
  highCut: [1000, 20000, true, "High cut", "Equaliser"],
  palHue: [0, 360, false, "Hue", "Palette"],
  palSpan: [-360, 360, false, "Span", "Palette"],
  palSat: [0, 1, false, "Saturation", "Palette"],
  palLight: [0, 1, false, "Lightness", "Palette"],
  palDrift: [0, 1, false, "Drift", "Palette"],
  palSpread: [0, 1, false, "Spread", "Palette"],
  vStrands: [0, 1, false, "Strands", "Picture"],
  vGrain: [0, 1, false, "Grain", "Picture"],
  vSpeed: [0, 1, false, "Vibration", "Picture"],
  vTwist: [0, 1, false, "Twist", "Picture"],
  vTrail: [0, 1, false, "Trail", "Picture"],
  vWeight: [0, 1, false, "Line weight", "Picture"],
  vHeight: [0, 1, false, "Height", "Picture"],
};

let S = null; // the settings as the user set them
let presets = [];
let current = null; // name of the loaded preset, null once edited
let meter = { level: 0, breath: 1, env: 0, mods: [], live: null };
const D = { eq: new Array(10).fill(0) }; // displayed values: eased toward the modulated ones

let sendQueued = false;
function markSoundEdited() {
  if (current === null) return;
  current = null;
  bridge.invoke("mark_custom");
  renderPresetName();
  renderPresetList();
}

/**
 * Send S to the engine, at most about 60 times a second. A timer, not animation
 * frames: those slow down or stop when the picture is throttled or hidden. `custom` marks the sound as edited.
 */
function sendSettings(custom = true) {
  if (custom) {
    stopDrift();
    markSoundEdited();
  }
  if (sendQueued) return;
  sendQueued = true;
  setTimeout(() => {
    sendQueued = false;
    bridge.invoke("set_settings", { settings: S });
  }, 16);
}

// Drift publishes on its timer because animation frames pause when minimized.
function sendDriftSettings() {
  markSoundEdited();
  bridge.invoke("set_settings", { settings: S });
}

function applySnapshot(snap) {
  stopDrift();
  S = snap.settings;
  S.mods ||= [];
  S.resonators ||= [];
  presets = snap.presets;
  current = snap.current;
  syncDisplay(true);
  refreshAll();
}

/** The settings as they sound right now, modulation included. */
const live = () => meter.live || S;
const isColourTheme = () => (S.theme || "").startsWith("colour");

function isModulated(key) {
  const band = /^eq\d$/.test(key);
  return S.mods.some((m) => m.on && m.depth > 0 && (m.target === key || (band && m.target === "eq")));
}

/** Glide a setting to a value (double-click resets). */
function animateTo(key, to, ms, custom = true) {
  const from = S[key];
  tween(ms, easeInOut, (e) => {
    S[key] = lerp(from, to, e);
    syncDisplay();
    refreshAll(true);
    sendSettings(custom);
  });
}

// ------------------------------------------------------------------ knobs

function makeKnob(el, opts) {
  const size = 96, c = size / 2, r = 30, a0 = -135, a1 = 135;
  const polar = (deg, rr) => {
    const a = (deg * Math.PI) / 180;
    return [c + rr * Math.sin(a), c - rr * Math.cos(a)];
  };
  const [lx, ly] = polar(a0, r + 22), [rx, ry] = polar(a1, r + 22);
  const ends = opts.ends
    ? `<text class="end" x="${lx}" y="${ly + 4}" text-anchor="middle">${opts.ends[0]}</text><text class="end" x="${rx}" y="${ry + 4}" text-anchor="middle">${opts.ends[1]}</text>`
    : "";
  el.innerHTML = `<svg width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">
    <circle class="ring" cx="${c}" cy="${c}" r="${r}"/>
    <line class="pointer" x1="${c}" y1="${c}" x2="${c}" y2="${c}"/>
    <circle class="ghost" cx="${c}" cy="${c}" r="2.5"/>
    ${ends}
  </svg>`;
  const pointer = el.querySelector(".pointer");
  const ghost = el.querySelector(".ghost");
  const toDeg = (t) => a0 + (a1 - a0) * clamp(t, 0, 1);

  let lastY = 0;
  onDrag(el, {
    start: (e) => { lastY = e.clientY; },
    move: (e) => {
      const k = e.shiftKey ? 0.0012 : 0.0055;
      opts.set(clamp(opts.get() + (lastY - e.clientY) * k, 0, 1));
      lastY = e.clientY;
    },
  });
  el.addEventListener("wheel", (e) => {
    e.preventDefault();
    opts.set(clamp(opts.get() - e.deltaY * 0.0018, 0, 1));
  }, { passive: false });
  el.addEventListener("dblclick", opts.reset);

  /** `t` is the displayed value, `base` the set one (shown as a ghost when modulated). */
  return function render(t, base, modulated) {
    const deg = toDeg(t);
    const [px, py] = polar(deg, r);
    const [qx, qy] = polar(deg, r * 0.45);
    pointer.setAttribute("x1", qx.toFixed(2));
    pointer.setAttribute("y1", qy.toFixed(2));
    pointer.setAttribute("x2", px.toFixed(2));
    pointer.setAttribute("y2", py.toFixed(2));
    const [gx, gy] = polar(toDeg(base), r + 7);
    ghost.setAttribute("cx", gx.toFixed(2));
    ghost.setAttribute("cy", gy.toFixed(2));
    el.classList.toggle("mod", modulated);
  };
}

const renderColourKnob = makeKnob($("#colourKnob"), {
  ends: ["white", "pink"],
  get: () => S.color,
  set: (v) => { S.color = v; syncDisplay(); renderKnobs(); renderPlay(); syncSettings(); sendSettings(); },
  reset: () => animateTo("color", S.color < 0.5 ? 1 : 0, 900),
});
const renderVolumeKnob = makeKnob($("#volumeKnob"), {
  get: () => S.volume,
  set: setVolume,
  reset: () => animateTo("volume", DEFAULTS.volume, 500, false),
});

function setVolume(v) {
  S.volume = clamp(v, 0, 1);
  syncDisplay();
  renderKnobs();
  sendSettings(false);
}

function renderKnobs() {
  renderColourKnob(D.color, S.color, isModulated("color"));
  renderVolumeKnob(D.volume, S.volume, isModulated("volume"));
  $("#colourCaption").textContent = colourName(D.color);
  $("#volCaption").textContent = D.volume < 0.005 ? "muted" : Math.round(D.volume * 100);
}

// ------------------------------------------------------------------ transport & sleep timer

const playBtn = $("#play");
playBtn.addEventListener("click", togglePlay);

function togglePlay() {
  setPlaying(!S.playing);
  sendSettings(false);
}

function setPlaying(playing) {
  if (playing && !S.playing) sleepStart = performance.now();
  S.playing = playing;
  renderPlay();
}

function renderPlay() {
  playBtn.classList.toggle("on", S.playing);
  playBtn.setAttribute("aria-label", S.playing ? "Pause" : "Play");
  $("#playCaption").textContent = S.playing ? (D.color < 0.5 ? "white noise" : "pink noise") : "silence";
}

let sleepStart = performance.now();
const timerCaption = $("#timerCaption");
setInterval(() => {
  if (!S) return;
  if (!S.playing || !S.sleep) { timerCaption.textContent = ""; return; }
  const left = S.sleep * 60 - (performance.now() - sleepStart) / 1000;
  if (left <= 0) {
    timerCaption.textContent = "";
    S.playing = false;
    renderPlay();
    sendSettings(false);
    return;
  }
  const m = Math.floor(left / 60), s = Math.floor(left % 60);
  timerCaption.textContent = `${m}′ ${String(s).padStart(2, "0")}″`;
}, 500);

// ------------------------------------------------------------------ equaliser

const bandsEl = $("#bands");
const curve = $("#curve");
const faders = [];
let eqGeom = null; // cached layout, cleared on resize

function setBand(i, v) {
  S.eq[i] = v;
  syncDisplay();
  renderEq();
  sendSettings();
}

function glideEq(i, to, ms = 500) {
  const from = S.eq[i];
  tween(ms, easeOut, (e) => setBand(i, lerp(from, to, e)));
}

BANDS.forEach((_, i) => {
  const band = document.createElement("div");
  band.className = "band";
  band.innerHTML = `
    <div class="num">${ROMAN[i]}</div><div class="db"></div>
    <div class="fader"><div class="track"></div><div class="ghost"></div><div class="thumb"></div></div>
    <div class="hz">${BAND_LABEL[i]}${i >= 5 ? "<small>kHz</small>" : ""}</div>`;
  bandsEl.appendChild(band);
  const fader = band.querySelector(".fader");
  faders.push({ band, fader, thumb: band.querySelector(".thumb"), ghost: band.querySelector(".ghost"), db: band.querySelector(".db") });

  const setFromY = (e) => {
    const r = fader.getBoundingClientRect();
    const t = clamp(1 - (e.clientY - r.top) / r.height, 0, 1);
    let v = (t * 2 - 1) * S.eqRange;
    if (Math.abs(v) < S.eqRange * 0.025) v = 0; // gentle detent at zero
    setBand(i, Math.round(v * 10) / 10);
  };
  onDrag(fader, {
    start: (e) => { band.classList.add("drag"); setFromY(e); },
    move: setFromY,
    end: () => band.classList.remove("drag"),
  });
  fader.addEventListener("dblclick", () => glideEq(i, 0));
  fader.addEventListener("wheel", (e) => {
    e.preventDefault();
    setBand(i, clamp(Math.round((S.eq[i] - e.deltaY * 0.03) * 10) / 10, -S.eqRange, S.eqRange));
  }, { passive: false });
});

function measureEq() {
  const br = bandsEl.getBoundingClientRect();
  eqGeom = {
    w: bandsEl.offsetWidth,
    h: bandsEl.offsetHeight,
    f: faders.map(({ fader }) => {
      const r = fader.getBoundingClientRect();
      return { x: r.left - br.left + r.width / 2, top: r.top - br.top, h: r.height };
    }),
  };
  curve.setAttribute("height", eqGeom.h);
  curve.style.height = `${eqGeom.h}px`;
}

window.addEventListener("resize", () => {
  eqGeom = null;
  if (S) renderEq();
});

/** Thumbs at the displayed gains, ghosts at the set ones, and a smooth curve through the thumbs. */
function renderEq() {
  if (!eqGeom || !eqGeom.w) measureEq();
  if (!eqGeom.w) return;
  const R = S.eqRange;
  const pts = faders.map((f, i) => {
    const g = eqGeom.f[i];
    const t = clamp((D.eq[i] / R + 1) / 2, 0, 1);
    const tb = clamp((S.eq[i] / R + 1) / 2, 0, 1);
    f.thumb.style.top = `${(1 - t) * 100}%`;
    f.ghost.style.top = `${(1 - tb) * 100}%`;
    f.band.classList.toggle("mod", isModulated(`eq${i}`));
    f.db.textContent = `${D.eq[i] > 0 ? "+" : ""}${D.eq[i].toFixed(1)}`;
    return [g.x, g.top + (1 - t) * g.h];
  });
  const g0 = eqGeom.f[0];
  const midY = g0.top + g0.h / 2;
  const zero = $("#zeroLine");
  zero.setAttribute("x1", 0);
  zero.setAttribute("x2", eqGeom.w);
  zero.setAttribute("y1", midY);
  zero.setAttribute("y2", midY);
  // Catmull-Rom through the thumbs, extended flat to both edges.
  const P = [[0, pts[0][1]], ...pts, [eqGeom.w, pts[pts.length - 1][1]]];
  let d = `M${P[0][0]},${P[0][1].toFixed(1)}`;
  for (let k = 0; k < P.length - 1; k++) {
    const p0 = P[Math.max(0, k - 1)], p1 = P[k], p2 = P[k + 1], p3 = P[Math.min(P.length - 1, k + 2)];
    const c1 = [p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6];
    const c2 = [p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6];
    d += ` C${c1[0].toFixed(1)},${c1[1].toFixed(1)} ${c2[0].toFixed(1)},${c2[1].toFixed(1)} ${p2[0].toFixed(1)},${p2[1].toFixed(1)}`;
  }
  $("#curvePath").setAttribute("d", d);
}

// ------------------------------------------------------------------ rows

/**
 * A labelled slider. `spec`: { label, min, max, step?, log?, invert?, fmt, reset? }.
 * The slider runs 0..1000 and maps linearly or logarithmically onto min..max.
 */
function sliderRow(spec, get, set) {
  const el = document.createElement("div");
  el.className = "row";
  el.innerHTML = `<label>${spec.label}</label><div class="slot"><input type="range" min="0" max="1000" step="1"><span class="live"></span></div><span class="val"></span>`;
  const input = el.querySelector("input");
  const val = el.querySelector(".val");
  const dot = el.querySelector(".live");
  const { min, max } = spec;
  const toSlider = (v) => {
    const t = spec.log ? Math.log(v / min) / Math.log(max / min) : (v - min) / (max - min);
    return clamp(spec.invert ? 1 - t : t, 0, 1);
  };
  const fromSlider = (s) => {
    const t = spec.invert ? 1 - s / 1000 : s / 1000;
    const v = spec.log ? min * Math.pow(max / min, t) : min + t * (max - min);
    return spec.step ? Math.round(v / spec.step) * spec.step : v;
  };
  input.addEventListener("input", () => {
    set(fromSlider(+input.value));
    val.textContent = spec.fmt(get());
  });
  if (spec.reset) input.addEventListener("dblclick", spec.reset);
  return {
    spec, el,
    /** Move the thumb to the set value (unless it's being dragged) and print `shown`. */
    sync(shown = get()) {
      if (document.activeElement !== input) input.value = Math.round(toSlider(get()) * 1000);
      val.textContent = spec.fmt(shown);
    },
    /** Place the small live dot of a modulated row. */
    showLive(v) {
      dot.style.left = `${toSlider(v) * 100}%`;
      val.textContent = spec.fmt(v);
    },
  };
}

/** A labelled row of mutually exclusive choices. `options`: [[value, label], ...]. */
function choiceRow(label, options, get, set) {
  const el = document.createElement("div");
  el.className = "row choice";
  el.innerHTML = `<label>${label}</label><div class="choices">${options.map(([v, l]) => `<button data-v="${v}">${l}</button>`).join("")}</div>`;
  const buttons = [...el.querySelectorAll("button")];
  const sync = () => buttons.forEach((b) => b.classList.toggle("on", b.dataset.v === get()));
  buttons.forEach((b) => b.addEventListener("click", () => { set(b.dataset.v); sync(); }));
  return { el, sync };
}

/** A row of link buttons. `actions`: [[label, onClick], ...]. */
function actionLinks(actions) {
  const el = document.createElement("div");
  el.className = "actions";
  for (const [label, fn] of actions) {
    const b = document.createElement("button");
    b.className = "link";
    b.textContent = label;
    b.addEventListener("click", fn);
    el.appendChild(b);
  }
  return el;
}

/** Slider and choices bound to a field of a modulator or resonator. */
function boundSlider(obj, spec, after) {
  const row = sliderRow(spec, () => obj[spec.k], (v) => { obj[spec.k] = v; sendSettings(); after?.(v); });
  row.sync();
  return row.el;
}
/** Choices whose values are numbers (the engine reads them as numbers, not text). */
function numberChoices(obj, key, label, options, after) {
  const row = choiceRow(label, options, () => String(obj[key] ?? 0), (v) => { obj[key] = Number(v); sendSettings(); after?.(); });
  row.sync();
  return row.el;
}
function boundChoices(obj, key, label, options) {
  const row = choiceRow(label, options, () => obj[key], (v) => { obj[key] = v; sendSettings(); });
  row.sync();
  return row.el;
}

/** The card frame shared by modulators and resonators: number, custom middle, on/off, delete. */
function card(num, on, middle, { toggle, remove }) {
  const el = document.createElement("div");
  el.className = `mod-card${on ? "" : " off"}`;
  el.innerHTML = `
    <div class="mod-top">
      <span class="mod-num">${num}</span>
      ${middle}
      <button class="link toggle ${on ? "on" : "off"}">${on ? "On" : "Paused"}</button>
      <button class="del" title="Delete">×</button>
    </div>`;
  el.querySelector(".toggle").addEventListener("click", toggle);
  el.querySelector(".del").addEventListener("click", remove);
  return el;
}

// ------------------------------------------------------------------ settings panel

const THEMES = [["light", "Light"], ["dark", "Dark"], ["colour", "Colour"], ["colour-dark", "Colour on dark"]];
// Frames a second for each motion setting: drawing is nearly all the energy Rumor uses while playing.
const MOTIONS = [["fluid", "Fluid"], ["normal", "Normal"], ["calm", "Calm"], ["still", "Still"]];
const MOTION_FPS = { fluid: 60, normal: 30, calm: 12, still: 1 };

// Rows marked `keep` change the picture or the timing, not the sound: they don't make a preset "edited".
const SECTIONS = [
  {
    title: "Noise", rows: [
      { k: "color", label: "Colour", min: 0, max: 1, step: 0.001, fmt: colourName, onChange: () => renderKnobs() },
      { k: "width", label: "Stereo width", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.01 ? "mono" : pct(v)) },
    ],
  },
  {
    title: "Equaliser", rows: [
      { k: "eqQ", label: "Q", min: 0.3, max: 4, log: true, fmt: (v) => v.toFixed(2) },
      { k: "eqRange", label: "Range", min: 6, max: 24, step: 1, fmt: (v) => `± ${v} dB`, onChange: clampEqToRange },
      { k: "lowCut", label: "Low cut", min: 20, max: 1000, log: true, fmt: (v) => (v < 21 ? "open" : hz(v)) },
      { k: "highCut", label: "High cut", min: 1000, max: 20000, log: true, fmt: (v) => (v > 19800 ? "open" : hz(v)) },
    ],
    actions: [
      ["Flatten", () => S.eq.forEach((_, i) => glideEq(i, 0, 700))],
      ["Tilt", () => S.eq.forEach((_, i) => glideEq(i, clamp(Math.round((4.5 - i) * 1.4 * 10) / 10, -S.eqRange, S.eqRange), 700))],
      ["Invert", () => S.eq.forEach((v, i) => glideEq(i, -v, 700))],
    ],
  },
  {
    title: "Filter", pro: true, rows: [
      { k: "filterMode", label: "Type", choices: [["off", "Off"], ["lp", "Low-pass"], ["bp", "Band-pass"], ["hp", "High-pass"]] },
      { k: "filterFreq", label: "Frequency", min: 30, max: 18000, log: true, fmt: hz },
      { k: "filterRes", label: "Resonance", min: 0, max: 1, step: 0.001, fmt: pct },
    ],
  },
  {
    title: "Distortion", pro: true, rows: [
      { k: "distMode", label: "Type", choices: [["off", "Off"], ["soft", "Soft"], ["hard", "Hard"], ["fold", "Fold"], ["crush", "Bitcrush"]] },
      { k: "distDrive", label: "Drive", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "distTone", label: "Tone", min: 500, max: 20000, log: true, fmt: (v) => (v > 19500 ? "open" : hz(v)) },
      { k: "distMix", label: "Mix", min: 0, max: 1, step: 0.001, fmt: pct },
    ],
  },
  {
    title: "Space", rows: [
      { k: "pan", label: "Pan", min: -1, max: 1, step: 0.001, fmt: (v) => (Math.abs(v) < 0.01 ? "centre" : `${v < 0 ? "L" : "R"} ${Math.round(Math.abs(v) * 100)}`) },
      { k: "reverbMix", label: "Reverb", min: 0, max: 1, step: 0.001, fmt: orOff("dry") },
      { k: "reverbSize", label: "Room", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "reverbDamp", label: "Damping", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "reverbWidth", label: "Tail width", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "reverbPredelay", label: "Pre-delay", min: 0, max: 200, step: 1, fmt: (v) => `${Math.round(v)} ms` },
    ],
  },
  {
    title: "Breath", rows: [
      { k: "breathDepth", label: "Depth", min: 0, max: 1, step: 0.001, fmt: orOff("still") },
      { k: "breathRate", label: "Period", min: 0.02, max: 0.5, log: true, invert: true, fmt: (v) => `${(1 / v).toFixed(1)} s` },
    ],
  },
  {
    title: "Picture", rows: [
      { k: "vStrands", label: "Strands", min: 0, max: 1, step: 0.001, pro: true, fmt: (v) => `${strandCount(v)}` },
      { k: "vGrain", label: "Grain", min: 0, max: 1, step: 0.001, pro: true, fmt: pct },
      { k: "vSpeed", label: "Vibration", min: 0, max: 1, step: 0.001, pro: true, fmt: pct },
      { k: "vTwist", label: "Twist", min: 0, max: 1, step: 0.001, pro: true, fmt: pct },
      { k: "vTrail", label: "Trail", min: 0, max: 1, step: 0.001, pro: true, fmt: pct },
      { k: "vWeight", label: "Line weight", min: 0, max: 1, step: 0.001, pro: true, fmt: pct },
      { k: "vHeight", label: "Height", min: 0, max: 1, step: 0.001, pro: true, fmt: pct },
      { k: "theme", label: "Theme", keep: true, choices: THEMES, onChange: applyTheme },
      { k: "motion", label: "Motion", keep: true, choices: MOTIONS },
    ],
  },
  {
    title: "Palette", pro: true, note: "Applies to the colour themes.", swatch: true, rows: [
      { k: "palHue", label: "Hue", min: 0, max: 360, step: 1, keep: true, fmt: (v) => `${Math.round(v)}°` },
      { k: "palSpan", label: "Span", min: -360, max: 360, step: 1, keep: true, fmt: (v) => `${Math.round(v)}°` },
      { k: "palSat", label: "Saturation", min: 0, max: 1, step: 0.001, keep: true, fmt: pct },
      { k: "palLight", label: "Lightness", min: 0, max: 1, step: 0.001, keep: true, fmt: pct },
      { k: "palDrift", label: "Drift", min: 0, max: 1, step: 0.001, keep: true, fmt: orOff("still") },
      { k: "palSpread", label: "Spread", min: 0, max: 1, step: 0.001, keep: true, fmt: pct },
    ],
    actions: [
      ["Explore palette", () => explorePalette()],
      ["Spectrum", () => morphTo({ ...clone(S), ...paletteDefaults() }, 900)],
    ],
  },
  {
    title: "Time", rows: [
      { k: "fade", label: "Fade", min: 0.05, max: 12, log: true, keep: true, fmt: (v) => `${v < 1 ? v.toFixed(2) : v.toFixed(1)} s` },
      { k: "sleep", label: "Sleep timer", min: 0, max: 120, step: 5, keep: true, fmt: (v) => (v ? `${v} min` : "off"), onChange: () => { sleepStart = performance.now(); } },
    ],
  },
];

const settingSliders = [];
const settingChoices = [];

function clampEqToRange() {
  S.eq = S.eq.map((x) => clamp(x, -S.eqRange, S.eqRange));
  syncDisplay();
  renderEq();
}

const paletteDefaults = () => Object.fromEntries(Object.entries(DEFAULTS).filter(([k]) => k.startsWith("pal")));

/** Build the generated sections in front of the (static) preset section, then number them all. */
function buildSettings() {
  const body = $("#settingsBody");
  const presetSect = $("#presetSect");
  for (const sec of SECTIONS) {
    const el = document.createElement("div");
    el.className = sec.pro ? "sect pro" : "sect";
    el.innerHTML = `<h3><span class="roman"></span>${sec.title}</h3>${sec.note ? `<p class="note intro">${sec.note}</p>` : ""}${sec.swatch ? `<div class="swatch" id="paletteSwatch"></div>` : ""}`;
    for (const spec of sec.rows) {
      const changed = () => { spec.onChange?.(); sendSettings(!spec.keep); };
      if (spec.choices) {
        const row = choiceRow(spec.label, spec.choices, () => S[spec.k], (v) => { S[spec.k] = v; changed(); });
        settingChoices.push(row);
        if (spec.pro) row.el.classList.add("pro");
        el.appendChild(row.el);
      } else {
        spec.reset = () => animateTo(spec.k, DEFAULTS[spec.k], 500, !spec.keep);
        const row = sliderRow(spec, () => S[spec.k], (v) => { S[spec.k] = v; syncDisplay(); changed(); });
        settingSliders.push(row);
        if (spec.pro) row.el.classList.add("pro");
        el.appendChild(row.el);
      }
    }
    if (sec.actions) el.appendChild(actionLinks(sec.actions));
    body.insertBefore(el, presetSect);
  }
  numberSections();
}

/** Number the sections a mode shows: I, II, III… */
function numberSections() {
  [...$("#settingsBody").querySelectorAll(".sect")].filter((s) => getComputedStyle(s).display !== "none")
    .forEach((s, i) => { const r = s.querySelector(".roman"); if (r) r.textContent = `${ROMAN[i]}.`; });
}

// ------------------------------------------------------------------ mode

/** Simple shows noise, resonances and space; pro adds drums, rhythm, harmony and modulation. */
function applyMode() {
  const simple = S.mode === "simple";
  document.body.classList.toggle("simple", simple);
  $("#modeBtn").textContent = `mode: ${simple ? "simple" : "pro"}`;
  if (simple) {
    stopDrift();
    if (isOpen("drums") || isOpen("mods")) showPanel(null);
  }
  numberSections();
}
$("#modeBtn").addEventListener("click", () => {
  S.mode = S.mode === "simple" ? "pro" : "simple";
  applyMode();
  sendSettings(false);
});

function syncSettings() {
  for (const row of settingSliders) row.sync(D[row.spec.k] ?? S[row.spec.k]);
  for (const row of settingChoices) row.sync();
}

/** Per frame: move the live dots of modulated rows. */
function renderLiveRows() {
  for (const row of settingSliders) if (row.el.classList.contains("mod")) row.showLive(D[row.spec.k]);
}

function flagModulatedRows() {
  for (const row of settingSliders) row.el.classList.toggle("mod", isModulated(row.spec.k));
}

/** A strip of the current palette, live so that modulators on it are visible. */
function renderSwatch() {
  const L = live();
  const stops = Array.from({ length: 9 }, (_, k) => {
    const t = k / 8;
    const hue = (((L.palHue + L.palSpan * t) % 360) + 360) % 360;
    return `hsl(${hue.toFixed(0)},${Math.round(L.palSat * 100)}%,${Math.round(L.palLight * 100)}%) ${Math.round(t * 100)}%`;
  });
  $("#paletteSwatch").style.background = `linear-gradient(90deg, ${stops.join(",")})`;
}

// The canvas is drawn as ink on paper; dark themes invert it in CSS.
function applyTheme() {
  const theme = S.theme || "light";
  document.documentElement.dataset.theme = theme;
  $("#themeBtn").title = `Theme: ${THEMES.find(([v]) => v === theme)[1]} (click or T to change)`;
}

function cycleTheme() {
  const i = THEMES.findIndex(([v]) => v === (S.theme || "light"));
  S.theme = THEMES[(i + 1) % THEMES.length][0];
  syncSettings();
  applyTheme();
  sendSettings(false);
}
$("#themeBtn").addEventListener("click", cycleTheme);

// ------------------------------------------------------------------ presets

const presetName = $("#presetName");
function renderPresetName() {
  presetName.textContent = current || "Custom";
  presetName.classList.toggle("custom", !current);
}

async function stepPreset(dir) {
  stopDrift();
  applySnapshot(await bridge.invoke("step_preset", { dir }));
}
$("#prev").addEventListener("click", () => stepPreset(-1));
$("#next").addEventListener("click", () => stepPreset(1));
presetName.addEventListener("click", () => openSettings(true));

function renderPresetList() {
  const ul = $("#presetList");
  ul.innerHTML = "";
  for (const name of presets) {
    const li = document.createElement("li");
    if (name === current) li.className = "current";
    const load = document.createElement("button");
    load.className = "name";
    load.textContent = name;
    load.addEventListener("click", async () => {
      stopDrift();
      applySnapshot(await bridge.invoke("load_preset", { name }));
    });
    const del = document.createElement("button");
    del.className = "del";
    del.textContent = "×";
    del.title = "Delete";
    del.addEventListener("click", async () => applySnapshot(await bridge.invoke("delete_preset", { name })));
    li.append(load, del);
    ul.appendChild(li);
  }
}

function presetNote(text) {
  const el = $("#presetNote");
  el.textContent = text;
  setTimeout(() => { if (el.textContent === text) el.textContent = ""; }, 2600);
}

async function savePreset() {
  const input = $("#presetInput");
  const name = input.value.trim() || current || "";
  if (!name) { presetNote("A name is needed."); return; }
  stopDrift();
  applySnapshot(await bridge.invoke("save_preset", { name }));
  input.value = "";
  presetNote(`“${name}” saved.`);
}

$("#presetSave").addEventListener("click", savePreset);
$("#presetInput").addEventListener("keydown", (e) => { if (e.key === "Enter") savePreset(); e.stopPropagation(); });
$("#importText").addEventListener("keydown", (e) => e.stopPropagation());
$("#presetImportToggle").addEventListener("click", () => $("#importBox").classList.toggle("hidden"));
$("#presetExport").addEventListener("click", async () => {
  const json = await bridge.invoke("export_preset");
  try {
    await navigator.clipboard.writeText(json);
    presetNote("Preset copied to the clipboard.");
  } catch {
    $("#importBox").classList.remove("hidden");
    $("#importText").value = json;
    presetNote("Copy the text below.");
  }
});
$("#importDo").addEventListener("click", async () => {
  stopDrift();
  try {
    applySnapshot(await bridge.invoke("import_preset", { json: $("#importText").value }));
    $("#importBox").classList.add("hidden");
    $("#importText").value = "";
    presetNote("Preset imported.");
  } catch {
    presetNote("Invalid text.");
  }
});
$("#presetReset").addEventListener("click", async () => {
  stopDrift();
  applySnapshot(await bridge.invoke("reset_presets"));
  presetNote("Default presets restored.");
});

// ------------------------------------------------------------------ exploration

$("#explore").addEventListener("click", explore);
$("#drift").addEventListener("click", () => toggleDrift("drift"));
$("#vary").addEventListener("click", () => toggleDrift("vary"));
$("#undo").addEventListener("click", undo);
$("#exploreFilter").addEventListener("click", (e) => {
  e.stopPropagation();
  $("#exploreMenu").hidden = !$("#exploreMenu").hidden;
});
$("#exploreMenu").addEventListener("click", (e) => {
  e.stopPropagation();
  if (e.target.dataset.g !== undefined) toggleExploreGroup(e.target.dataset.g);
  if (e.target.dataset.arc) toggleArc(e.target.dataset.arc);
});
document.addEventListener("click", () => { $("#exploreMenu").hidden = true; });

// ------------------------------------------------------------------ side panels

// At most one panel is open at a time.
const panels = { settings: $("#settings"), mods: $("#modPanel"), res: $("#resPanel"), drums: $("#drumPanel") };
const isOpen = (name) => panels[name].classList.contains("open");

function showPanel(name) {
  for (const [key, el] of Object.entries(panels)) {
    el.classList.toggle("open", key === name);
    el.setAttribute("aria-hidden", String(key !== name));
  }
}
const togglePanel = (name) => showPanel(isOpen(name) ? null : name);

function openSettings(atPresets = false) {
  showPanel("settings");
  if (atPresets) setTimeout(() => $("#presetSect").scrollIntoView({ behavior: "smooth" }), 200);
}

$("#openSettings").addEventListener("click", () => togglePanel("settings"));
$("#openMods").addEventListener("click", () => togglePanel("mods"));
$("#openRes").addEventListener("click", () => togglePanel("res"));
$("#openDrums").addEventListener("click", () => togglePanel("drums"));
document.querySelectorAll("aside .close").forEach((b) => b.addEventListener("click", () => showPanel(null)));

// ------------------------------------------------------------------ modulators

const SHAPES = [
  ["sine", "Sine"], ["triangle", "Triangle"], ["square", "Square"], ["saw", "Saw"],
  null, ["smooth", "Random"], ["steps", "Steps"], ["perlin", "Perlin"], ["arch", "Arch"],
];
const RANDOM = new Set(["smooth", "steps", "perlin", "arch"]);
const STEPPED = new Set(["smooth", "steps"]);
const MOD_DEFAULTS = { dist: "uniform", walk: 1, jitter: 0, chance: 1, glide: 1, loopLen: 0, mutate: 0.25, polarity: "both", seed: 0, octaves: 3, rough: 0.5 };
const MAX_MODS = 8;

// Sliders of a modulator card; `when` limits a row to some shapes.
const MOD_SLIDERS = [
  { k: "rate", label: "Rate", min: 0.01, max: 8, log: true, fmt: (v) => (v < 1 ? `${(1 / v).toFixed(1)} s` : `${v.toFixed(2)} Hz`) },
  { k: "depth", label: "Depth", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "phase", label: "Phase", min: 0, max: 1, step: 0.001, fmt: (v) => `${Math.round(v * 360)}°`, when: (s) => !RANDOM.has(s) },
  { k: "octaves", label: "Octaves", min: 1, max: 6, step: 1, fmt: (v) => `${Math.round(v)}`, when: (s) => s === "perlin" },
  { k: "rough", label: "Roughness", min: 0, max: 1, step: 0.001, fmt: pct, when: (s) => s === "perlin" },
  { k: "walk", label: "Step", min: 0, max: 1, step: 0.001, fmt: (v) => (v > 0.995 ? "free" : pct(v)), when: (s) => STEPPED.has(s) },
  { k: "jitter", label: "Irregularity", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.005 ? "regular" : pct(v)), when: (s) => STEPPED.has(s) || s === "arch" },
  { k: "chance", label: "Chance", min: 0, max: 1, step: 0.001, fmt: pct, when: (s) => STEPPED.has(s) },
  { k: "glide", label: "Glide", min: 0, max: 1, step: 0.001, fmt: pct, when: (s) => s === "smooth" },
  { k: "loopLen", label: "Repeat", min: 0, max: 16, step: 1, fmt: (v) => (v < 2 ? "never" : `every ${Math.round(v)} steps`), when: (s) => STEPPED.has(s) },
  { k: "mutate", label: "Mutation", min: 0, max: 1, step: 0.001, fmt: pct, when: (s) => STEPPED.has(s) },
];
// Modulator fields another modulator can move.
const MOD_TARGET_KEYS = ["rate", "depth", "phase", "walk", "jitter", "chance", "glide", "mutate", "rough"];
const modLabel = (k) => MOD_SLIDERS.find((s) => s.k === k).label;

let modScopes = [];

function targetOptions(selected, self) {
  const groups = {};
  for (const [k, v] of Object.entries(TARGETS)) (groups[v[4]] ||= []).push([k, v[3]]);
  const bands = [["eq", "All bands"], ...BANDS.map((f, i) => [`eq${i}`, `Band ${ROMAN[i]} · ${f >= 1000 ? `${f / 1000} kHz` : `${Math.round(f)} Hz`}`])];
  const order = [["Sound", groups.Sound], ["Equaliser", [...bands, ...groups.Equaliser]], ["Filter", groups.Filter], ["Distortion", groups.Distortion], ["Space", groups.Space], ["Picture", groups.Picture], ["Palette", groups.Palette]];
  if (S.resonators.length) {
    order.splice(2, 0, ["Resonances", S.resonators.flatMap((r, j) => RES_TARGETS.map(({ k, label }) => [`res${r.id}.${k}`, `R${j + 1} · ${label}`]))]);
  }
  if (S.drums?.length) {
    order.push(["Drums", [
      ...S.drums.flatMap((d, j) => DRUM_TARGETS.map(({ k, label }) => [`drum${d.id}.${k}`, `D${j + 1} · ${label}`])),
      ...HALL_SLIDERS.map(({ k, label }) => [k, `Hall · ${label}`]),
    ]]);
  }
  const others = S.mods.map((m, j) => [m, j]).filter(([m]) => m !== self);
  if (others.length) {
    order.push(["Modulators", others.flatMap(([m, j]) => MOD_TARGET_KEYS.map((k) => [`mod${m.id}.${k}`, `M${j + 1} · ${modLabel(k)}`]))]);
  }
  return order.map(([group, items]) => `<optgroup label="${group}">${items.map(([k, l]) => `<option value="${k}"${k === selected ? " selected" : ""}>${l}</option>`).join("")}</optgroup>`).join("");
}

function addMod(shape) {
  if (S.mods.length >= MAX_MODS) {
    $("#modNote").textContent = `At most ${MAX_MODS} modulators.`;
    return;
  }
  const id = S.mods.reduce((a, m) => Math.max(a, m.id), 0) + 1;
  const random = RANDOM.has(shape);
  S.mods.push({ ...MOD_DEFAULTS, id, on: true, shape, target: random ? "eq" : "pan", rate: random ? 0.2 : 0.08, depth: 0.35, phase: 0 });
  modsChanged();
}
document.querySelectorAll("#modPanel [data-shape]").forEach((b) => b.addEventListener("click", () => addMod(b.dataset.shape)));

function modsChanged() {
  sendSettings();
  renderMods();
  refreshModFlags();
}

function renderMods() {
  const list = $("#modList");
  list.innerHTML = S.mods.length ? "" : `<p class="note">No modulators. An LFO moves a control in a regular cycle; a random one lets it wander.</p>`;
  modScopes = [];
  S.mods.forEach((m, i) => {
    for (const [k, v] of Object.entries(MOD_DEFAULTS)) m[k] ??= v;
    const el = card(`M${i + 1}`, m.on, `<canvas class="scope" width="128" height="44"></canvas><select>${targetOptions(m.target, m)}</select>`, {
      toggle: () => { m.on = !m.on; modsChanged(); },
      remove: () => { S.mods.splice(S.mods.indexOf(m), 1); modsChanged(); },
    });
    el.querySelector("select").addEventListener("change", (e) => { m.target = e.target.value; sendSettings(); refreshModFlags(); });

    const shapes = document.createElement("div");
    shapes.className = "shapes";
    shapes.innerHTML = SHAPES.map((s) => (s ? `<button data-s="${s[0]}" class="${s[0] === m.shape ? "on" : ""}">${s[1]}</button>` : `<span class="gap"></span>`)).join("");
    shapes.querySelectorAll("button").forEach((b) => b.addEventListener("click", () => { m.shape = b.dataset.s; sendSettings(); renderMods(); }));
    el.appendChild(shapes);

    if (STEPPED.has(m.shape)) el.appendChild(boundChoices(m, "dist", "Distribution", [["uniform", "Uniform"], ["center", "Centred"], ["edges", "Edges"]]));
    el.appendChild(boundChoices(m, "polarity", "Direction", [["both", "Both"], ["up", "Above"], ["down", "Below"]]));
    el.appendChild(numberChoices(m, "sync", "Tempo", SYNC_CHOICES, renderMods));
    for (const spec of MOD_SLIDERS) {
      if (spec.when && !spec.when(m.shape)) continue;
      if (spec.k === "rate" && m.sync > 0) continue;
      el.appendChild(boundSlider(m, spec, spec.k === "depth" ? refreshModFlags : undefined));
    }
    if (RANDOM.has(m.shape)) {
      const seed = document.createElement("span");
      seed.className = "note seed";
      seed.textContent = m.seed ? `seed ${m.seed}` : "free seed";
      const reseed = actionLinks([["Reshuffle", () => {
        m.seed = 1 + Math.floor(Math.random() * 99999);
        seed.textContent = `seed ${m.seed}`;
        sendSettings();
      }]]);
      reseed.appendChild(seed);
      el.appendChild(reseed);
    }
    list.appendChild(el);
    modScopes.push({ index: i, ctx: el.querySelector(".scope").getContext("2d"), hist: new Float32Array(64) });
  });
}

/** Per frame: each card's scope scrolls the modulator's recent output. */
function drawScopes() {
  const w = 128, h = 44;
  for (const s of modScopes) {
    const v = meter.mods?.[s.index] ?? 0;
    s.hist.copyWithin(0, 1);
    s.hist[63] = v;
    const g = s.ctx;
    g.clearRect(0, 0, w, h);
    g.strokeStyle = "#dcdcdc";
    g.lineWidth = 1;
    g.beginPath(); g.moveTo(0, h / 2); g.lineTo(w, h / 2); g.stroke();
    g.strokeStyle = "#000";
    g.lineWidth = 1.5;
    g.beginPath();
    for (let k = 0; k < 64; k++) {
      const x = (k / 63) * (w - 8), y = h / 2 - s.hist[k] * (h / 2 - 4);
      k ? g.lineTo(x, y) : g.moveTo(x, y);
    }
    g.stroke();
    g.fillStyle = "#000";
    g.beginPath(); g.arc(w - 8, h / 2 - v * (h / 2 - 4), 3, 0, 7); g.fill();
  }
}

function refreshModFlags() {
  flagModulatedRows();
  syncDisplay();
  renderKnobs();
  renderEq();
}

// ------------------------------------------------------------------ resonators

const MAX_RES = 4;
const RES_SLIDERS = [
  { k: "mix", label: "Mix", min: 0, max: 1, step: 0.001, fmt: orOff("off") },
  { k: "root", label: "Pitch", min: 27.5, max: 880, log: true, fmt: (v) => `${noteName(v)} · ${Math.round(v)}` },
  { k: "feedback", label: "Sustain", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "bright", label: "Brightness", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "detune", label: "Detune", min: 0, max: 1, step: 0.001, fmt: pct },
];
const CHORD_CHOICES = [["unison", "Unison"], ["octave", "Octave"], ["fifth", "Fifth"], ["major", "Major"], ["minor", "Minor"], ["sus", "Sus"], ["seventh", "7th"], ["cluster", "Cluster"], ["shepard", "Shepard"]];
// Shepard tone: how fast the endless climb (or fall) goes.
const RISE = {
  k: "rise", label: "Rise", min: -1, max: 1, step: 0.001,
  fmt: (v) => (Math.abs(v) < 0.01 ? "still" : `${v > 0 ? "↑" : "↓"} ${octaveTime(6 * Math.pow(40, 1 - Math.abs(v)))}`),
};
const RES_TARGETS = [...RES_SLIDERS, { k: "rise", label: "Shepard rise" }];
function octaveTime(s) { return s < 90 ? `${Math.round(s)} s/oct` : `${(s / 60).toFixed(1)} min/oct`; }
const SCALE_CHOICES = [["free", "Free"], ["chromatic", "Chromatic"], ["pentatonic", "Pentatonic"], ["major", "Major"], ["minor", "Minor"]];

function addResonator() {
  if (S.resonators.length >= MAX_RES) {
    $("#resNote").textContent = `At most ${MAX_RES} resonators.`;
    return;
  }
  const id = S.resonators.reduce((a, r) => Math.max(a, r.id), 0) + 1;
  const root = 110 * [1, 1.5, 2, 3][S.resonators.length];
  S.resonators.push({ id, on: true, mix: 0.7, root, feedback: 0.7, bright: 0.5, detune: 0.15, chord: "fifth", scale: "free" });
  renderResonators();
  renderMods(); // their target lists name the resonators
  sendSettings();
}
$("#addRes").addEventListener("click", addResonator);

function renderResonators() {
  const list = $("#resList");
  list.innerHTML = S.resonators.length ? "" : `<p class="note">No resonators: you hear the pure noise.</p>`;
  S.resonators.forEach((r, j) => {
    const el = card(`R${j + 1}`, r.on, `<span class="res-note">${noteName(r.root)}</span>`, {
      toggle: () => { r.on = !r.on; sendSettings(); renderResonators(); },
      remove: () => { S.resonators.splice(S.resonators.indexOf(r), 1); sendSettings(); renderResonators(); renderMods(); },
    });
    const note = el.querySelector(".res-note");
    for (const spec of RES_SLIDERS) {
      const row = boundSlider(r, spec, spec.k === "root" ? (v) => { note.textContent = noteName(v); } : undefined);
      if (!["mix", "root"].includes(spec.k)) row.classList.add("pro");
      el.appendChild(row);
    }
    const chord = choiceRow("Chord", CHORD_CHOICES, () => r.chord, (v) => { r.chord = v; r.rise ??= 0.55; sendSettings(); renderResonators(); });
    chord.sync();
    el.appendChild(chord.el);
    if (r.chord === "shepard") el.appendChild(boundSlider(r, RISE));
    else { const sc = boundChoices(r, "scale", "Scale", SCALE_CHOICES); sc.classList.add("pro"); el.appendChild(sc); }
    list.appendChild(el);
  });
}

// ------------------------------------------------------------------ tempo and drums

const SYNC_CHOICES = [["0", "Free"], ["0.25", "1/16"], ["0.5", "1/8"], ["1", "1/4"], ["2", "1/2"], ["4", "1 bar"], ["8", "2 bars"], ["16", "4 bars"]];
const EVERY_CHOICES = [["0", "By hand"], ["0.5", "½ beat"], ["1", "1 beat"], ["2", "2 beats"], ["4", "1 bar"], ["8", "2 bars"]];
const MAX_DRUMS = 4;
// Mirrors the engine's defaults (drum.rs): deep, long and in a big hall.
const DRUM_DEFAULTS = {
  on: true, pitch: 40, bend: 0.2, bendTime: 0.05, decay: 3.6, tone: 0.3, damping: 0.35, hardness: 0.4, strike: 0.5,
  slap: 0.45, body: 0.5, bass: 0.5, drive: 0.45, level: 0.8, pan: 0, ensemble: 6, loose: 0.35, spread: 0.75, send: 0.75,
  every: 0, pattern: "hand", steps: [], stepBeats: 0.25, rissetBars: 16, rissetDir: 1,
};
const PATTERN_CHOICES = [
  ["hand", "By hand"], ["pulse", "Pulse"], ["heartbeat", "Heartbeat"], ["gallop", "Gallop"], ["tresillo", "Tresillo"],
  ["march", "March"], ["ostinato", "Ostinato"], ["random", "Random"], ["risset", "Risset"],
];
// Risset rhythm: how many bars the tempo takes to double (or halve). Fewer bars, faster rush.
const RISSET_SPEED = { k: "rissetBars", label: "Speed", min: 2, max: 64, log: true, invert: true, fmt: (v) => `${Math.round(v)} bars` };

function setPattern(d, name) {
  d.pattern = name;
  if (name === "random") d.steps = randomSteps();
  else if (STEP_PATTERNS[name]) d.steps = STEP_PATTERNS[name].slice();
  else d.steps = [];
  if (name === "pulse" && !d.every) d.every = 2;
  if (name === "risset") { d.rissetBars ||= 16; d.rissetDir ||= 1; }
  sendSettings();
  renderDrums();
}

/** The steps of a pattern as a row of cells: a dot's size is its strength; click to switch it. */
function stepStrip(d) {
  const el = document.createElement("div");
  el.className = "row steps";
  el.innerHTML = `<label>Steps</label><div class="cells">${d.steps.map((v, i) => `<button data-i="${i}" class="${i % 4 === 0 ? "beat" : ""}" title="Step ${i + 1}"><span style="transform:scale(${v ? 0.45 + 0.55 * v : 0.18})" class="${v ? "on" : ""}"></span></button>`).join("")}</div>`;
  el.querySelectorAll("button").forEach((b) => b.addEventListener("click", () => {
    const i = +b.dataset.i;
    d.steps[i] = d.steps[i] ? 0 : 0.8;
    if (d.pattern !== "random") d.pattern = "custom";
    sendSettings();
    renderDrums();
  }));
  return el;
}
const PITCH_MIN = 20, PITCH_MAX = 160;
const secs = (v) => (v < 1 ? `${Math.round(v * 1000)} ms` : `${v.toFixed(1)} s`);
const DRUM_SLIDERS = [
  { k: "tone", label: "Tone", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.2 ? "thud" : v > 0.8 ? "note" : pct(v)) },
  { k: "decay", label: "Decay", min: 0.2, max: 12, log: true, fmt: secs },
  { k: "bass", label: "Bass", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.005 ? "flat" : `+${(v * 15).toFixed(1)} dB`) },
  { k: "bend", label: "Pitch drop", min: 0, max: 1, step: 0.001, fmt: orOff("none") },
  { k: "bendTime", label: "Drop time", min: 0.005, max: 1, log: true, fmt: secs },
  { k: "hardness", label: "Mallet", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.25 ? "soft felt" : v > 0.75 ? "hard stick" : pct(v)) },
  { k: "strike", label: "Strike", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.15 ? "centre" : v > 0.85 ? "rim" : pct(v)) },
  { k: "damping", label: "Damping", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "slap", label: "Slap", min: 0, max: 1, step: 0.001, fmt: orOff("none") },
  { k: "body", label: "Body", min: 0, max: 1, step: 0.001, fmt: orOff("none") },
  { k: "drive", label: "Drive", min: 0, max: 1, step: 0.001, fmt: orOff("clean") },
  { k: "ensemble", label: "Players", min: 1, max: 8, step: 1, fmt: (v) => `${Math.round(v)}` },
  { k: "loose", label: "Looseness", min: 0, max: 1, step: 0.001, fmt: orOff("tight") },
  { k: "spread", label: "Spread", min: 0, max: 1, step: 0.001, fmt: orOff("centre") },
  { k: "pan", label: "Pan", min: -1, max: 1, step: 0.001, fmt: panName },
  { k: "send", label: "Hall", min: 0, max: 1, step: 0.001, fmt: orOff("dry") },
  { k: "level", label: "Level", min: 0, max: 1, step: 0.001, fmt: orOff("off") },
];
const DRUM_TARGETS = [{ k: "pitch", label: "Pitch" }, ...DRUM_SLIDERS, { k: "rissetBars", label: "Risset speed" }];
const HALL_SLIDERS = [
  { k: "drumHallMix", label: "Mix", min: 0, max: 1, step: 0.001, fmt: orOff("off") },
  { k: "drumHallSize", label: "Size", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "drumHallDecay", label: "Decay", min: 0.3, max: 15, log: true, fmt: secs },
  { k: "drumHallDamp", label: "Damping", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "drumHallPredelay", label: "Pre-delay", min: 0, max: 190, step: 1, fmt: (v) => `${Math.round(v)} ms` },
];
const TEMPO = { k: "bpm", label: "Tempo", min: 40, max: 200, step: 1, fmt: (v) => `${Math.round(v)} BPM` };

function panName(v) {
  if (Math.abs(v) < 0.02) return "centre";
  return `${Math.round(Math.abs(v) * 100)} ${v < 0 ? "L" : "R"}`;
}

function strike(d) { bridge.invoke("hit_drum", { id: d.id }); }
function strikeAll() { (S.drums || []).filter((d) => d.on).forEach(strike); }
$("#hitAll").addEventListener("click", strikeAll);

function addDrum() {
  S.drums ||= [];
  if (S.drums.length >= MAX_DRUMS) {
    $("#drumNote").textContent = `At most ${MAX_DRUMS} drums.`;
    return;
  }
  const id = S.drums.reduce((a, d) => Math.max(a, d.id), 0) + 1;
  // Each new drum sits a little higher and to the side, so a group fills the stage.
  const n = S.drums.length;
  S.drums.push({ ...DRUM_DEFAULTS, id, pitch: DRUM_DEFAULTS.pitch * [1, 1.5, 1.25, 2][n], pan: [0, -0.45, 0.45, 0][n] });
  sendSettings();
  renderDrums();
  renderMods(); // their target lists name the drums
}
$("#addDrum").addEventListener("click", addDrum);

/** The tempo and hall rows: plain settings of S. */
function buildDrumSettings() {
  const tempo = sliderRow(TEMPO, () => S.bpm, (v) => { S.bpm = v; sendSettings(); });
  $("#tempoRow").appendChild(tempo.el);
  const rows = [tempo, ...HALL_SLIDERS.map((spec) => {
    const row = sliderRow(spec, () => S[spec.k], (v) => { S[spec.k] = v; sendSettings(); });
    $("#hallRows").appendChild(row.el);
    return row;
  })];
  return () => rows.forEach((r) => r.sync());
}
const syncDrumSettings = buildDrumSettings();

function renderDrums() {
  syncDrumSettings();
  const list = $("#drumList");
  const drums = S.drums || [];
  list.innerHTML = drums.length ? "" : `<p class="note">No drums yet.</p>`;
  drums.forEach((d, j) => {
    for (const [k, v] of Object.entries(DRUM_DEFAULTS)) d[k] ??= v;
    const el = card(`D${j + 1}`, d.on, `<button class="link strike">Strike</button><span class="res-note"></span>`, {
      toggle: () => { d.on = !d.on; sendSettings(); renderDrums(); },
      remove: () => { S.drums.splice(S.drums.indexOf(d), 1); sendSettings(); renderDrums(); renderMods(); },
    });
    el.classList.add("drum-card");
    el.querySelector(".strike").addEventListener("click", () => strike(d));

    const pitchWrap = document.createElement("div");
    pitchWrap.className = "drum-pitch";
    pitchWrap.innerHTML = `<div class="knob"></div><div class="caption"></div>`;
    const caption = pitchWrap.querySelector(".caption");
    const toT = (hz) => Math.log(hz / PITCH_MIN) / Math.log(PITCH_MAX / PITCH_MIN);
    const fromT = (t) => PITCH_MIN * Math.pow(PITCH_MAX / PITCH_MIN, t);
    const show = () => {
      renderPitch(toT(d.pitch), toT(d.pitch), false);
      caption.textContent = `${Math.round(d.pitch)} Hz · ${noteName(d.pitch)}`;
    };
    const renderPitch = makeKnob(pitchWrap.querySelector(".knob"), {
      ends: ["low", "high"],
      get: () => toT(d.pitch),
      set: (t) => { d.pitch = fromT(t); show(); sendSettings(); },
      reset: () => { d.pitch = DRUM_DEFAULTS.pitch; show(); sendSettings(); },
    });
    show();
    el.appendChild(pitchWrap);

    // Drums made before patterns existed: a pulse if they kept time, else by hand.
    if (!d.pattern) d.pattern = d.every > 0 ? "pulse" : "hand";
    const named = PATTERN_CHOICES.some(([v]) => v === d.pattern) ? d.pattern : "";
    const pat = choiceRow("Pattern", PATTERN_CHOICES, () => named, (v) => setPattern(d, v));
    pat.sync();
    el.appendChild(pat.el);
    if (d.pattern === "pulse") el.appendChild(numberChoices(d, "every", "Every", EVERY_CHOICES.slice(1)));
    if (d.pattern === "risset") {
      el.appendChild(boundSlider(d, RISSET_SPEED));
      el.appendChild(numberChoices(d, "rissetDir", "Direction", [["1", "Ever faster"], ["-1", "Ever slower"]]));
    }
    if (d.steps?.length) {
      el.appendChild(stepStrip(d));
      el.appendChild(actionLinks([
        ["New rhythm", () => { d.steps = randomSteps(); d.pattern = "random"; sendSettings(); renderDrums(); }],
        ["Vary rhythm", () => { d.steps = mutateSteps(d.steps); if (d.pattern !== "random") d.pattern = "custom"; sendSettings(); renderDrums(); }],
      ]));
    }
    for (const spec of DRUM_SLIDERS) el.appendChild(boundSlider(d, spec));
    list.appendChild(el);
  });
}

// ------------------------------------------------------------------ harmony

const HARMONY_CHOICES = [
  ["off", "Still"], ["dune", "Dune"], ["2049", "2049"], ["lament", "Lament"],
  ["phrygian", "Phrygian"], ["mediant", "Mediant"], ["drone", "Drone"], ["random", "Random"],
];
const CHORD_BEATS = [["4", "1 bar"], ["8", "2 bars"], ["16", "4 bars"], ["32", "8 bars"]];
const GLIDE_SPREAD = { k: "glideSpread", label: "Glide spread", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.01 ? "always the same" : pct(v)) };
const PORTAMENTO = { k: "portamento", label: "Glide", min: 0, max: 8, step: 0.05, fmt: (v) => (v < 0.05 ? "none" : `${v.toFixed(1)} s`) };
const QUALITY = { minor: "m", major: "", fifth: "5", sus: "sus", seventh: "7", cluster: "cl", octave: "8", unison: "", shepard: "" };
// Dark keys read better in flats: Bb, not A#.
const FLATS = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
const pitchClass = (f) => FLATS[(((Math.round(12 * Math.log2(f / 440)) + 57) % 12) + 12) % 12];

/** The progression as chord names, from the first resonance's root. */
function progressionText() {
  const root = S.resonators[0]?.root ?? 110;
  return (S.progression || []).map((st) => pitchClass(root * Math.pow(2, st.shift / 12)) + (QUALITY[st.chord] ?? "")).join("  →  ");
}

function renderHarmony() {
  const box = $("#harmonyRows");
  box.innerHTML = "";
  const named = HARMONY_CHOICES.some(([v]) => v === S.harmony) ? S.harmony : "";
  const prog = choiceRow("Progression", HARMONY_CHOICES, () => named, (v) => { setProgression(S, v); sendSettings(); renderHarmony(); });
  prog.sync();
  box.appendChild(prog.el);
  if (!S.progression?.length) return;
  const line = document.createElement("p");
  line.className = "chords";
  line.textContent = progressionText();
  box.appendChild(line);
  box.appendChild(numberChoices(S, "chordBeats", "Each chord", CHORD_BEATS));
  box.appendChild(boundSlider(S, PORTAMENTO));
  box.appendChild(boundSlider(S, GLIDE_SPREAD));
  const tempo = sliderRow(TEMPO, () => S.bpm, (v) => { S.bpm = v; sendSettings(); syncDrumSettings(); });
  tempo.sync();
  box.appendChild(tempo.el);
  box.appendChild(actionLinks([
    ["New progression", () => { setProgression(S, "random"); sendSettings(); renderHarmony(); }],
    ["Vary progression", () => { S.progression = mutateProgression(S.progression); if (S.harmony !== "random") S.harmony = "custom"; sendSettings(); renderHarmony(); }],
  ]));
}

// ------------------------------------------------------------------ displayed values

/** Snap displayed values to the set ones for every key no modulator moves. */
function syncDisplay(all = false) {
  const keys = new Set([...Object.keys(TARGETS), ...settingSliders.map((row) => row.spec.k)]);
  for (const k of keys) if (all || D[k] === undefined || !isModulated(k)) D[k] = S[k];
  for (let i = 0; i < 10; i++) if (all || !isModulated(`eq${i}`)) D.eq[i] = S.eq[i];
}

/** Per frame: ease the displayed values toward the modulated ones. Returns false when nothing moves. */
function easeDisplay(dt) {
  const L = meter.live;
  if (!L || !S.mods.some((m) => m.on && m.depth > 0)) return false;
  const k = 1 - Math.exp(-dt / 0.07);
  for (const key of Object.keys(TARGETS)) if (isModulated(key)) D[key] = lerp(D[key], L[key], k);
  for (let i = 0; i < 10; i++) if (isModulated(`eq${i}`)) D.eq[i] = lerp(D.eq[i], L.eq[i], k);
  return true;
}

/** Redraw every control from S. Lists (presets, cards) are rebuilt unless `skipLists`. */
function refreshAll(skipLists = false) {
  renderKnobs();
  renderPlay();
  renderEq();
  renderPresetName();
  syncSettings();
  applyTheme();
  applyMode();
  renderExploreMenu();
  if (!skipLists) {
    renderPresetList();
    renderMods();
    renderResonators();
    renderDrums();
    renderHarmony();
  }
  flagModulatedRows();
}

function refreshDriftDisplay(updateLists) {
  if (updateLists) {
    renderResonators();
    renderMods();
  }
  if (document.hidden) return;
  syncDisplay();
  renderKnobs();
  renderPlay();
  renderEq();
  if (isOpen("settings")) syncSettings();
  flagModulatedRows();
}

// ------------------------------------------------------------------ keyboard

document.addEventListener("keydown", (e) => {
  if (!S) return;
  const t = e.target;
  if ((t.tagName === "INPUT" && t.type !== "range") || t.tagName === "SELECT") return;
  const onSlider = t.type === "range"; // arrows belong to the focused slider
  const plain = !e.metaKey;
  if (e.code === "Space" && t.id !== "drift") { e.preventDefault(); togglePlay(); }
  else if (e.key === "ArrowLeft" && !onSlider) { e.preventDefault(); stepPreset(-1); }
  else if (e.key === "ArrowRight" && !onSlider) { e.preventDefault(); stepPreset(1); }
  else if (e.key === "ArrowUp") { e.preventDefault(); setVolume(S.volume + 0.04); }
  else if (e.key === "ArrowDown") { e.preventDefault(); setVolume(S.volume - 0.04); }
  else if (e.key === "Escape") showPanel(null);
  else if (e.key === "m" && plain) togglePanel("mods");
  else if (e.key === "n" && plain) togglePanel("res");
  else if (e.key === "d" && plain) togglePanel("drums");
  else if (e.key === "h" && plain) strikeAll();
  else if (e.key === "r" && plain) explore();
  else if (e.key === "v" && plain) toggleDrift("vary");
  else if (e.key === "t" && plain) cycleTheme();
  else if (e.key === "z" && e.metaKey) { e.preventDefault(); undo(); }
  else if (e.key === "," && e.metaKey) { e.preventDefault(); openSettings(); }
});

// ------------------------------------------------------------------ frame loop & boot

// Nothing is drawn or polled while the window is hidden; Drift keeps its own timer.
let lastFrame = performance.now();
let frameId = 0;
let frameTimer = 0;
let lastInput = 0;
// Silent and untouched, the resting thread barely moves: ten frames a second is plenty.
const IDLE_MS = 100;
const idle = (now) => !S.playing && Venv < 0.001 && !drift && !isOpen("mods") && now - lastInput > 1500;
for (const ev of ["pointerdown", "pointermove", "keydown", "wheel"]) {
  window.addEventListener(ev, () => {
    lastInput = performance.now();
    if (frameTimer) { stopFrames(); startFrames(); }
  }, { passive: true });
}
let lastMeter = 0, meterBusy = false;

async function pollMeter() {
  meterBusy = true;
  try { meter = await bridge.invoke("get_meter"); } catch {}
  meterBusy = false;
}

function frame(now) {
  frameId = 0;
  frameTimer = 0;
  const fps = MOTION_FPS[S.motion] ?? 30;
  const busy = now - lastInput < 1500 || drift || isOpen("mods");
  if (idle(now)) frameTimer = setTimeout(() => frame(performance.now()), IDLE_MS);
  else if (fps < 60 && !busy) frameTimer = setTimeout(() => frame(performance.now()), 1000 / fps);
  else frameId = requestAnimationFrame(frame);
  if (!meterBusy && now - lastMeter >= 40) {
    lastMeter = now;
    pollMeter();
  }
  const dt = Math.min(1, (now - lastFrame) / 1000);
  lastFrame = now;
  if (easeDisplay(dt)) { renderKnobs(); renderEq(); renderLiveRows(); }
  if (isOpen("settings")) renderSwatch();
  if (isOpen("mods")) drawScopes();
  drawWave(dt);
}

function startFrames() {
  if (frameId || frameTimer || document.hidden) return;
  lastFrame = performance.now();
  frameId = requestAnimationFrame(frame);
}

function stopFrames() {
  cancelAnimationFrame(frameId);
  clearTimeout(frameTimer);
  frameId = 0;
  frameTimer = 0;
}

(async function boot() {
  buildSettings();
  resizeCanvas();
  window.addEventListener("resize", resizeCanvas);
  applySnapshot(await bridge.invoke("get_state"));
  bridge.listen("state", applySnapshot);
  bridge.listen("transport", setPlaying);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) { stopFrames(); return; }
    if (drift) refreshDriftDisplay(true);
    startFrames();
  });
  startFrames();
})();
