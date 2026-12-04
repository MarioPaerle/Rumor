//! Rumor as a plugin: the app's noise → EQ → resonance → filter → drive → space
//! chain, without drums, patterns or harmony. Every control is a host parameter,
//! so the host's automation stands in for the app's modulators.

use nih_plug::prelude::*;
use nih_plug_egui::{create_egui_editor, egui, widgets, EguiState};
use std::f32::consts::{FRAC_PI_4, PI, SQRT_2};
use std::sync::Arc;

// The same signal processing as the app, so the plugin sounds the same.
#[path = "../../src-tauri/src/dsp.rs"]
#[allow(dead_code)]
mod dsp;
use dsp::{
    shape_fold, shape_hard, shape_soft, smooth_coef, soft_clip, Agc, Biquad, Coefs, CombVoice,
    Crusher, Reverb, Source, Svf, EQ_FREQS,
};

/// Comb voices per channel of the resonance: one per chord tone.
const VOICES: usize = 4;
/// Samples between control updates (coefficients, targets).
const CONTROL: usize = 32;
/// Notes the MIDI input remembers, for legato back to a held note.
const HELD: usize = 16;
/// Voices in poly mode: each one its own tuned resonance.
const POLY: usize = 8;

// ------------------------------------------------------------------ parameters

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
enum Chord {
    Unison,
    Octave,
    Fifth,
    Major,
    Minor,
    Sus,
    #[name = "7th"]
    Seventh,
    Cluster,
}

impl Chord {
    /// Four voices, in semitones above the root.
    fn intervals(self) -> [f32; VOICES] {
        match self {
            Chord::Unison => [0.0, 0.0, 0.0, 0.0],
            Chord::Octave => [0.0, 12.0, -12.0, 24.0],
            Chord::Fifth => [0.0, 7.0, 12.0, 19.0],
            Chord::Major => [0.0, 4.0, 7.0, 12.0],
            Chord::Minor => [0.0, 3.0, 7.0, 12.0],
            Chord::Sus => [0.0, 5.0, 7.0, 12.0],
            Chord::Seventh => [0.0, 4.0, 7.0, 10.0],
            Chord::Cluster => [0.0, 1.0, 2.0, 3.0],
        }
    }
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
enum FilterMode {
    Off,
    #[name = "Low-pass"]
    Lp,
    #[name = "Band-pass"]
    Bp,
    #[name = "High-pass"]
    Hp,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
enum DistMode {
    Off,
    Soft,
    Hard,
    Fold,
    #[name = "Bitcrush"]
    Crush,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
enum NoteMode {
    /// A drone at the Pitch control; notes are ignored.
    #[name = "Off (drone)"]
    Off,
    /// One voice: notes move it, legato with a slide.
    Mono,
    /// Up to eight voices, each its own resonance.
    Poly,
}

fn seconds(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(Arc::new(|v| if v < 1.0 { format!("{:.0} ms", v * 1000.0) } else { format!("{v:.2} s") }))
}

fn unit(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

fn hz(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(formatters::v2s_f32_hz_then_khz(1))
        .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

fn band(i: usize) -> FloatParam {
    let f = EQ_FREQS[i];
    let name = if f >= 1000.0 { format!("EQ {} kHz", f / 1000.0) } else { format!("EQ {} Hz", f.round()) };
    FloatParam::new(&name, 0.0, FloatRange::Linear { min: -12.0, max: 12.0 })
        .with_unit(" dB")
        .with_step_size(0.1)
}

// Each parameter's id is the single character whose code is its position, so its
// VST3 id (nih-plug hashes ids as h * 31 + byte) equals its index. Carla 2.5 uses a
// parameter's index as its VST3 id; with any other ids its knobs, automation and
// saved values would miss the plugin. Keep the order: it is the ids.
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
    #[id = "\u{3}"] // pan
    pan: FloatParam,

    #[id = "\u{4}"] // eq0
    eq0: FloatParam,
    #[id = "\u{5}"] // eq1
    eq1: FloatParam,
    #[id = "\u{6}"] // eq2
    eq2: FloatParam,
    #[id = "\u{7}"] // eq3
    eq3: FloatParam,
    #[id = "\u{8}"] // eq4
    eq4: FloatParam,
    #[id = "\u{9}"] // eq5
    eq5: FloatParam,
    #[id = "\u{a}"] // eq6
    eq6: FloatParam,
    #[id = "\u{b}"] // eq7
    eq7: FloatParam,
    #[id = "\u{c}"] // eq8
    eq8: FloatParam,
    #[id = "\u{d}"] // eq9
    eq9: FloatParam,
    #[id = "\u{e}"] // eqq
    eq_q: FloatParam,
    #[id = "\u{f}"] // locut
    low_cut: FloatParam,
    #[id = "\u{10}"] // hicut
    high_cut: FloatParam,

    #[id = "\u{11}"] // resmix
    res_mix: FloatParam,
    #[id = "\u{12}"] // respitch
    res_pitch: FloatParam,
    #[id = "\u{13}"] // chord
    chord: EnumParam<Chord>,
    #[id = "\u{14}"] // sustain
    sustain: FloatParam,
    #[id = "\u{15}"] // bright
    bright: FloatParam,
    #[id = "\u{16}"] // detune
    detune: FloatParam,
    #[id = "\u{17}"] // notes
    notes: EnumParam<NoteMode>,
    #[id = "\u{18}"] // slide
    slide: BoolParam,
    #[id = "\u{19}"] // slidet
    slide_time: FloatParam,
    #[id = "\u{1a}"] // env
    envelope: BoolParam,
    #[id = "\u{1b}"] // att
    attack: FloatParam,
    #[id = "\u{1c}"] // dec
    decay: FloatParam,
    #[id = "\u{1d}"] // envsus
    env_sustain: FloatParam,
    #[id = "\u{1e}"] // rel
    release: FloatParam,

    #[id = "\u{1f}"] // fmode
    filter_mode: EnumParam<FilterMode>,
    #[id = "\u{20}"] // ffreq
    filter_freq: FloatParam,
    #[id = "\u{21}"] // fres
    filter_res: FloatParam,

    #[id = "\u{22}"] // dmode
    dist_mode: EnumParam<DistMode>,
    #[id = "\u{23}"] // ddrive
    dist_drive: FloatParam,
    #[id = "\u{24}"] // dtone
    dist_tone: FloatParam,
    #[id = "\u{25}"] // dmix
    dist_mix: FloatParam,

    #[id = "\u{26}"] // rvmix
    reverb_mix: FloatParam,
    #[id = "\u{27}"] // rvsize
    reverb_size: FloatParam,
    #[id = "\u{28}"] // rvdamp
    reverb_damp: FloatParam,
    #[id = "\u{29}"] // rvwidth
    reverb_width: FloatParam,
    #[id = "\u{2a}"] // rvpre
    reverb_predelay: FloatParam,

    #[id = "\u{2b}"] // breath
    breath_depth: FloatParam,
    #[id = "\u{2c}"] // breathp
    breath_period: FloatParam,
}

impl Default for RumorParams {
    fn default() -> Self {
        Self {
            editor_state: EguiState::from_size(980, 600),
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
            colour: unit("Colour (white to pink)", 1.0),
            width: unit("Stereo width", 0.85),
            pan: FloatParam::new("Pan", 0.0, FloatRange::Linear { min: -1.0, max: 1.0 })
                .with_value_to_string(formatters::v2s_f32_panning())
                .with_string_to_value(formatters::s2v_f32_panning()),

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
            eq_q: FloatParam::new("EQ Q", 1.1, FloatRange::Skewed { min: 0.3, max: 4.0, factor: FloatRange::skew_factor(-1.0) }),
            low_cut: hz("Low cut", 20.0, 20.0, 1000.0),
            high_cut: hz("High cut", 20000.0, 1000.0, 20000.0),

            res_mix: unit("Resonance", 0.7),
            res_pitch: hz("Resonance pitch", 110.0, 27.5, 880.0),
            chord: EnumParam::new("Chord", Chord::Fifth),
            sustain: unit("Sustain", 0.7),
            bright: unit("Brightness", 0.5),
            detune: unit("Detune", 0.15),
            // Silent until a note arrives; Notes → Off makes it a drone again.
            notes: EnumParam::new("Notes", NoteMode::Poly),
            slide: BoolParam::new("Slide", false),
            slide_time: seconds("Slide time", 0.2, 0.005, 3.0),
            envelope: BoolParam::new("Envelope", true),
            attack: seconds("Attack", 0.05, 0.001, 10.0),
            decay: seconds("Decay", 0.4, 0.001, 10.0),
            env_sustain: unit("Envelope sustain", 0.8),
            release: seconds("Release", 1.5, 0.005, 20.0),

            filter_mode: EnumParam::new("Filter", FilterMode::Off),
            filter_freq: hz("Filter frequency", 1200.0, 30.0, 18000.0),
            filter_res: unit("Filter resonance", 0.3),

            dist_mode: EnumParam::new("Distortion", DistMode::Off),
            dist_drive: unit("Drive", 0.3),
            dist_tone: hz("Distortion tone", 8000.0, 500.0, 20000.0),
            dist_mix: unit("Distortion mix", 1.0),

            reverb_mix: unit("Reverb", 0.0),
            reverb_size: unit("Room", 0.6),
            reverb_damp: unit("Damping", 0.5),
            reverb_width: unit("Tail width", 1.0),
            reverb_predelay: FloatParam::new("Pre-delay", 20.0, FloatRange::Linear { min: 0.0, max: 200.0 })
                .with_unit(" ms")
                .with_step_size(1.0),

            breath_depth: unit("Breath", 0.0),
            breath_period: FloatParam::new("Breath period", 12.0, FloatRange::Skewed { min: 2.0, max: 50.0, factor: FloatRange::skew_factor(-1.0) })
                .with_unit(" s")
                .with_step_size(0.1),
        }
    }
}

impl RumorParams {
    fn eq_params(&self) -> [&FloatParam; 10] {
        [&self.eq0, &self.eq1, &self.eq2, &self.eq3, &self.eq4, &self.eq5, &self.eq6, &self.eq7, &self.eq8, &self.eq9]
    }

    fn eq(&self) -> [f32; 10] {
        [
            self.eq0.value(),
            self.eq1.value(),
            self.eq2.value(),
            self.eq3.value(),
            self.eq4.value(),
            self.eq5.value(),
            self.eq6.value(),
            self.eq7.value(),
            self.eq8.value(),
            self.eq9.value(),
        ]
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
    Decay,
    Release,
}

/// One voice: a tuned resonance (four combs per channel, one per chord tone),
/// its pitch and slide, and its envelope.
struct Voice {
    note: u8,
    /// Pitch in MIDI semitones, gliding toward `target`.
    pitch: f32,
    target: f32,
    velocity: f32,
    env: f32,
    stage: Stage,
    /// Order of the last start, to steal the oldest voice.
    started: u64,
    combs: [[CombVoice; VOICES]; 2],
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
            started: 0,
            combs: std::array::from_fn(|c| std::array::from_fn(|v| CombVoice::new(sr, ((slot * 2 + c) * VOICES + v) * 17))),
            agc: Agc::new(sr, 0.5),
        }
    }

    fn sounding(&self) -> bool {
        self.stage != Stage::Idle
    }

    /// Step the envelope by one sample.
    #[inline]
    fn envelope(&mut self, e: &EnvRates) -> f32 {
        match self.stage {
            Stage::Idle => self.env = 0.0,
            Stage::Attack => {
                self.env += e.attack;
                if self.env >= 1.0 {
                    self.env = 1.0;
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

/// Per-sample envelope steps, worked out once per control stretch. With the
/// envelope off, notes open and close the sound in a few milliseconds.
struct EnvRates {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

/// Control values for one stretch of `CONTROL` samples, read once from the parameters.
struct Control {
    volume: f32,
    colour: f32,
    width: f32,
    pan: f32,
    res: f32,
    filt: f32,
    filt_mode: FilterMode,
    dist: f32,
    dist_mode: DistMode,
    pre: f32,
    drive: f32,
    reverb: f32,
    size: f32,
    damp: f32,
    rev_width: f32,
    predelay: f32,
    breath: f32,
    breath_inc: f32,
    env: EnvRates,
    /// Notes with an envelope: the plain noise follows the loudest voice too.
    gated: bool,
}

struct Engine {
    sr: f32,
    src: [Source; 2],
    eq: [[Biquad; 10]; 2],
    eq_set: [f32; 11],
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
    svf: [Svf; 2],
    filt_set: (f32, f32),
    filt_agc: Agc,
    tone: [Biquad; 2],
    tone_set: f32,
    crush: [Crusher; 2],
    dist_agc: Agc,
    reverb: Reverb,
    breath_phase: f32,
    // Smoothed controls.
    volume: Glide,
    colour: Glide,
    width: Glide,
    pan: Glide,
    res: Glide,
    filt: Glide,
    dist: Glide,
    pre: Glide,
    reverb_mix: Glide,
    breath: Glide,
    noise_gate: Glide,
    // MIDI.
    held: [u8; HELD],
    n_held: usize,
}

impl Engine {
    fn new(sr: f32) -> Self {
        Engine {
            sr,
            src: [Source::new(0x9E37_79B9_7F4A_7C15), Source::new(0xD1B5_4A32_D192_ED03)],
            eq: [[Biquad::default(); 10]; 2],
            eq_set: [f32::NAN; 11],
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
            svf: [Svf::default(); 2],
            filt_set: (f32::NAN, f32::NAN),
            filt_agc: Agc::new(sr, 0.8),
            tone: [Biquad::default(); 2],
            tone_set: f32::NAN,
            crush: [Crusher::default(), Crusher::default()],
            dist_agc: Agc::new(sr, 0.4),
            reverb: Reverb::new(sr),
            breath_phase: 0.0,
            volume: Glide::new(0.0, sr, 0.04),
            colour: Glide::new(1.0, sr, 0.15),
            width: Glide::new(0.85, sr, 0.04),
            pan: Glide::new(0.0, sr, 0.04),
            res: Glide::new(0.0, sr, 0.12),
            filt: Glide::new(0.0, sr, 0.08),
            dist: Glide::new(0.0, sr, 0.08),
            pre: Glide::new(1.0, sr, 0.05),
            reverb_mix: Glide::new(0.0, sr, 0.1),
            breath: Glide::new(0.0, sr, 0.3),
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
                    v.stage = Stage::Attack;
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
                v.stage = Stage::Attack;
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
        let q = p.eq_q.value();
        let eq = p.eq();
        for i in 0..10 {
            if eq[i] != self.eq_set[i] || q != self.eq_set[10] {
                let c = Coefs::peaking(sr, EQ_FREQS[i], q, eq[i]);
                self.eq[0][i].c = c;
                self.eq[1][i].c = c;
                self.eq_on[i] = eq[i].abs() > 0.01;
            }
        }
        self.eq_set[..10].copy_from_slice(&eq);
        self.eq_set[10] = q;
        let cuts = (p.low_cut.value(), p.high_cut.value());
        if cuts != self.cuts {
            self.cuts = cuts;
            let hp = Coefs::highpass(sr, cuts.0.clamp(10.0, 2000.0));
            let lp = if cuts.1 >= 19_900.0 { Coefs::identity() } else { Coefs::lowpass(sr, cuts.1) };
            for c in 0..2 {
                self.hp[c].c = hp;
                self.lp[c].c = lp;
            }
        }

        // Voices. With notes off, voice 0 is a drone at the Pitch control.
        let mode = p.notes.value();
        let envelope = p.envelope.value() && mode != NoteMode::Off;
        let drone_pitch = 69.0 + 12.0 * (p.res_pitch.value() / 440.0).log2();
        match mode {
            NoteMode::Off => {
                let v = &mut self.voices[0];
                v.target = drone_pitch;
                v.pitch = drone_pitch;
                v.velocity = 1.0;
                v.stage = Stage::Decay;
                v.env = 1.0;
                self.voices[1..].iter_mut().for_each(|v| v.stage = Stage::Idle);
            }
            NoteMode::Mono => {
                let v = &mut self.voices[0];
                // Without an envelope the drone keeps sounding; notes only move it.
                if !envelope {
                    if !v.sounding() && self.n_held == 0 && self.starts == 0 && v.note == 0 {
                        v.pitch = drone_pitch;
                        v.target = drone_pitch;
                    }
                    v.stage = Stage::Decay;
                }
                self.voices[1..].iter_mut().for_each(|v| v.stage = Stage::Idle);
            }
            NoteMode::Poly => {}
        }
        let slide = if p.slide.value() { p.slide_time.value() } else { 0.0 };
        let step = if slide > 0.0 { 1.0 - (-(CONTROL as f32) / (slide * sr)).exp() } else { 1.0 };
        let iv = p.chord.value().intervals();
        let det = p.detune.value();
        let glide = 1.0 - (-1.0 / (0.004 * sr)).exp();
        for v in self.voices.iter_mut().filter(|v| v.sounding()) {
            v.pitch += (v.target - v.pitch) * step;
            let root = 440.0 * ((v.pitch - 69.0) / 12.0).exp2();
            for (c, combs) in v.combs.iter_mut().enumerate() {
                let side = if c == 0 { 4.0 } else { -4.0 };
                for (k, comb) in combs.iter_mut().enumerate() {
                    let spread = (k as f32 - 1.5) / 1.5;
                    let cents = det * (18.0 * spread + side);
                    let f = root * ((iv[k] + cents / 100.0) / 12.0).exp2();
                    comb.retarget(sr / f.clamp(14.0, sr * 0.25), glide);
                }
            }
        }
        let fall = |s: f32| (-6.907_755 / (s.max(0.001) * sr)).exp();
        let env = if envelope {
            EnvRates {
                attack: 1.0 / (p.attack.value() * sr),
                decay: fall(p.decay.value()),
                sustain: p.env_sustain.value(),
                release: fall(p.release.value()),
            }
        } else {
            EnvRates { attack: 1.0 / (0.004 * sr), decay: 1.0, sustain: 1.0, release: fall(0.03) }
        };
        self.res_g = 1.0 - 10f32.powf(-1.0 - 2.6 * p.sustain.value());
        self.res_b = 0.08 + 0.92 * p.bright.value().powf(1.5);

        let filt_mode = p.filter_mode.value();
        let filt = (p.filter_freq.value(), p.filter_res.value());
        if filt != self.filt_set {
            self.filt_set = filt;
            for s in self.svf.iter_mut() {
                s.set(sr, filt.0, filt.1);
            }
        }
        let dist_mode = p.dist_mode.value();
        let tone = p.dist_tone.value();
        if tone != self.tone_set {
            self.tone_set = tone;
            let c = if tone >= 19_500.0 { Coefs::identity() } else { Coefs::lowpass(sr, tone.clamp(300.0, 20000.0)) };
            self.tone[0].c = c;
            self.tone[1].c = c;
        }
        let drive = p.dist_drive.value();

        Control {
            volume: p.volume.value() * 1.6,
            colour: p.colour.value(),
            width: p.width.value(),
            pan: p.pan.value(),
            res: p.res_mix.value(),
            filt: if filt_mode == FilterMode::Off { 0.0 } else { 1.0 },
            filt_mode,
            dist: if dist_mode == DistMode::Off { 0.0 } else { p.dist_mix.value() },
            dist_mode,
            pre: 1.0 + drive * drive * 30.0,
            drive,
            reverb: p.reverb_mix.value(),
            size: p.reverb_size.value(),
            damp: p.reverb_damp.value(),
            rev_width: p.reverb_width.value(),
            predelay: p.reverb_predelay.value(),
            breath: p.breath_depth.value(),
            breath_inc: 1.0 / (p.breath_period.value() * sr),
            gated: mode != NoteMode::Off && (envelope || mode == NoteMode::Poly),
            env,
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
            for k in 0..VOICES {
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

        // Resonant filter, half-way loudness compensated so sweeps still breathe.
        let fm = self.filt.next(c.filt);
        if fm > 0.0005 {
            let k = self.svf[0].k;
            let pick = |(low, band, high): (f32, f32, f32)| match c.filt_mode {
                FilterMode::Lp | FilterMode::Off => low,
                FilterMode::Bp => band * k.sqrt(),
                FilterMode::Hp => high,
            };
            let yl = pick(self.svf[0].process(l));
            let yr = pick(self.svf[1].process(r));
            let g = self.filt_agc.track(l * l + r * r, yl * yl + yr * yr).sqrt().clamp(0.3, 3.0);
            l += (yl * g - l) * fm;
            r += (yr * g - r) * fm;
        }

        let dm = self.dist.next(c.dist);
        if dm > 0.0005 {
            let pre = self.pre.next(c.pre);
            let (mode, drive) = (c.dist_mode, c.drive);
            let shape = |x: f32, crusher: &mut Crusher| -> f32 {
                let x = x * 3.0;
                match mode {
                    DistMode::Soft | DistMode::Off => shape_soft(x, pre),
                    DistMode::Hard => shape_hard(x, pre),
                    DistMode::Fold => shape_fold(x, pre),
                    DistMode::Crush => crusher.process(x.clamp(-1.0, 1.0), drive),
                }
            };
            let yl = self.tone[0].process(shape(l, &mut self.crush[0]));
            let yr = self.tone[1].process(shape(r, &mut self.crush[1]));
            let g = self.dist_agc.track(l * l + r * r, yl * yl + yr * yr).min(4.0);
            l += (yl * g - l) * dm;
            r += (yr * g - r) * dm;
        }

        // Breathing: a slow swell eased so it lingers at the top, like a wave.
        let bd = self.breath.next(c.breath);
        if bd > 0.0005 {
            self.breath_phase = (self.breath_phase + c.breath_inc).fract();
            let wave = 0.5 - 0.5 * (2.0 * PI * self.breath_phase).cos();
            let g = 1.0 - bd * (1.0 - wave * wave * (3.0 - 2.0 * wave));
            l *= g;
            r *= g;
        }

        let rm = self.reverb_mix.next(c.reverb);
        if rm > 0.0005 {
            let (wl, wr) = self.reverb.process(l, r, c.size, c.damp, c.rev_width, c.predelay);
            let dry = (1.0 - rm * rm).sqrt();
            l = l * dry + wl * rm * 2.2;
            r = r * dry + wr * rm * 2.2;
        }

        // Equal-power balance, gate, volume.
        let th = (self.pan.next(c.pan) + 1.0) * FRAC_PI_4;
        let vol = self.volume.next(c.volume);
        (soft_clip(l * th.cos() * SQRT_2 * vol), soft_clip(r * th.sin() * SQRT_2 * vol))
    }
}

// ------------------------------------------------------------------ window

/// Black on white, like the app: plain, no ornament.
fn paper(ctx: &egui::Context) {
    let ink = egui::Color32::from_gray(10);
    let grey = egui::Color32::from_gray(150);
    let mut v = egui::Visuals::light();
    v.panel_fill = egui::Color32::WHITE;
    v.window_fill = egui::Color32::WHITE;
    v.override_text_color = Some(ink);
    v.extreme_bg_color = egui::Color32::from_gray(245);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.bg_fill = egui::Color32::from_gray(232);
        w.weak_bg_fill = egui::Color32::from_gray(232);
        w.fg_stroke = egui::Stroke::new(1.0, ink);
        w.corner_radius = egui::CornerRadius::ZERO;
    }
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, grey);
    v.selection.bg_fill = ink;
    ctx.set_visuals(v);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 6.0);
    ctx.set_style(style);
}

/// A section: a small title over a grid of labelled sliders.
fn section(ui: &mut egui::Ui, title: &str, rows: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(title.to_uppercase()).size(10.0).strong());
    ui.add_space(2.0);
    egui::Grid::new(title).num_columns(2).spacing([10.0, 5.0]).show(ui, rows);
}

fn row<P: Param>(ui: &mut egui::Ui, setter: &ParamSetter, label: &str, param: &P) {
    ui.label(label);
    ui.add(widgets::ParamSlider::for_param(param, setter).with_width(170.0));
    ui.end_row();
}

fn panel(ui: &mut egui::Ui, p: &RumorParams, s: &ParamSetter) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Rumor").size(16.0).strong());
        ui.label(egui::RichText::new("noise into drones").size(11.0).weak());
    });
    ui.separator();
    ui.columns(3, |cols| {
        let ui = &mut cols[0];
        section(ui, "Noise", |ui| {
            row(ui, s, "Volume", &p.volume);
            row(ui, s, "Colour", &p.colour);
            row(ui, s, "Width", &p.width);
            row(ui, s, "Pan", &p.pan);
        });
        section(ui, "Space", |ui| {
            row(ui, s, "Reverb", &p.reverb_mix);
            row(ui, s, "Room", &p.reverb_size);
            row(ui, s, "Damping", &p.reverb_damp);
            row(ui, s, "Tail width", &p.reverb_width);
            row(ui, s, "Pre-delay", &p.reverb_predelay);
            row(ui, s, "Breath", &p.breath_depth);
            row(ui, s, "Breath period", &p.breath_period);
        });
        section(ui, "Distortion", |ui| {
            row(ui, s, "Type", &p.dist_mode);
            row(ui, s, "Drive", &p.dist_drive);
            row(ui, s, "Tone", &p.dist_tone);
            row(ui, s, "Mix", &p.dist_mix);
        });

        let ui = &mut cols[1];
        section(ui, "Resonance", |ui| {
            row(ui, s, "Amount", &p.res_mix);
            row(ui, s, "Pitch", &p.res_pitch);
            row(ui, s, "Chord", &p.chord);
            row(ui, s, "Sustain", &p.sustain);
            row(ui, s, "Brightness", &p.bright);
            row(ui, s, "Detune", &p.detune);
        });
        section(ui, "Notes", |ui| {
            row(ui, s, "Notes", &p.notes);
            row(ui, s, "Slide", &p.slide);
            row(ui, s, "Slide time", &p.slide_time);
            row(ui, s, "Envelope", &p.envelope);
            row(ui, s, "Attack", &p.attack);
            row(ui, s, "Decay", &p.decay);
            row(ui, s, "Sustain", &p.env_sustain);
            row(ui, s, "Release", &p.release);
        });

        let ui = &mut cols[2];
        section(ui, "Equaliser", |ui| {
            for (band, param) in EQ_FREQS.iter().zip(p.eq_params()) {
                let label = if *band >= 1000.0 { format!("{} kHz", band / 1000.0) } else { format!("{} Hz", band.round()) };
                row(ui, s, &label, param);
            }
            row(ui, s, "Q", &p.eq_q);
            row(ui, s, "Low cut", &p.low_cut);
            row(ui, s, "High cut", &p.high_cut);
        });
        section(ui, "Filter", |ui| {
            row(ui, s, "Type", &p.filter_mode);
            row(ui, s, "Frequency", &p.filter_freq);
            row(ui, s, "Resonance", &p.filter_res);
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
            egui::CentralPanel::default().show(ctx, |ui| panel(ui, &params, setter));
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
    const CLAP_DESCRIPTION: Option<&'static str> = Some("White and pink noise shaped into drones");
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

    fn render(p: &RumorParams, seconds: f32) -> (Vec<f32>, Vec<f32>) {
        let mut e = Engine::new(SR);
        let n = (seconds * SR) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        e.render(p, &mut l, &mut r);
        (l, r)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(e: &mut Engine, p: &RumorParams, seconds: f32) -> Vec<f32> {
        let n = (seconds * SR) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        e.render(p, &mut l, &mut r);
        l
    }

    fn notes(mode: NoteMode, envelope: bool, slide: bool) -> RumorParams {
        RumorParams {
            notes: EnumParam::new("Notes", mode),
            envelope: BoolParam::new("Envelope", envelope),
            slide: BoolParam::new("Slide", slide),
            res_mix: unit("Resonance", 0.9),
            release: seconds("Release", 0.2, 0.005, 20.0),
            ..RumorParams::default()
        }
    }

    #[test]
    fn poly_plays_each_note_on_its_own_voice_and_lets_it_go() {
        let p = notes(NoteMode::Poly, true, false);
        let mut e = Engine::new(SR);
        assert!(rms(&run(&mut e, &p, 0.2)) < 1e-3, "silent before any note");
        for n in [45, 52, 57] {
            e.note_on(&p, n, 0.8);
        }
        let held = run(&mut e, &p, 0.5);
        let sounding: Vec<u8> = e.voices.iter().filter(|v| v.sounding()).map(|v| v.note).collect();
        assert_eq!(sounding.len(), 3, "{sounding:?}");
        assert!(rms(&held[held.len() / 2..]) > 0.02);
        for n in [45, 52, 57] {
            e.note_off(&p, n);
        }
        let tail = run(&mut e, &p, 1.5);
        assert!(e.voices.iter().all(|v| !v.sounding()), "voices free after the release");
        assert!(rms(&tail[tail.len() - 4800..]) < 1e-3);
        // Nine notes on eight voices: the oldest is taken.
        for n in 40..49 {
            e.note_on(&p, n, 1.0);
        }
        assert_eq!(e.voices.iter().filter(|v| v.sounding()).count(), POLY);
        assert!(e.voices.iter().all(|v| v.note != 40));
    }

    #[test]
    fn mono_legato_slides_without_restarting_the_envelope() {
        let p = notes(NoteMode::Mono, true, true);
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
        // Releasing the top note slides back to the one still held.
        e.note_off(&p, 57);
        run(&mut e, &p, 2.0);
        assert!((e.voices[0].pitch - 45.0).abs() < 0.05 && e.voices[0].sounding());
    }

    #[test]
    fn mono_without_envelope_keeps_droning_and_follows_notes() {
        let p = notes(NoteMode::Mono, false, false);
        let mut e = Engine::new(SR);
        assert!(rms(&run(&mut e, &p, 0.5)) > 0.02, "drones before any note");
        e.note_on(&p, 50, 1.0);
        e.note_off(&p, 50);
        run(&mut e, &p, 0.5);
        assert!(e.voices[0].sounding() && (e.voices[0].pitch - 50.0).abs() < 0.01);
    }

    #[test]
    fn eight_voices_still_run_far_faster_than_real_time() {
        let p = RumorParams {
            reverb_mix: unit("Reverb", 0.5),
            filter_mode: EnumParam::new("Filter", FilterMode::Lp),
            dist_mode: EnumParam::new("Distortion", DistMode::Soft),
            ..notes(NoteMode::Poly, true, true)
        };
        let mut e = Engine::new(SR);
        for n in 40..48 {
            e.note_on(&p, n, 1.0);
        }
        let t = std::time::Instant::now();
        let out = run(&mut e, &p, 10.0);
        let factor = 10.0 / t.elapsed().as_secs_f32();
        println!("realtime factor with eight voices: {factor:.0}x");
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
        assert!(factor > 20.0, "only {factor:.0}x");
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
    fn every_parameter_id_hashes_to_its_own_index() {
        let hash = |id: &str| id.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) & !(1 << 31);
        let map = RumorParams::default().param_map();
        assert_eq!(map.len(), 45);
        for (i, (id, _, _)) in map.iter().enumerate() {
            assert_eq!(hash(id), i as u32, "parameter {i}");
        }
    }

    #[test]
    fn makes_bounded_noise_as_a_drone() {
        let p = RumorParams { notes: EnumParam::new("Notes", NoteMode::Off), ..RumorParams::default() };
        let (l, r) = render(&p, 1.0);
        let rms = (l.iter().map(|x| x * x).sum::<f32>() / l.len() as f32).sqrt();
        assert!(rms > 0.02, "rms {rms}");
        assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() <= 1.0));
    }

    #[test]
    fn runs_far_faster_than_real_time_with_everything_on() {
        // Every stage on: resonance, filter, distortion, reverb, breath, EQ.
        let p = RumorParams {
            res_mix: unit("Resonance", 0.8),
            reverb_mix: unit("Reverb", 0.5),
            breath_depth: unit("Breath", 0.4),
            eq3: FloatParam::new("EQ", 4.0, FloatRange::Linear { min: -12.0, max: 12.0 }),
            filter_mode: EnumParam::new("Filter", FilterMode::Bp),
            dist_mode: EnumParam::new("Distortion", DistMode::Fold),
            ..RumorParams::default()
        };
        let t = std::time::Instant::now();
        let (l, _) = render(&p, 10.0);
        let factor = 10.0 / t.elapsed().as_secs_f32();
        println!("realtime factor with everything on: {factor:.0}x");
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(factor > 50.0, "only {factor:.0}x real time");
    }
}
