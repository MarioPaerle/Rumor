// Rumor — the interface: state, controls, panels, modulators and resonators.
// exploration.js (Esplora / Varia / Indietro) and waveform.js (the picture) are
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

/** Call `step(eased progress)` once per frame for `ms`; stop early if it returns false. */
function tween(ms, ease, step) {
  const t0 = performance.now();
  const tick = () => {
    const k = clamp((performance.now() - t0) / ms, 0, 1);
    if (step(ease(k)) === false) return;
    if (k < 1) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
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
const colourName = (v) => (v < 0.01 ? "bianco" : v > 0.99 ? "rosa" : `${Math.round(v * 100)}% rosa`);
const strandCount = (v) => Math.round(12 + v * v * 168);
const NOTE = ["Do", "Do♯", "Re", "Re♯", "Mi", "Fa", "Fa♯", "Sol", "Sol♯", "La", "La♯", "Si"];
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
  volume: [0, 1, false, "Volume", "Suono"],
  color: [0, 1, false, "Colore", "Suono"],
  pan: [-1, 1, false, "Panning", "Suono"],
  width: [0, 1, false, "Ampiezza stereo", "Suono"],
  reverbMix: [0, 1, false, "Riverbero", "Spazio"],
  reverbSize: [0, 1, false, "Stanza", "Spazio"],
  reverbDamp: [0, 1, false, "Smorzamento", "Spazio"],
  reverbWidth: [0, 1, false, "Ampiezza coda", "Spazio"],
  reverbPredelay: [0, 200, false, "Pre-ritardo", "Spazio"],
  breathDepth: [0, 1, false, "Respiro", "Spazio"],
  breathRate: [0.02, 0.5, true, "Periodo respiro", "Spazio"],
  filterFreq: [30, 18000, true, "Frequenza filtro", "Filtro"],
  filterRes: [0, 1, false, "Risonanza filtro", "Filtro"],
  distDrive: [0, 1, false, "Spinta", "Distorsione"],
  distTone: [500, 20000, true, "Tono distorsione", "Distorsione"],
  distMix: [0, 1, false, "Miscela distorsione", "Distorsione"],
  eqQ: [0.3, 4, true, "Fattore Q", "Equalizzatore"],
  lowCut: [20, 1000, true, "Taglio basso", "Equalizzatore"],
  highCut: [1000, 20000, true, "Taglio alto", "Equalizzatore"],
  palHue: [0, 360, false, "Tinta", "Palette"],
  palSpan: [-360, 360, false, "Arco", "Palette"],
  palSat: [0, 1, false, "Saturazione", "Palette"],
  palLight: [0, 1, false, "Luminosità", "Palette"],
  palDrift: [0, 1, false, "Deriva", "Palette"],
  palSpread: [0, 1, false, "Divergenza", "Palette"],
  vStrands: [0, 1, false, "Fili", "Visione"],
  vGrain: [0, 1, false, "Granularità", "Visione"],
  vSpeed: [0, 1, false, "Vibrazione", "Visione"],
  vTwist: [0, 1, false, "Torsione", "Visione"],
  vTrail: [0, 1, false, "Persistenza", "Visione"],
  vWeight: [0, 1, false, "Tratto", "Visione"],
  vHeight: [0, 1, false, "Altezza", "Visione"],
};

let S = null; // the settings as the user set them
let presets = [];
let current = null; // name of the loaded preset, null once edited
let meter = { level: 0, breath: 1, env: 0, mods: [], live: null };
const D = { eq: new Array(10).fill(0) }; // displayed values: eased toward the modulated ones

let sendQueued = false;
/** Send S to the engine, at most once per frame. `custom` marks the sound as edited. */
function sendSettings(custom = true) {
  if (custom && current !== null) {
    current = null;
    bridge.invoke("mark_custom");
    renderPresetName();
    renderPresetList();
  }
  if (sendQueued) return;
  sendQueued = true;
  requestAnimationFrame(() => {
    sendQueued = false;
    bridge.invoke("set_settings", { settings: S });
  });
}

function applySnapshot(snap) {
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
const isColourTheme = () => (S.theme || "").startsWith("colori");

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
  ends: ["bianco", "rosa"],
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
  $("#volCaption").textContent = D.volume < 0.005 ? "muto" : Math.round(D.volume * 100);
}

// ------------------------------------------------------------------ transport & sleep timer

const playBtn = $("#play");
playBtn.addEventListener("click", togglePlay);

function togglePlay() {
  S.playing = !S.playing;
  if (S.playing) sleepStart = performance.now();
  renderPlay();
  sendSettings(false);
}

function renderPlay() {
  playBtn.classList.toggle("on", S.playing);
  $("#playCaption").textContent = S.playing ? (D.color < 0.5 ? "rumore bianco" : "rumore rosa") : "silenzio";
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
      <button class="link toggle ${on ? "on" : "off"}">${on ? "Attivo" : "Sospeso"}</button>
      <button class="del" title="Elimina">×</button>
    </div>`;
  el.querySelector(".toggle").addEventListener("click", toggle);
  el.querySelector(".del").addEventListener("click", remove);
  return el;
}

// ------------------------------------------------------------------ settings panel

const THEMES = [["bianco", "Bianco"], ["nero", "Nero"], ["colori", "Colori"], ["colori-nero", "Colori su nero"]];

// Rows marked `keep` change the picture or the timing, not the sound: they don't make a preset "edited".
const SECTIONS = [
  {
    title: "Rumore", rows: [
      { k: "color", label: "Colore", min: 0, max: 1, step: 0.001, fmt: colourName, onChange: () => renderKnobs() },
      { k: "width", label: "Ampiezza stereo", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.01 ? "mono" : pct(v)) },
    ],
  },
  {
    title: "Equalizzatore", rows: [
      { k: "eqQ", label: "Fattore Q", min: 0.3, max: 4, log: true, fmt: (v) => v.toFixed(2) },
      { k: "eqRange", label: "Escursione", min: 6, max: 24, step: 1, fmt: (v) => `± ${v} dB`, onChange: clampEqToRange },
      { k: "lowCut", label: "Taglio basso", min: 20, max: 1000, log: true, fmt: (v) => (v < 21 ? "aperto" : hz(v)) },
      { k: "highCut", label: "Taglio alto", min: 1000, max: 20000, log: true, fmt: (v) => (v > 19800 ? "aperto" : hz(v)) },
    ],
    actions: [
      ["Azzera bande", () => S.eq.forEach((_, i) => glideEq(i, 0, 700))],
      ["Inclina", () => S.eq.forEach((_, i) => glideEq(i, clamp(Math.round((4.5 - i) * 1.4 * 10) / 10, -S.eqRange, S.eqRange), 700))],
      ["Inverti", () => S.eq.forEach((v, i) => glideEq(i, -v, 700))],
    ],
  },
  {
    title: "Filtro", rows: [
      { k: "filterMode", label: "Tipo", choices: [["off", "Spento"], ["lp", "Passa-basso"], ["bp", "Passa-banda"], ["hp", "Passa-alto"]] },
      { k: "filterFreq", label: "Frequenza", min: 30, max: 18000, log: true, fmt: hz },
      { k: "filterRes", label: "Risonanza", min: 0, max: 1, step: 0.001, fmt: pct },
    ],
  },
  {
    title: "Distorsione", rows: [
      { k: "distMode", label: "Tipo", choices: [["off", "Spenta"], ["soft", "Morbida"], ["hard", "Dura"], ["fold", "Piega"], ["crush", "Bit"]] },
      { k: "distDrive", label: "Spinta", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "distTone", label: "Tono", min: 500, max: 20000, log: true, fmt: (v) => (v > 19500 ? "aperto" : hz(v)) },
      { k: "distMix", label: "Miscela", min: 0, max: 1, step: 0.001, fmt: pct },
    ],
  },
  {
    title: "Spazio", rows: [
      { k: "pan", label: "Panning", min: -1, max: 1, step: 0.001, fmt: (v) => (Math.abs(v) < 0.01 ? "centro" : `${v < 0 ? "S" : "D"} ${Math.round(Math.abs(v) * 100)}`) },
      { k: "reverbMix", label: "Riverbero", min: 0, max: 1, step: 0.001, fmt: orOff("secco") },
      { k: "reverbSize", label: "Stanza", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "reverbDamp", label: "Smorzamento", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "reverbWidth", label: "Ampiezza coda", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "reverbPredelay", label: "Pre-ritardo", min: 0, max: 200, step: 1, fmt: (v) => `${Math.round(v)} ms` },
    ],
  },
  {
    title: "Respiro", rows: [
      { k: "breathDepth", label: "Profondità", min: 0, max: 1, step: 0.001, fmt: orOff("fermo") },
      { k: "breathRate", label: "Periodo", min: 0.02, max: 0.5, log: true, invert: true, fmt: (v) => `${(1 / v).toFixed(1)} s` },
    ],
  },
  {
    title: "Visione", rows: [
      { k: "vStrands", label: "Fili", min: 0, max: 1, step: 0.001, fmt: (v) => `${strandCount(v)}` },
      { k: "vGrain", label: "Granularità", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "vSpeed", label: "Vibrazione", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "vTwist", label: "Torsione", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "vTrail", label: "Persistenza", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "vWeight", label: "Tratto", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "vHeight", label: "Altezza", min: 0, max: 1, step: 0.001, fmt: pct },
      { k: "theme", label: "Tema", keep: true, choices: THEMES, onChange: applyTheme },
    ],
  },
  {
    title: "Palette", note: "Vale per i temi a colori.", swatch: true, rows: [
      { k: "palHue", label: "Tinta", min: 0, max: 360, step: 1, keep: true, fmt: (v) => `${Math.round(v)}°` },
      { k: "palSpan", label: "Arco", min: -360, max: 360, step: 1, keep: true, fmt: (v) => `${Math.round(v)}°` },
      { k: "palSat", label: "Saturazione", min: 0, max: 1, step: 0.001, keep: true, fmt: pct },
      { k: "palLight", label: "Luminosità", min: 0, max: 1, step: 0.001, keep: true, fmt: pct },
      { k: "palDrift", label: "Deriva", min: 0, max: 1, step: 0.001, keep: true, fmt: orOff("ferma") },
      { k: "palSpread", label: "Divergenza", min: 0, max: 1, step: 0.001, keep: true, fmt: pct },
    ],
    actions: [
      ["Esplora palette", () => explorePalette()],
      ["Spettro", () => morphTo({ ...clone(S), ...paletteDefaults() }, 900)],
    ],
  },
  {
    title: "Tempo", rows: [
      { k: "fade", label: "Dissolvenza", min: 0.05, max: 12, log: true, keep: true, fmt: (v) => `${v < 1 ? v.toFixed(2) : v.toFixed(1)} s` },
      { k: "sleep", label: "Timer di sonno", min: 0, max: 120, step: 5, keep: true, fmt: (v) => (v ? `${v} min` : "spento"), onChange: () => { sleepStart = performance.now(); } },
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
    el.className = "sect";
    el.innerHTML = `<h3><span class="roman"></span>${sec.title}</h3>${sec.note ? `<p class="note intro">${sec.note}</p>` : ""}${sec.swatch ? `<div class="swatch" id="paletteSwatch"></div>` : ""}`;
    for (const spec of sec.rows) {
      const changed = () => { spec.onChange?.(); sendSettings(!spec.keep); };
      if (spec.choices) {
        const row = choiceRow(spec.label, spec.choices, () => S[spec.k], (v) => { S[spec.k] = v; changed(); });
        settingChoices.push(row);
        el.appendChild(row.el);
      } else {
        spec.reset = () => animateTo(spec.k, DEFAULTS[spec.k], 500, !spec.keep);
        const row = sliderRow(spec, () => S[spec.k], (v) => { S[spec.k] = v; syncDisplay(); changed(); });
        settingSliders.push(row);
        el.appendChild(row.el);
      }
    }
    if (sec.actions) el.appendChild(actionLinks(sec.actions));
    body.insertBefore(el, presetSect);
  }
  body.querySelectorAll(".sect .roman").forEach((el, i) => { el.textContent = `${ROMAN[i]}.`; });
}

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
  const theme = S.theme || "bianco";
  document.documentElement.dataset.theme = theme;
  $("#themeBtn").title = `Tema: ${THEMES.find(([v]) => v === theme)[1]} (clic o T per cambiare)`;
}

function cycleTheme() {
  const i = THEMES.findIndex(([v]) => v === (S.theme || "bianco"));
  S.theme = THEMES[(i + 1) % THEMES.length][0];
  syncSettings();
  applyTheme();
  sendSettings(false);
}
$("#themeBtn").addEventListener("click", cycleTheme);

// ------------------------------------------------------------------ presets

const presetName = $("#presetName");
function renderPresetName() {
  presetName.textContent = current || "Personale";
  presetName.classList.toggle("custom", !current);
}

async function stepPreset(dir) {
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
    load.addEventListener("click", async () => applySnapshot(await bridge.invoke("load_preset", { name })));
    const del = document.createElement("button");
    del.className = "del";
    del.textContent = "×";
    del.title = "Elimina";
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
  if (!name) { presetNote("Serve un nome."); return; }
  applySnapshot(await bridge.invoke("save_preset", { name }));
  input.value = "";
  presetNote(`«${name}» salvato.`);
}

$("#presetSave").addEventListener("click", savePreset);
$("#presetInput").addEventListener("keydown", (e) => { if (e.key === "Enter") savePreset(); e.stopPropagation(); });
$("#importText").addEventListener("keydown", (e) => e.stopPropagation());
$("#presetImportToggle").addEventListener("click", () => $("#importBox").classList.toggle("hidden"));
$("#presetExport").addEventListener("click", async () => {
  const json = await bridge.invoke("export_preset");
  try {
    await navigator.clipboard.writeText(json);
    presetNote("Preset copiato negli appunti.");
  } catch {
    $("#importBox").classList.remove("hidden");
    $("#importText").value = json;
    presetNote("Copia il testo qui sotto.");
  }
});
$("#importDo").addEventListener("click", async () => {
  try {
    applySnapshot(await bridge.invoke("import_preset", { json: $("#importText").value }));
    $("#importBox").classList.add("hidden");
    $("#importText").value = "";
    presetNote("Preset importato.");
  } catch {
    presetNote("Testo non valido.");
  }
});
$("#presetReset").addEventListener("click", async () => {
  applySnapshot(await bridge.invoke("reset_presets"));
  presetNote("Preset originali ripristinati.");
});

// ------------------------------------------------------------------ exploration

$("#explore").addEventListener("click", explore);
$("#vary").addEventListener("click", vary);
$("#undo").addEventListener("click", undo);

// ------------------------------------------------------------------ side panels

// At most one panel is open at a time.
const panels = { settings: $("#settings"), mods: $("#modPanel"), res: $("#resPanel") };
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
document.querySelectorAll("aside .close").forEach((b) => b.addEventListener("click", () => showPanel(null)));

// ------------------------------------------------------------------ modulators

const SHAPES = [
  ["sine", "Sinusoide"], ["triangle", "Triangolo"], ["square", "Quadra"], ["saw", "Rampa"],
  null, ["smooth", "Casuale"], ["steps", "Gradini"], ["perlin", "Perlin"],
];
const RANDOM = new Set(["smooth", "steps", "perlin"]);
const STEPPED = new Set(["smooth", "steps"]);
const MOD_DEFAULTS = { dist: "uniform", walk: 1, jitter: 0, chance: 1, glide: 1, loopLen: 0, mutate: 0.25, polarity: "both", seed: 0, octaves: 3, rough: 0.5 };
const MAX_MODS = 8;

// Sliders of a modulator card; `when` limits a row to some shapes.
const MOD_SLIDERS = [
  { k: "rate", label: "Velocità", min: 0.01, max: 8, log: true, fmt: (v) => (v < 1 ? `${(1 / v).toFixed(1)} s` : `${v.toFixed(2)} Hz`) },
  { k: "depth", label: "Profondità", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "phase", label: "Fase", min: 0, max: 1, step: 0.001, fmt: (v) => `${Math.round(v * 360)}°`, when: (s) => !RANDOM.has(s) },
  { k: "octaves", label: "Ottave", min: 1, max: 6, step: 1, fmt: (v) => `${Math.round(v)}`, when: (s) => s === "perlin" },
  { k: "rough", label: "Rugosità", min: 0, max: 1, step: 0.001, fmt: pct, when: (s) => s === "perlin" },
  { k: "walk", label: "Passo", min: 0, max: 1, step: 0.001, fmt: (v) => (v > 0.995 ? "libero" : pct(v)), when: (s) => STEPPED.has(s) },
  { k: "jitter", label: "Irregolarità", min: 0, max: 1, step: 0.001, fmt: (v) => (v < 0.005 ? "regolare" : pct(v)), when: (s) => STEPPED.has(s) },
  { k: "chance", label: "Probabilità", min: 0, max: 1, step: 0.001, fmt: pct, when: (s) => STEPPED.has(s) },
  { k: "glide", label: "Scivolata", min: 0, max: 1, step: 0.001, fmt: pct, when: (s) => s === "smooth" },
  { k: "loopLen", label: "Ricorrenza", min: 0, max: 16, step: 1, fmt: (v) => (v < 2 ? "mai" : `ogni ${Math.round(v)} passi`), when: (s) => STEPPED.has(s) },
  { k: "mutate", label: "Mutazione", min: 0, max: 1, step: 0.001, fmt: pct, when: (s) => STEPPED.has(s) },
];
// Modulator fields another modulator can move.
const MOD_TARGET_KEYS = ["rate", "depth", "phase", "walk", "jitter", "chance", "glide", "mutate", "rough"];
const modLabel = (k) => MOD_SLIDERS.find((s) => s.k === k).label;

let modScopes = [];

function targetOptions(selected, self) {
  const groups = {};
  for (const [k, v] of Object.entries(TARGETS)) (groups[v[4]] ||= []).push([k, v[3]]);
  const bands = [["eq", "Tutte le bande"], ...BANDS.map((f, i) => [`eq${i}`, `Banda ${ROMAN[i]} · ${f >= 1000 ? `${f / 1000} kHz` : `${Math.round(f)} Hz`}`])];
  const order = [["Suono", groups.Suono], ["Equalizzatore", [...bands, ...groups.Equalizzatore]], ["Filtro", groups.Filtro], ["Distorsione", groups.Distorsione], ["Spazio", groups.Spazio], ["Visione", groups.Visione], ["Palette", groups.Palette]];
  if (S.resonators.length) {
    order.splice(2, 0, ["Risonanze", S.resonators.flatMap((r, j) => RES_SLIDERS.map(({ k, label }) => [`res${r.id}.${k}`, `R${j + 1} · ${label}`]))]);
  }
  const others = S.mods.map((m, j) => [m, j]).filter(([m]) => m !== self);
  if (others.length) {
    order.push(["Modulatori", others.flatMap(([m, j]) => MOD_TARGET_KEYS.map((k) => [`mod${m.id}.${k}`, `M${j + 1} · ${modLabel(k)}`]))]);
  }
  return order.map(([group, items]) => `<optgroup label="${group}">${items.map(([k, l]) => `<option value="${k}"${k === selected ? " selected" : ""}>${l}</option>`).join("")}</optgroup>`).join("");
}

function addMod(shape) {
  if (S.mods.length >= MAX_MODS) {
    $("#modNote").textContent = `Al massimo ${MAX_MODS} modulatori.`;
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
  list.innerHTML = S.mods.length ? "" : `<p class="note">Nessun modulatore. Un LFO muove un controllo in un ciclo regolare; uno casuale lo fa vagare.</p>`;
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

    if (STEPPED.has(m.shape)) el.appendChild(boundChoices(m, "dist", "Distribuzione", [["uniform", "Uniforme"], ["center", "Centrata"], ["edges", "Estremi"]]));
    el.appendChild(boundChoices(m, "polarity", "Direzione", [["both", "Entrambe"], ["up", "Sopra"], ["down", "Sotto"]]));
    for (const spec of MOD_SLIDERS) {
      if (spec.when && !spec.when(m.shape)) continue;
      el.appendChild(boundSlider(m, spec, spec.k === "depth" ? refreshModFlags : undefined));
    }
    if (RANDOM.has(m.shape)) {
      const seed = document.createElement("span");
      seed.className = "note seed";
      seed.textContent = m.seed ? `seme ${m.seed}` : "seme libero";
      const reseed = actionLinks([["Rimescola", () => {
        m.seed = 1 + Math.floor(Math.random() * 99999);
        seed.textContent = `seme ${m.seed}`;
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
  { k: "mix", label: "Miscela", min: 0, max: 1, step: 0.001, fmt: orOff("spenta") },
  { k: "root", label: "Tono", min: 27.5, max: 880, log: true, fmt: (v) => `${noteName(v)} · ${Math.round(v)}` },
  { k: "feedback", label: "Sostegno", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "bright", label: "Brillanza", min: 0, max: 1, step: 0.001, fmt: pct },
  { k: "detune", label: "Disaccordo", min: 0, max: 1, step: 0.001, fmt: pct },
];
const CHORD_CHOICES = [["unisono", "Unisono"], ["ottava", "Ottava"], ["quinta", "Quinta"], ["maggiore", "Maggiore"], ["minore", "Minore"], ["sospeso", "Sospeso"], ["settima", "Settima"], ["cluster", "Cluster"]];
const SCALE_CHOICES = [["libera", "Libera"], ["cromatica", "Cromatica"], ["pentatonica", "Pentatonica"], ["maggiore", "Maggiore"], ["minore", "Minore"]];

function addResonator() {
  if (S.resonators.length >= MAX_RES) {
    $("#resNote").textContent = `Al massimo ${MAX_RES} risonatori.`;
    return;
  }
  const id = S.resonators.reduce((a, r) => Math.max(a, r.id), 0) + 1;
  const root = 110 * [1, 1.5, 2, 3][S.resonators.length];
  S.resonators.push({ id, on: true, mix: 0.7, root, feedback: 0.7, bright: 0.5, detune: 0.15, chord: "quinta", scale: "libera" });
  renderResonators();
  renderMods(); // their target lists name the resonators
  sendSettings();
}
$("#addRes").addEventListener("click", addResonator);

function renderResonators() {
  const list = $("#resList");
  list.innerHTML = S.resonators.length ? "" : `<p class="note">Nessun risonatore: si sente il rumore puro.</p>`;
  S.resonators.forEach((r, j) => {
    const el = card(`R${j + 1}`, r.on, `<span class="res-note">${noteName(r.root)}</span>`, {
      toggle: () => { r.on = !r.on; sendSettings(); renderResonators(); },
      remove: () => { S.resonators.splice(S.resonators.indexOf(r), 1); sendSettings(); renderResonators(); renderMods(); },
    });
    const note = el.querySelector(".res-note");
    for (const spec of RES_SLIDERS) {
      el.appendChild(boundSlider(r, spec, spec.k === "root" ? (v) => { note.textContent = noteName(v); } : undefined));
    }
    el.appendChild(boundChoices(r, "chord", "Accordo", CHORD_CHOICES));
    el.appendChild(boundChoices(r, "scale", "Scala", SCALE_CHOICES));
    list.appendChild(el);
  });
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
  if (!L) return false;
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
  if (!skipLists) {
    renderPresetList();
    renderMods();
    renderResonators();
  }
  flagModulatedRows();
}

// ------------------------------------------------------------------ keyboard

document.addEventListener("keydown", (e) => {
  if (!S) return;
  const t = e.target;
  if ((t.tagName === "INPUT" && t.type !== "range") || t.tagName === "SELECT") return;
  const onSlider = t.type === "range"; // arrows belong to the focused slider
  const plain = !e.metaKey;
  if (e.code === "Space") { e.preventDefault(); togglePlay(); }
  else if (e.key === "ArrowLeft" && !onSlider) { e.preventDefault(); stepPreset(-1); }
  else if (e.key === "ArrowRight" && !onSlider) { e.preventDefault(); stepPreset(1); }
  else if (e.key === "ArrowUp") { e.preventDefault(); setVolume(S.volume + 0.04); }
  else if (e.key === "ArrowDown") { e.preventDefault(); setVolume(S.volume - 0.04); }
  else if (e.key === "Escape") showPanel(null);
  else if (e.key === "m" && plain) togglePanel("mods");
  else if (e.key === "n" && plain) togglePanel("res");
  else if (e.key === "r" && plain) explore();
  else if (e.key === "v" && plain) vary();
  else if (e.key === "t" && plain) cycleTheme();
  else if (e.key === "z" && e.metaKey) { e.preventDefault(); undo(); }
  else if (e.key === "," && e.metaKey) { e.preventDefault(); openSettings(); }
});

// ------------------------------------------------------------------ frame loop & boot

let lastFrame = performance.now();
function frame(now) {
  requestAnimationFrame(frame);
  const dt = Math.min(0.05, (now - lastFrame) / 1000);
  lastFrame = now;
  if (easeDisplay(dt)) { renderKnobs(); renderEq(); renderLiveRows(); }
  if (isOpen("settings")) renderSwatch();
  if (isOpen("mods")) drawScopes();
  drawWave(dt);
}

(async function boot() {
  buildSettings();
  resizeCanvas();
  window.addEventListener("resize", resizeCanvas);
  applySnapshot(await bridge.invoke("get_state"));
  bridge.listen("state", applySnapshot);
  setInterval(async () => {
    try { meter = await bridge.invoke("get_meter"); } catch {}
  }, 40);
  requestAnimationFrame(frame);
})();
