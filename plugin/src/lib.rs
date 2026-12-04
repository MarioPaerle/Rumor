//! Rumor as a plugin: white and pink noise tuned into notes by resonances, played
//! from a keyboard (or left droning), with an equaliser, drive and a room. No drums,
//! patterns or harmony, and no chord types: each voice is one note. Every control is
//! a host parameter, so the host's automation stands in for the app's modulators.

use nih_plug::prelude::*;
use nih_plug_egui::{create_egui_editor, egui, EguiState};
use std::sync::Arc;

// The same signal processing as the app, so the plugin sounds the same.
#[path = "../../src-tauri/src/dsp.rs"]
#[allow(dead_code)]
mod dsp;
use dsp::{shape_soft, smooth_coef, soft_clip, Agc, Biquad, Coefs, CombVoice, Reverb, Source, EQ_FREQS};

/// Combs per channel of a voice: one note, a pair detuned apart for width.
const COMBS: usize = 2;
/// Samples between control updates (coefficients, targets).
const CONTROL: usize = 32;
/// Notes the MIDI input remembers, for legato back to a held note.
const HELD: usize = 16;
/// Voices in poly mode: each one its own tuned resonance.
const POLY: usize = 8;
/// Q of the equaliser's bands, as in the app's default.
const EQ_Q: f32 = 1.1;

// ------------------------------------------------------------------ parameters

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
enum NoteMode {
    /// A drone at the Pitch control; notes are ignored.
    Off,
    /// One voice: notes move it, legato with a slide.
    Mono,
    /// Up to eight voices, each its own resonance.
    Poly,
}

fn unit(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn hz(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(formatters::v2s_f32_hz_then_khz(0))
        .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

fn seconds(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(Arc::new(|v| if v < 1.0 { format!("{:.0} ms", v * 1000.0) } else { format!("{v:.1} s") }))
}

fn band(i: usize) -> FloatParam {
    let f = EQ_FREQS[i];
    let name = if f >= 1000.0 { format!("EQ {} kHz", f / 1000.0) } else { format!("EQ {} Hz", f.round()) };
    FloatParam::new(&name, 0.0, FloatRange::Linear { min: -12.0, max: 12.0 })
        .with_unit(" dB")
        .with_step_size(0.1)
}

// Each parameter's id is the single character whose code is its position, so its
// VST3 id (nih-plug hashes ids as h * 31 + byte) equals its index: Carla 2.5 uses a
// parameter's index as its VST3 id. Keep the order: it is the ids.
#[derive(Params)]
struct RumorParams {
    #[persist = "editor-state"]
    editor_state: Arc<EguiState>,

    #[id = "\u{0}"] // volume
    volume: FloatParam,
    #[id = "\u{1}"] // colour
    colour: FloatParam,
    #[id = "\u{2}"] // width
    width: FloatParam,

    #[id = "\u{3}"]
    eq0: FloatParam,
    #[id = "\u{4}"]
    eq1: FloatParam,
    #[id = "\u{5}"]
    eq2: FloatParam,
    #[id = "\u{6}"]
    eq3: FloatParam,
    #[id = "\u{7}"]
    eq4: FloatParam,
    #[id = "\u{8}"]
    eq5: FloatParam,
    #[id = "\u{9}"]
    eq6: FloatParam,
    #[id = "\u{a}"]
    eq7: FloatParam,
    #[id = "\u{b}"]
    eq8: FloatParam,
    #[id = "\u{c}"]
    eq9: FloatParam,
    #[id = "\u{d}"] // low cut
    low_cut: FloatParam,
    #[id = "\u{e}"] // high cut
    high_cut: FloatParam,

    #[id = "\u{f}"] // resonance amount
    res_mix: FloatParam,
    #[id = "\u{10}"] // resonance pitch (the drone's note)
    res_pitch: FloatParam,
    #[id = "\u{11}"] // resonance sustain
    sustain: FloatParam,
    #[id = "\u{12}"] // brightness
    bright: FloatParam,
    #[id = "\u{13}"] // detune
    detune: FloatParam,

    #[id = "\u{14}"] // notes: off, mono, poly
    notes: EnumParam<NoteMode>,
    #[id = "\u{15}"] // slide on/off
    slide: BoolParam,
    #[id = "\u{16}"] // slide time
    slide_time: FloatParam,

    #[id = "\u{17}"] // attack
    attack: FloatParam,
    #[id = "\u{18}"] // hold
    hold: FloatParam,
    #[id = "\u{19}"] // decay
    decay: FloatParam,
    #[id = "\u{1a}"] // envelope sustain
    env_sustain: FloatParam,
    #[id = "\u{1b}"] // release
    release: FloatParam,

    #[id = "\u{1c}"] // reverb
    reverb_mix: FloatParam,
    #[id = "\u{1d}"] // room size
    reverb_size: FloatParam,
    #[id = "\u{1e}"] // drive
    drive: FloatParam,
}

impl Default for RumorParams {
    fn default() -> Self {
        Self {
            editor_state: EguiState::from_size(WIDTH as u32, HEIGHT as u32),
            volume: FloatParam::new(
                "Volume",
                util::db_to_gain(-6.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-60.0),
                    max: util::db_to_gain(6.0),
                    factor: FloatRange::gain_skew_factor(-60.0, 6.0),
                },
            )
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            colour: unit("Colour", 1.0),
            width: unit("Width", 0.85),
            eq0: band(0),
            eq1: band(1),
            eq2: band(2),
            eq3: band(3),
            eq4: band(4),
            eq5: band(5),
            eq6: band(6),
            eq7: band(7),
            eq8: band(8),
            eq9: band(9),
            low_cut: hz("Low cut", 20.0, 20.0, 1000.0),
            high_cut: hz("High cut", 20000.0, 500.0, 20000.0),
            res_mix: unit("Resonance", 0.7),
            res_pitch: hz("Pitch", 110.0, 27.5, 880.0),
            sustain: unit("Ring", 0.7),
            bright: unit("Brightness", 0.5),
            detune: unit("Detune", 0.15),
            // Silent until a note arrives; Off makes it a drone at Pitch.
            notes: EnumParam::new("Notes", NoteMode::Poly),
            slide: BoolParam::new("Slide", false),
            slide_time: seconds("Slide time", 0.2, 0.005, 3.0),
            attack: seconds("Attack", 0.05, 0.001, 10.0),
            hold: seconds("Hold", 0.001, 0.001, 10.0),
            decay: seconds("Decay", 0.4, 0.001, 10.0),
            env_sustain: unit("Sustain", 0.8),
            release: seconds("Release", 1.5, 0.005, 20.0),
            reverb_mix: unit("Reverb", 0.25),
            reverb_size: unit("Room", 0.7),
            drive: unit("Drive", 0.0),
        }
    }
}

impl RumorParams {
    fn eq_params(&self) -> [&FloatParam; 10] {
        [&self.eq0, &self.eq1, &self.eq2, &self.eq3, &self.eq4, &self.eq5, &self.eq6, &self.eq7, &self.eq8, &self.eq9]
    }
}

// ------------------------------------------------------------------ engine

/// A one-pole glide toward a target, per sample.
#[derive(Clone, Copy)]
struct Glide {
    v: f32,
    k: f32,
}

impl Glide {
    fn new(v: f32, sr: f32, tau: f32) -> Self {
        Glide { v, k: smooth_coef(sr, tau) }
    }
    #[inline]
    fn next(&mut self, target: f32) -> f32 {
        self.v = target + (self.v - target) * self.k;
        self.v
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Idle,
    Attack,
    Hold,
    Decay,
    Release,
}

/// Per-sample envelope steps, worked out once per control stretch.
struct EnvRates {
    attack: f32,
    hold: u32,
    decay: f32,
    sustain: f32,
    release: f32,
}

/// One voice: a tuned resonance, its pitch and slide, and its envelope.
struct Voice {
    note: u8,
    /// Pitch in MIDI semitones, gliding toward `target`.
    pitch: f32,
    target: f32,
    velocity: f32,
    env: f32,
    stage: Stage,
    held_for: u32,
    /// Order of the last start, to steal the oldest voice.
    started: u64,
    combs: [[CombVoice; COMBS]; 2],
    agc: Agc,
}

impl Voice {
    fn new(sr: f32, slot: usize) -> Self {
        Voice {
            note: 0,
            pitch: 45.0,
            target: 45.0,
            velocity: 1.0,
            env: 0.0,
            stage: Stage::Idle,
            held_for: 0,
            started: 0,
            combs: std::array::from_fn(|c| std::array::from_fn(|v| CombVoice::new(sr, ((slot * 2 + c) * COMBS + v) * 17))),
            agc: Agc::new(sr, 0.5),
        }
    }

    fn sounding(&self) -> bool {
        self.stage != Stage::Idle
    }

    fn start(&mut self) {
        self.stage = Stage::Attack;
        self.held_for = 0;
    }

    /// Step the envelope by one sample: attack, hold at the top, decay to sustain, release.
    #[inline]
    fn envelope(&mut self, e: &EnvRates) -> f32 {
        match self.stage {
            Stage::Idle => self.env = 0.0,
            Stage::Attack => {
                self.env += e.attack;
                if self.env >= 1.0 {
                    self.env = 1.0;
                    self.stage = Stage::Hold;
                }
            }
            Stage::Hold => {
                self.held_for += 1;
                if self.held_for >= e.hold {
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => self.env = e.sustain + (self.env - e.sustain) * e.decay,
            Stage::Release => {
                self.env *= e.release;
                if self.env < 1e-4 {
                    self.env = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.env
    }
}

/// Control values for one stretch of `CONTROL` samples, read once from the parameters.
struct Control {
    volume: f32,
    colour: f32,
    width: f32,
    res: f32,
    drive: f32,
    pre: f32,
    reverb: f32,
    size: f32,
    env: EnvRates,
    /// With notes, the plain noise follows the loudest voice too.
    gated: bool,
}

struct Engine {
    sr: f32,
    src: [Source; 2],
    eq: [[Biquad; 10]; 2],
    eq_set: [f32; 10],
    eq_on: [bool; 10],
    hp: [Biquad; 2],
    lp: [Biquad; 2],
    cuts: (f32, f32),
    voices: Vec<Voice>,
    res_g: f32,
    res_b: f32,
    /// Level shared by the sounding voices, so a chord is not louder than a note.
    poly_norm: Glide,
    /// Starts so far, and the pitch of the last note (where a slide sets out from).
    starts: u64,
    last_pitch: f32,
    drive_agc: Agc,
    reverb: Reverb,
    volume: Glide,
    colour: Glide,
    width: Glide,
    res: Glide,
    drive: Glide,
    pre: Glide,
    reverb_mix: Glide,
    noise_gate: Glide,
    held: [u8; HELD],
    n_held: usize,
}

impl Engine {
    fn new(sr: f32) -> Self {
        Engine {
            sr,
            src: [Source::new(0x9E37_79B9_7F4A_7C15), Source::new(0xD1B5_4A32_D192_ED03)],
            eq: [[Biquad::default(); 10]; 2],
            eq_set: [f32::NAN; 10],
            eq_on: [false; 10],
            hp: [Biquad::default(); 2],
            lp: [Biquad::default(); 2],
            cuts: (f32::NAN, f32::NAN),
            voices: (0..POLY).map(|i| Voice::new(sr, i)).collect(),
            res_g: 0.99,
            res_b: 0.5,
            poly_norm: Glide::new(1.0, sr, 0.05),
            starts: 0,
            last_pitch: 45.0,
            drive_agc: Agc::new(sr, 0.4),
            reverb: Reverb::new(sr),
            volume: Glide::new(0.0, sr, 0.04),
            colour: Glide::new(1.0, sr, 0.15),
            width: Glide::new(0.85, sr, 0.04),
            res: Glide::new(0.0, sr, 0.12),
            drive: Glide::new(0.0, sr, 0.08),
            pre: Glide::new(1.0, sr, 0.05),
            reverb_mix: Glide::new(0.0, sr, 0.1),
            noise_gate: Glide::new(0.0, sr, 0.005),
            held: [0; HELD],
            n_held: 0,
        }
    }

    fn note_on(&mut self, p: &RumorParams, note: u8, velocity: f32) {
        let legato = self.n_held > 0;
        self.forget(note);
        if self.n_held == HELD {
            self.held.copy_within(1.., 0);
            self.n_held -= 1;
        }
        self.held[self.n_held] = note;
        self.n_held += 1;
        let slide = p.slide.value();
        let pitch = note as f32;
        match p.notes.value() {
            NoteMode::Off => {}
            NoteMode::Mono => {
                let v = &mut self.voices[0];
                v.note = note;
                v.target = pitch;
                v.velocity = 0.4 + 0.6 * velocity;
                if !slide {
                    v.pitch = pitch;
                }
                // Legato: playing over a held note slides on without restarting the envelope.
                if !(legato && slide && v.sounding()) {
                    v.start();
                }
            }
            NoteMode::Poly => {
                // The same note again, else a free voice, else the oldest.
                let i = self
                    .voices
                    .iter()
                    .position(|v| v.sounding() && v.note == note)
                    .or_else(|| self.voices.iter().position(|v| !v.sounding()))
                    .unwrap_or_else(|| (0..POLY).min_by_key(|&i| self.voices[i].started).unwrap_or(0));
                self.starts += 1;
                let from = self.last_pitch;
                let v = &mut self.voices[i];
                if !v.sounding() {
                    v.combs.iter_mut().flatten().for_each(CombVoice::clear);
                    v.env = 0.0;
                }
                v.note = note;
                v.target = pitch;
                v.pitch = if slide { from } else { pitch };
                v.velocity = 0.4 + 0.6 * velocity;
                v.started = self.starts;
                v.start();
            }
        }
        self.last_pitch = pitch;
    }

    fn note_off(&mut self, p: &RumorParams, note: u8) {
        self.forget(note);
        match p.notes.value() {
            NoteMode::Off => {}
            NoteMode::Mono => {
                let v = &mut self.voices[0];
                if self.n_held > 0 {
                    // Back to the last note still held: legato.
                    let back = self.held[self.n_held - 1];
                    v.note = back;
                    v.target = back as f32;
                    if !p.slide.value() {
                        v.pitch = v.target;
                    }
                } else if v.note == note {
                    v.stage = Stage::Release;
                }
            }
            NoteMode::Poly => {
                for v in self.voices.iter_mut().filter(|v| v.note == note && v.sounding()) {
                    v.stage = Stage::Release;
                }
            }
        }
    }

    fn forget(&mut self, note: u8) {
        if let Some(i) = self.held[..self.n_held].iter().position(|n| *n == note) {
            self.held.copy_within(i + 1..self.n_held, i);
            self.n_held -= 1;
        }
    }

    /// Read the parameters, retune what changed, and return this stretch's targets.
    fn control(&mut self, p: &RumorParams) -> Control {
        let sr = self.sr;
        // Equaliser: only bands away from 0 dB run at all.
        for (i, param) in p.eq_params().iter().enumerate() {
            let db = param.value();
            if db != self.eq_set[i] {
                self.eq_set[i] = db;
                let c = Coefs::peaking(sr, EQ_FREQS[i], EQ_Q, db);
                self.eq[0][i].c = c;
                self.eq[1][i].c = c;
                self.eq_on[i] = db.abs() > 0.01;
            }
        }
        let cuts = (p.low_cut.value(), p.high_cut.value());
        if cuts != self.cuts {
            self.cuts = cuts;
            let hp = Coefs::highpass(sr, cuts.0.clamp(10.0, 2000.0));
            let lp = if cuts.1 >= 19_900.0 { Coefs::identity() } else { Coefs::lowpass(sr, cuts.1.max(200.0)) };
            for c in 0..2 {
                self.hp[c].c = hp;
                self.lp[c].c = lp;
            }
        }

        // Voices. With notes off, voice 0 is a drone at the Pitch control.
        let mode = p.notes.value();
        if mode == NoteMode::Off {
            let v = &mut self.voices[0];
            v.target = 69.0 + 12.0 * (p.res_pitch.value() / 440.0).log2();
            v.pitch = v.target;
            v.velocity = 1.0;
            v.stage = Stage::Decay;
            v.env = 1.0;
        }
        if mode != NoteMode::Poly {
            self.voices[1..].iter_mut().for_each(|v| v.stage = Stage::Idle);
        }
        let slide = if p.slide.value() { p.slide_time.value() } else { 0.0 };
        let step = if slide > 0.0 { 1.0 - (-(CONTROL as f32) / (slide * sr)).exp() } else { 1.0 };
        let det = p.detune.value();
        let glide = 1.0 - (-1.0 / (0.004 * sr)).exp();
        for v in self.voices.iter_mut().filter(|v| v.sounding()) {
            v.pitch += (v.target - v.pitch) * step;
            let root = 440.0 * ((v.pitch - 69.0) / 12.0).exp2();
            for (c, combs) in v.combs.iter_mut().enumerate() {
                let side = if c == 0 { 4.0 } else { -4.0 };
                for (k, comb) in combs.iter_mut().enumerate() {
                    let spread = if k == 0 { -1.0 } else { 1.0 };
                    let f = root * (det * (14.0 * spread + side) / 1200.0).exp2();
                    comb.retarget(sr / f.clamp(14.0, sr * 0.25), glide);
                }
            }
        }
        self.res_g = 1.0 - 10f32.powf(-1.0 - 2.6 * p.sustain.value());
        self.res_b = 0.08 + 0.92 * p.bright.value().powf(1.5);

        let fall = |s: f32| (-6.907_755 / (s.max(0.001) * sr)).exp();
        let env = if mode == NoteMode::Off {
            EnvRates { attack: 1.0, hold: 0, decay: 1.0, sustain: 1.0, release: 1.0 }
        } else {
            EnvRates {
                attack: 1.0 / (p.attack.value() * sr),
                hold: (p.hold.value() * sr) as u32,
                decay: fall(p.decay.value()),
                sustain: p.env_sustain.value(),
                release: fall(p.release.value()),
            }
        };
        let drive = p.drive.value();

        Control {
            volume: p.volume.value() * 1.6,
            colour: p.colour.value(),
            width: p.width.value(),
            res: p.res_mix.value(),
            drive,
            pre: 1.0 + drive * drive * 30.0,
            reverb: p.reverb_mix.value(),
            size: p.reverb_size.value(),
            env,
            gated: mode != NoteMode::Off,
        }
    }

    fn render(&mut self, p: &RumorParams, left: &mut [f32], right: &mut [f32]) {
        for (ls, rs) in left.chunks_mut(CONTROL).zip(right.chunks_mut(CONTROL)) {
            let c = self.control(p);
            for (l_out, r_out) in ls.iter_mut().zip(rs.iter_mut()) {
                (*l_out, *r_out) = self.sample(&c);
            }
        }
    }

    #[inline]
    fn sample(&mut self, c: &Control) -> (f32, f32) {
        let col = self.colour.next(c.colour);
        let mut l = self.src[0].next(col);
        let mut r = self.src[1].next(col);

        // Stereo width via mid/side, compensated so loudness stays put.
        let w = self.width.next(c.width);
        let (m, s) = ((l + r) * 0.5, (l - r) * 0.5);
        let comp = (2.0 / (1.0 + w * w)).sqrt();
        l = (m + s * w) * comp;
        r = (m - s * w) * comp;

        for i in 0..10 {
            if self.eq_on[i] {
                l = self.eq[0][i].process(l);
                r = self.eq[1][i].process(r);
            }
        }
        l = self.hp[0].process(l);
        r = self.hp[1].process(r);
        if !(self.lp[0].is_bypass() && self.lp[1].is_bypass()) {
            l = self.lp[0].process(l);
            r = self.lp[1].process(r);
        }

        // Voices: each a resonance under its own envelope; idle voices cost nothing.
        let mix = self.res.next(c.res);
        let (mut wl, mut wr, mut loudest, mut sum) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let (g_loop, bright, e_in) = (self.res_g, self.res_b, l * l + r * r);
        for v in self.voices.iter_mut().filter(|v| v.sounding()) {
            let env = v.envelope(&c.env) * v.velocity;
            loudest = loudest.max(env);
            sum += env;
            if mix <= 0.0005 {
                continue;
            }
            let (mut vl, mut vr) = (0.0, 0.0);
            for k in 0..COMBS {
                vl += v.combs[0][k].process(l, g_loop, bright);
                vr += v.combs[1][k].process(r, g_loop, bright);
            }
            let g = v.agc.track(e_in, vl * vl + vr * vr).min(8.0) * env;
            wl += vl * g;
            wr += vr * g;
        }
        // Many voices share the level: about as loud as one, a little fuller.
        let norm = self.poly_norm.next(1.0 / sum.max(1.0).sqrt());
        let dry = if c.gated { self.noise_gate.next(loudest) } else { 1.0 };
        l = l * dry * (1.0 - mix) + wl * norm * mix;
        r = r * dry * (1.0 - mix) + wr * norm * mix;

        // Drive: a warm soft saturation, kept at the same loudness.
        let dm = self.drive.next(if c.drive > 0.001 { 1.0 } else { 0.0 });
        if dm > 0.0005 {
            let pre = self.pre.next(c.pre);
            let (yl, yr) = (shape_soft(l * 3.0, pre), shape_soft(r * 3.0, pre));
            let g = self.drive_agc.track(l * l + r * r, yl * yl + yr * yr).min(4.0);
            l += (yl * g - l) * dm;
            r += (yr * g - r) * dm;
        }

        let rm = self.reverb_mix.next(c.reverb);
        if rm > 0.0005 {
            let (wl, wr) = self.reverb.process(l, r, c.size, 0.5, 1.0, 20.0);
            let dry = (1.0 - rm * rm).sqrt();
            l = l * dry + wl * rm * 2.2;
            r = r * dry + wr * rm * 2.2;
        }

        let vol = self.volume.next(c.volume);
        (soft_clip(l * vol), soft_clip(r * vol))
    }
}

// ------------------------------------------------------------------ window

const WIDTH: f32 = 860.0;
const HEIGHT: f32 = 470.0;
const INK: egui::Color32 = egui::Color32::from_rgb(17, 17, 17);
const GREY: egui::Color32 = egui::Color32::from_rgb(150, 150, 150);
const FAINT: egui::Color32 = egui::Color32::from_rgb(222, 222, 222);

/// Paper, ink and Arial, like the app.
fn paper(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, file) in [("arial", "Arial.ttf"), ("arial-bold", "Arial Bold.ttf")] {
        if let Ok(bytes) = std::fs::read(format!("/System/Library/Fonts/Supplemental/{file}")) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
        }
    }
    if fonts.font_data.contains_key("arial") {
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "arial".into());
    }
    let bold = if fonts.font_data.contains_key("arial-bold") {
        vec!["arial-bold".to_string(), "arial".to_string()]
    } else {
        fonts.families[&egui::FontFamily::Proportional].clone()
    };
    fonts.families.insert(egui::FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::light();
    v.panel_fill = egui::Color32::WHITE;
    v.override_text_color = Some(INK);
    ctx.set_visuals(v);
}

/// Small spaced capitals, the app's labels.
fn caps(text: &str) -> String {
    text.to_uppercase().chars().flat_map(|c| [c, '\u{2009}']).collect()
}

fn small(painter: &egui::Painter, pos: egui::Pos2, text: &str, colour: egui::Color32) {
    painter.text(pos, egui::Align2::CENTER_CENTER, caps(text), egui::FontId::proportional(8.5), colour);
}

fn value_text(painter: &egui::Painter, pos: egui::Pos2, text: &str) {
    painter.text(pos, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(10.5), INK);
}

/// Drag a parameter by its normalized value; double-click resets it.
fn drag<P: Param>(response: &egui::Response, setter: &ParamSetter, param: &P, per_pixel: f32) {
    if response.drag_started() {
        setter.begin_set_parameter(param);
    }
    if response.dragged() {
        let fine = if response.ctx.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        let v = (param.unmodulated_normalized_value() - response.drag_delta().y * per_pixel * fine).clamp(0.0, 1.0);
        setter.set_parameter_normalized(param, v);
    }
    if response.drag_stopped() {
        setter.end_set_parameter(param);
    }
    if response.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter_normalized(param, param.default_normalized_value());
        setter.end_set_parameter(param);
    }
}

/// A round knob: a ring and a pointer, label above, value below.
fn knob<P: Param>(ui: &mut egui::Ui, setter: &ParamSetter, param: &P, label: &str, radius: f32) {
    let size = egui::vec2(radius * 2.0 + 30.0, radius * 2.0 + 38.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    drag(&response, setter, param, 0.006);
    let painter = ui.painter_at(rect);
    small(&painter, egui::pos2(rect.center().x, rect.top() + 6.0), label, if response.hovered() { INK } else { GREY });
    let centre = egui::pos2(rect.center().x, rect.top() + 18.0 + radius);
    painter.circle_stroke(centre, radius, egui::Stroke::new(1.0, INK));
    let t = param.unmodulated_normalized_value();
    let a = (-135.0f32 + 270.0 * t).to_radians();
    let dir = egui::vec2(a.sin(), -a.cos());
    painter.line_segment([centre + dir * radius * 0.45, centre + dir * radius], egui::Stroke::new(1.0, INK));
    value_text(&painter, egui::pos2(rect.center().x, rect.bottom() - 8.0), &param.to_string());
}

/// The equaliser: ten vertical faders on a shared zero line, like the app's console.
fn equaliser(ui: &mut egui::Ui, setter: &ParamSetter, p: &RumorParams) {
    let bands = p.eq_params();
    let (w, h) = (36.0, 150.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, param) in bands.iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(w, h + 34.0), egui::Sense::click_and_drag());
            drag(&response, setter, *param, 1.0 / h);
            let painter = ui.painter_at(rect);
            let x = rect.center().x;
            let (top, bottom) = (rect.top() + 12.0, rect.top() + 12.0 + h);
            let mid = (top + bottom) * 0.5;
            painter.line_segment([egui::pos2(x, top), egui::pos2(x, bottom)], egui::Stroke::new(1.0, INK));
            painter.line_segment([egui::pos2(rect.left(), mid), egui::pos2(rect.right(), mid)], egui::Stroke::new(1.0, FAINT));
            let y = bottom - param.unmodulated_normalized_value() * (bottom - top);
            painter.circle_filled(egui::pos2(x, y), if response.hovered() { 5.5 } else { 4.5 }, INK);
            let f = EQ_FREQS[i];
            let label = if f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{}", f.round()) };
            value_text(&painter, egui::pos2(x, bottom + 14.0), &label);
            if response.hovered() || response.dragged() {
                painter.text(egui::pos2(x, top - 2.0), egui::Align2::CENTER_BOTTOM, format!("{:+.1}", param.value()), egui::FontId::proportional(9.0), INK);
            }
        }
    });
}

/// A row of mutually exclusive words, the chosen one underlined.
fn choices(ui: &mut egui::Ui, setter: &ParamSetter, param: &EnumParam<NoteMode>) {
    for (mode, name) in [(NoteMode::Off, "Drone"), (NoteMode::Mono, "Mono"), (NoteMode::Poly, "Poly")] {
        let on = param.value() == mode;
        let text = egui::RichText::new(caps(name)).size(9.5).color(if on { INK } else { GREY });
        let r = ui.add(egui::Label::new(if on { text.underline() } else { text }).sense(egui::Sense::click()));
        if r.clicked() {
            setter.begin_set_parameter(param);
            setter.set_parameter(param, mode);
            setter.end_set_parameter(param);
        }
    }
}

fn toggle(ui: &mut egui::Ui, setter: &ParamSetter, param: &BoolParam, name: &str) {
    let on = param.value();
    let label = format!("{name} {}", if on { "on" } else { "off" });
    let text = egui::RichText::new(caps(&label)).size(9.5).color(if on { INK } else { GREY });
    let r = ui.add(egui::Label::new(if on { text.underline() } else { text }).sense(egui::Sense::click()));
    if r.clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, !on);
        setter.end_set_parameter(param);
    }
}

/// A titled group of knobs.
fn group(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(caps(title)).size(9.0).family(egui::FontFamily::Name("bold".into())));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            body(ui);
        });
    });
}

fn panel(ui: &mut egui::Ui, p: &RumorParams, s: &ParamSetter) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        ui.label(egui::RichText::new("Rumor").size(15.0).family(egui::FontFamily::Name("bold".into())));
        ui.add_space(16.0);
        choices(ui, s, &p.notes);
        ui.add_space(8.0);
        toggle(ui, s, &p.slide, "Slide");
    });
    ui.add_space(12.0);
    // The console: colour and width, the equaliser, volume and drive, the cuts.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.vertical(|ui| {
            knob(ui, s, &p.colour, "Colour", 26.0);
            knob(ui, s, &p.width, "Width", 16.0);
        });
        ui.add_space(22.0);
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(caps("Equaliser")).size(9.0).family(egui::FontFamily::Name("bold".into())));
            equaliser(ui, s, p);
        });
        ui.add_space(22.0);
        ui.vertical(|ui| {
            knob(ui, s, &p.volume, "Volume", 26.0);
            knob(ui, s, &p.drive, "Drive", 16.0);
        });
        ui.add_space(8.0);
        ui.vertical(|ui| {
            knob(ui, s, &p.low_cut, "Low cut", 16.0);
            knob(ui, s, &p.high_cut, "High cut", 16.0);
        });
    });
    ui.add_space(8.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment([egui::pos2(r.left(), r.top()), egui::pos2(r.right(), r.top())], egui::Stroke::new(1.0, FAINT));
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        group(ui, "Resonance", |ui| {
            knob(ui, s, &p.res_mix, "Amount", 16.0);
            knob(ui, s, &p.res_pitch, "Drone", 16.0);
            knob(ui, s, &p.sustain, "Ring", 16.0);
            knob(ui, s, &p.bright, "Bright", 16.0);
            knob(ui, s, &p.detune, "Detune", 16.0);
        });
        group(ui, "Envelope", |ui| {
            knob(ui, s, &p.attack, "Attack", 16.0);
            knob(ui, s, &p.hold, "Hold", 16.0);
            knob(ui, s, &p.decay, "Decay", 16.0);
            knob(ui, s, &p.env_sustain, "Sustain", 16.0);
            knob(ui, s, &p.release, "Release", 16.0);
        });
        group(ui, "Space", |ui| {
            knob(ui, s, &p.reverb_mix, "Reverb", 16.0);
            knob(ui, s, &p.reverb_size, "Room", 16.0);
            knob(ui, s, &p.slide_time, "Slide", 16.0);
        });
    });
}

// ------------------------------------------------------------------ plugin

pub struct Rumor {
    params: Arc<RumorParams>,
    engine: Option<Engine>,
}

impl Default for Rumor {
    fn default() -> Self {
        Rumor { params: Arc::new(RumorParams::default()), engine: None }
    }
}

impl Plugin for Rumor {
    const NAME: &'static str = "Rumor";
    const VENDOR: &'static str = "MarioPaerle";
    const URL: &'static str = "https://github.com/MarioPaerle/Rumor";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // A generator: no audio in, stereo out.
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        let params = self.params.clone();
        create_egui_editor(self.params.editor_state.clone(), (), |ctx, _| paper(ctx), move |ctx, setter, _| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(egui::Color32::WHITE).inner_margin(18.0))
                .show(ctx, |ui| panel(ui, &params, setter));
        })
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, _context: &mut impl InitContext<Self>) -> bool {
        self.engine = Some(Engine::new(config.sample_rate));
        true
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let Some(engine) = self.engine.as_mut() else {
            return ProcessStatus::Normal;
        };
        while let Some(event) = context.next_event() {
            match event {
                NoteEvent::NoteOn { note, velocity, .. } => engine.note_on(&self.params, note, velocity),
                NoteEvent::NoteOff { note, .. } => engine.note_off(&self.params, note),
                _ => {}
            }
        }
        let channels = buffer.as_slice();
        if let [left, right, ..] = channels {
            engine.render(&self.params, left, right);
        }
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Rumor {
    const CLAP_ID: &'static str = "com.mariopaerle.rumor";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("White and pink noise tuned into notes");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Synthesizer, ClapFeature::Stereo];
}

impl Vst3Plugin for Rumor {
    const VST3_CLASS_ID: [u8; 16] = *b"RumorNoiseDrone1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth, Vst3SubCategory::Stereo];
}

nih_export_clap!(Rumor);
nih_export_vst3!(Rumor);

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(e: &mut Engine, p: &RumorParams, seconds: f32) -> Vec<f32> {
        let n = (seconds * SR) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        e.render(p, &mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 1.0));
        l
    }

    fn with(notes: NoteMode, slide: bool) -> RumorParams {
        RumorParams {
            notes: EnumParam::new("Notes", notes),
            slide: BoolParam::new("Slide", slide),
            release: seconds("Release", 0.2, 0.005, 20.0),
            reverb_mix: unit("Reverb", 0.0),
            ..RumorParams::default()
        }
    }

    #[test]
    fn every_parameter_id_hashes_to_its_own_index() {
        let hash = |id: &str| id.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) & !(1 << 31);
        for (i, (id, _, _)) in RumorParams::default().param_map().iter().enumerate() {
            assert_eq!(hash(id), i as u32, "parameter {i}");
        }
    }

    #[test]
    fn stays_silent_until_a_note_and_then_plays() {
        let p = RumorParams::default();
        let mut e = Engine::new(SR);
        assert!(rms(&run(&mut e, &p, 0.5)) < 1e-4, "silent without notes");
        e.note_on(&p, 57, 0.9);
        assert!(rms(&run(&mut e, &p, 0.5)) > 0.02, "a note sounds");
    }

    #[test]
    fn the_envelope_attacks_holds_decays_and_releases() {
        let p = RumorParams {
            attack: seconds("Attack", 0.1, 0.001, 10.0),
            hold: seconds("Hold", 0.3, 0.001, 10.0),
            decay: seconds("Decay", 0.1, 0.001, 10.0),
            env_sustain: unit("Sustain", 0.3),
            ..with(NoteMode::Mono, false)
        };
        let mut e = Engine::new(SR);
        e.note_on(&p, 57, 1.0);
        run(&mut e, &p, 0.05);
        let rising = e.voices[0].env;
        assert!(rising > 0.3 && rising < 0.7 && e.voices[0].stage == Stage::Attack, "attack: {rising}");
        run(&mut e, &p, 0.25);
        assert!(e.voices[0].env == 1.0 && e.voices[0].stage == Stage::Hold, "hold at the top");
        run(&mut e, &p, 0.6);
        assert!((e.voices[0].env - 0.3).abs() < 0.02, "settles at sustain: {}", e.voices[0].env);
        e.note_off(&p, 57);
        run(&mut e, &p, 0.5);
        assert!(!e.voices[0].sounding(), "released");
    }

    #[test]
    fn poly_plays_each_note_on_its_own_voice_and_lets_it_go() {
        let p = with(NoteMode::Poly, false);
        let mut e = Engine::new(SR);
        for n in [45, 52, 57] {
            e.note_on(&p, n, 0.8);
        }
        let held = run(&mut e, &p, 0.5);
        assert_eq!(e.voices.iter().filter(|v| v.sounding()).count(), 3);
        assert!(rms(&held[held.len() / 2..]) > 0.02);
        for n in [45, 52, 57] {
            e.note_off(&p, n);
        }
        let tail = run(&mut e, &p, 1.5);
        assert!(e.voices.iter().all(|v| !v.sounding()));
        assert!(rms(&tail[tail.len() - 4800..]) < 1e-3);
        for n in 40..49 {
            e.note_on(&p, n, 1.0);
        }
        assert_eq!(e.voices.iter().filter(|v| v.sounding()).count(), POLY);
        assert!(e.voices.iter().all(|v| v.note != 40), "the oldest is taken");
    }

    #[test]
    fn mono_legato_slides_without_restarting_the_envelope() {
        let p = with(NoteMode::Mono, true);
        let mut e = Engine::new(SR);
        e.note_on(&p, 45, 1.0);
        run(&mut e, &p, 0.5);
        let settled = e.voices[0].env;
        e.note_on(&p, 57, 1.0);
        run(&mut e, &p, 0.05);
        let v = &e.voices[0];
        assert!(v.stage != Stage::Attack && v.env > settled * 0.8, "no new attack while legato");
        assert!(v.pitch > 45.5 && v.pitch < 56.5, "still sliding: {}", v.pitch);
        run(&mut e, &p, 2.0);
        assert!((e.voices[0].pitch - 57.0).abs() < 0.05);
        e.note_off(&p, 57);
        run(&mut e, &p, 2.0);
        assert!((e.voices[0].pitch - 45.0).abs() < 0.05 && e.voices[0].sounding());
    }

    #[test]
    fn drone_mode_plays_without_notes() {
        let p = with(NoteMode::Off, false);
        let mut e = Engine::new(SR);
        assert!(rms(&run(&mut e, &p, 1.0)) > 0.02);
    }

    #[test]
    fn eight_voices_run_far_faster_than_real_time() {
        let p = RumorParams { reverb_mix: unit("Reverb", 0.5), drive: unit("Drive", 0.5), ..with(NoteMode::Poly, true) };
        let mut e = Engine::new(SR);
        for n in 40..48 {
            e.note_on(&p, n, 1.0);
        }
        let t = std::time::Instant::now();
        run(&mut e, &p, 10.0);
        let factor = 10.0 / t.elapsed().as_secs_f32();
        println!("realtime factor with eight voices: {factor:.0}x");
        assert!(factor > 40.0, "only {factor:.0}x");
    }
}
