#![allow(unexpected_cfgs)]
//! Rumor as a plugin: white and pink noise tuned into notes by resonances, played
//! from a keyboard (or left droning), with the app's equaliser, filter, distortion,
//! breath and space, and its LFOs: periodic, random and Perlin, built by hand or
//! rolled at random, able to move one another. No drums, patterns or harmony, and
//! no chord types: each voice is one note.

use nih_plug::prelude::*;
use nih_plug_egui::{create_egui_editor, egui, EguiState};
use std::f32::consts::{FRAC_PI_4, PI, SQRT_2};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

// The same signal processing as the app, so the plugin sounds the same.
#[path = "../../src-tauri/src/dsp.rs"]
#[allow(dead_code)]
mod dsp;
use dsp::{
    shape_fold, shape_hard, shape_soft, smooth_coef, soft_clip, Agc, Biquad, Coefs, CombVoice, Crusher, Reverb,
    Source, Svf, EQ_FREQS,
};

/// Combs per channel of a voice: one note, a pair detuned apart for width.
/// Resonances a chord can ring on each note.
const CHORD: usize = 4;
/// Combs per channel of a voice: a Shepard tone uses six octaves.
const COMBS: usize = 6;
/// Samples between control updates (coefficients, targets, modulators).
const CONTROL: usize = 32;
/// Notes the MIDI input remembers, for legato back to a held note.
const HELD: usize = 16;
/// Voices in poly mode: each one its own tuned resonance.
const POLY: usize = 8;
/// Q of the equaliser's bands, as in the app's default.
const EQ_Q: f32 = 1.1;
/// LFO slots.
const LFOS: usize = 4;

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
    /// Six octaves gliding without end.
    Shepard,
}

impl Chord {
    /// Semitones of each resonance above the carrier, as many as are sounding:
    /// the first is always the carrier itself.
    fn notes(self) -> [f32; CHORD] {
        match self {
            Chord::Unison => [0.0, 0.0, 0.0, 0.0],
            Chord::Octave => [0.0, 12.0, -12.0, 24.0],
            Chord::Fifth => [0.0, 7.0, 12.0, 19.0],
            Chord::Major => [0.0, 4.0, 7.0, 12.0],
            Chord::Minor => [0.0, 3.0, 7.0, 12.0],
            Chord::Sus => [0.0, 5.0, 7.0, 12.0],
            Chord::Seventh => [0.0, 4.0, 7.0, 10.0],
            Chord::Cluster => [0.0, 1.0, 2.0, 3.0],
            Chord::Shepard => [0.0; CHORD],
        }
    }
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
enum NoteMode {
    /// A drone at the Drone pitch; notes are ignored.
    Off,
    /// One voice: notes move it, legato with a slide.
    Mono,
    /// Up to eight voices, each its own resonance.
    Poly,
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
enum Shape {
    Sine,
    Triangle,
    Square,
    Saw,
    Random,
    Steps,
    Perlin,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
enum Polarity {
    Both,
    #[name = "Above"]
    Up,
    #[name = "Below"]
    Down,
}

/// What an LFO moves. The last eight are other LFOs' rate and depth.
#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
enum Target {
    Off,
    Volume,
    Colour,
    Width,
    Pan,
    #[name = "Equaliser"]
    Eq,
    #[name = "Low cut"]
    LowCut,
    #[name = "High cut"]
    HighCut,
    Resonance,
    #[name = "Pitch"]
    Pitch,
    Ring,
    Brightness,
    Detune,
    #[name = "Filter frequency"]
    FilterFreq,
    #[name = "Filter resonance"]
    FilterRes,
    Drive,
    #[name = "Distortion tone"]
    DistTone,
    #[name = "Distortion mix"]
    DistMix,
    Reverb,
    Room,
    Breath,
    #[name = "LFO 1 rate"]
    Lfo1Rate,
    #[name = "LFO 1 depth"]
    Lfo1Depth,
    #[name = "LFO 2 rate"]
    Lfo2Rate,
    #[name = "LFO 2 depth"]
    Lfo2Depth,
    #[name = "LFO 3 rate"]
    Lfo3Rate,
    #[name = "LFO 3 depth"]
    Lfo3Depth,
    #[name = "LFO 4 rate"]
    Lfo4Rate,
    #[name = "LFO 4 depth"]
    Lfo4Depth,
}
const TARGETS: usize = 29;

impl Target {
    /// The LFO whose rate (false) or depth (true) this target moves, if any.
    fn lfo(self) -> Option<(usize, bool)> {
        let i = self as usize;
        (i >= Target::Lfo1Rate as usize).then(|| ((i - Target::Lfo1Rate as usize) / 2, (i - Target::Lfo1Rate as usize) % 2 == 1))
    }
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

fn rate_text(v: f32) -> String {
    if v < 1.0 { format!("{:.1} s", 1.0 / v) } else { format!("{v:.2} Hz") }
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
    #[id = "\u{3}"] // eq band 0
    eq0: FloatParam,
    #[id = "\u{4}"] // eq band 1
    eq1: FloatParam,
    #[id = "\u{5}"] // eq band 2
    eq2: FloatParam,
    #[id = "\u{6}"] // eq band 3
    eq3: FloatParam,
    #[id = "\u{7}"] // eq band 4
    eq4: FloatParam,
    #[id = "\u{8}"] // eq band 5
    eq5: FloatParam,
    #[id = "\u{9}"] // eq band 6
    eq6: FloatParam,
    #[id = "\u{a}"] // eq band 7
    eq7: FloatParam,
    #[id = "\u{b}"] // eq band 8
    eq8: FloatParam,
    #[id = "\u{c}"] // eq band 9
    eq9: FloatParam,
    #[id = "\u{d}"] // low cut
    low_cut: FloatParam,
    #[id = "\u{e}"] // high cut
    high_cut: FloatParam,
    #[id = "\u{f}"] // resonance amount
    res_mix: FloatParam,
    #[id = "\u{10}"] // drone pitch
    res_pitch: FloatParam,
    #[id = "\u{11}"] // resonance ring
    sustain: FloatParam,
    #[id = "\u{12}"] // brightness
    bright: FloatParam,
    #[id = "\u{13}"] // detune
    detune: FloatParam,
    #[id = "\u{14}"] // notes: drone, mono, poly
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
    #[id = "\u{1d}"] // room
    reverb_size: FloatParam,
    #[id = "\u{1e}"] // distortion drive
    drive: FloatParam,
    #[id = "\u{1f}"] // pan
    pan: FloatParam,
    #[id = "\u{20}"] // filter type
    filter_mode: EnumParam<FilterMode>,
    #[id = "\u{21}"] // filter frequency
    filter_freq: FloatParam,
    #[id = "\u{22}"] // filter resonance
    filter_res: FloatParam,
    #[id = "\u{23}"] // distortion type
    dist_mode: EnumParam<DistMode>,
    #[id = "\u{24}"] // distortion tone
    dist_tone: FloatParam,
    #[id = "\u{25}"] // distortion mix
    dist_mix: FloatParam,
    #[id = "\u{26}"] // reverb damping
    reverb_damp: FloatParam,
    #[id = "\u{27}"] // reverb width
    reverb_width: FloatParam,
    #[id = "\u{28}"] // pre-delay
    reverb_predelay: FloatParam,
    #[id = "\u{29}"] // breath
    breath_depth: FloatParam,
    #[id = "\u{2a}"] // breath period
    breath_period: FloatParam,
    #[id = "\u{2b}"] // LFO 1 on
    lfo0_on: BoolParam,
    #[id = "\u{2c}"] // LFO 1 target
    lfo0_target: EnumParam<Target>,
    #[id = "\u{2d}"] // LFO 1 shape
    lfo0_shape: EnumParam<Shape>,
    #[id = "\u{2e}"] // LFO 1 rate
    lfo0_rate: FloatParam,
    #[id = "\u{2f}"] // LFO 1 depth
    lfo0_depth: FloatParam,
    #[id = "\u{30}"] // LFO 1 polarity
    lfo0_polarity: EnumParam<Polarity>,
    #[id = "\u{31}"] // LFO 1 walk
    lfo0_walk: FloatParam,
    #[id = "\u{32}"] // LFO 1 jitter
    lfo0_jitter: FloatParam,
    #[id = "\u{33}"] // LFO 1 glide
    lfo0_glide: FloatParam,
    #[id = "\u{34}"] // LFO 1 chance
    lfo0_chance: FloatParam,
    #[id = "\u{35}"] // LFO 2 on
    lfo1_on: BoolParam,
    #[id = "\u{36}"] // LFO 2 target
    lfo1_target: EnumParam<Target>,
    #[id = "\u{37}"] // LFO 2 shape
    lfo1_shape: EnumParam<Shape>,
    #[id = "\u{38}"] // LFO 2 rate
    lfo1_rate: FloatParam,
    #[id = "\u{39}"] // LFO 2 depth
    lfo1_depth: FloatParam,
    #[id = "\u{3a}"] // LFO 2 polarity
    lfo1_polarity: EnumParam<Polarity>,
    #[id = "\u{3b}"] // LFO 2 walk
    lfo1_walk: FloatParam,
    #[id = "\u{3c}"] // LFO 2 jitter
    lfo1_jitter: FloatParam,
    #[id = "\u{3d}"] // LFO 2 glide
    lfo1_glide: FloatParam,
    #[id = "\u{3e}"] // LFO 2 chance
    lfo1_chance: FloatParam,
    #[id = "\u{3f}"] // LFO 3 on
    lfo2_on: BoolParam,
    #[id = "\u{40}"] // LFO 3 target
    lfo2_target: EnumParam<Target>,
    #[id = "\u{41}"] // LFO 3 shape
    lfo2_shape: EnumParam<Shape>,
    #[id = "\u{42}"] // LFO 3 rate
    lfo2_rate: FloatParam,
    #[id = "\u{43}"] // LFO 3 depth
    lfo2_depth: FloatParam,
    #[id = "\u{44}"] // LFO 3 polarity
    lfo2_polarity: EnumParam<Polarity>,
    #[id = "\u{45}"] // LFO 3 walk
    lfo2_walk: FloatParam,
    #[id = "\u{46}"] // LFO 3 jitter
    lfo2_jitter: FloatParam,
    #[id = "\u{47}"] // LFO 3 glide
    lfo2_glide: FloatParam,
    #[id = "\u{48}"] // LFO 3 chance
    lfo2_chance: FloatParam,
    #[id = "\u{49}"] // LFO 4 on
    lfo3_on: BoolParam,
    #[id = "\u{4a}"] // LFO 4 target
    lfo3_target: EnumParam<Target>,
    #[id = "\u{4b}"] // LFO 4 shape
    lfo3_shape: EnumParam<Shape>,
    #[id = "\u{4c}"] // LFO 4 rate
    lfo3_rate: FloatParam,
    #[id = "\u{4d}"] // LFO 4 depth
    lfo3_depth: FloatParam,
    #[id = "\u{4e}"] // LFO 4 polarity
    lfo3_polarity: EnumParam<Polarity>,
    #[id = "\u{4f}"] // LFO 4 walk
    lfo3_walk: FloatParam,
    #[id = "\u{50}"] // LFO 4 jitter
    lfo3_jitter: FloatParam,
    #[id = "\u{51}"] // LFO 4 glide
    lfo3_glide: FloatParam,
    #[id = "\u{52}"] // LFO 4 chance
    lfo3_chance: FloatParam,
    #[id = "\u{53}"] // resonance chord
    chord: EnumParam<Chord>,
    #[id = "\u{54}"] // how many resonances
    res_count: IntParam,
    #[id = "\u{55}"] // tempo when the host gives none
    bpm: FloatParam,
    #[id = "\u{56}"] // LFO 1 synced to the tempo
    lfo0_sync: BoolParam,
    #[id = "\u{57}"] // LFO 2 synced
    lfo1_sync: BoolParam,
    #[id = "\u{58}"] // LFO 3 synced
    lfo2_sync: BoolParam,
    #[id = "\u{59}"] // LFO 4 synced
    lfo3_sync: BoolParam,
    #[id = "\u{5a}"] // MIDI transpose, semitones
    shift: FloatParam,
    #[id = "\u{5b}"] // Shepard climb: -1 falls fast .. 0 still .. 1 rises fast
    rise: FloatParam,
}

/// One LFO's parameters, borrowed together.
struct LfoParams<'a> {
    on: &'a BoolParam,
    target: &'a EnumParam<Target>,
    shape: &'a EnumParam<Shape>,
    rate: &'a FloatParam,
    depth: &'a FloatParam,
    polarity: &'a EnumParam<Polarity>,
    walk: &'a FloatParam,
    jitter: &'a FloatParam,
    glide: &'a FloatParam,
    chance: &'a FloatParam,
    sync: &'a BoolParam,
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
            res_pitch: hz("Drone pitch", 110.0, 27.5, 880.0),
            sustain: unit("Ring", 0.7),
            bright: unit("Brightness", 0.5),
            detune: unit("Detune", 0.15),
            // Silent until a note arrives; Drone plays on its own.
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
            drive: unit("Drive", 0.3),
            pan: FloatParam::new("Pan", 0.0, FloatRange::Linear { min: -1.0, max: 1.0 })
                .with_value_to_string(formatters::v2s_f32_panning())
                .with_string_to_value(formatters::s2v_f32_panning()),
            filter_mode: EnumParam::new("Filter", FilterMode::Off),
            filter_freq: hz("Filter frequency", 1200.0, 30.0, 18000.0),
            filter_res: unit("Filter resonance", 0.3),
            dist_mode: EnumParam::new("Distortion", DistMode::Off),
            dist_tone: hz("Distortion tone", 8000.0, 500.0, 20000.0),
            dist_mix: unit("Distortion mix", 1.0),
            reverb_damp: unit("Damping", 0.5),
            reverb_width: unit("Tail width", 1.0),
            reverb_predelay: FloatParam::new("Pre-delay", 20.0, FloatRange::Linear { min: 0.0, max: 200.0 })
                .with_unit(" ms")
                .with_step_size(1.0),
            breath_depth: unit("Breath", 0.0),
            breath_period: FloatParam::new("Breath period", 12.0, FloatRange::Skewed { min: 2.0, max: 50.0, factor: FloatRange::skew_factor(-1.0) })
                .with_unit(" s")
                .with_step_size(0.1),
            lfo0_on: BoolParam::new("LFO 1", false),
            lfo0_target: EnumParam::new("LFO 1 target", Target::Off),
            lfo0_shape: EnumParam::new("LFO 1 shape", Shape::Sine),
            lfo0_rate: FloatParam::new("LFO 1 rate", 0.2, FloatRange::Skewed { min: 0.01, max: 20.0, factor: FloatRange::skew_factor(-2.0) }).with_value_to_string(Arc::new(rate_text)),
            lfo0_depth: unit("LFO 1 depth", 0.3),
            lfo0_polarity: EnumParam::new("LFO 1 direction", Polarity::Both),
            lfo0_walk: unit("LFO 1 step", 1.0),
            lfo0_jitter: unit("LFO 1 irregularity", 0.0),
            lfo0_glide: unit("LFO 1 glide", 1.0),
            lfo0_chance: unit("LFO 1 chance", 1.0),
            lfo1_on: BoolParam::new("LFO 2", false),
            lfo1_target: EnumParam::new("LFO 2 target", Target::Off),
            lfo1_shape: EnumParam::new("LFO 2 shape", Shape::Sine),
            lfo1_rate: FloatParam::new("LFO 2 rate", 0.2, FloatRange::Skewed { min: 0.01, max: 20.0, factor: FloatRange::skew_factor(-2.0) }).with_value_to_string(Arc::new(rate_text)),
            lfo1_depth: unit("LFO 2 depth", 0.3),
            lfo1_polarity: EnumParam::new("LFO 2 direction", Polarity::Both),
            lfo1_walk: unit("LFO 2 step", 1.0),
            lfo1_jitter: unit("LFO 2 irregularity", 0.0),
            lfo1_glide: unit("LFO 2 glide", 1.0),
            lfo1_chance: unit("LFO 2 chance", 1.0),
            lfo2_on: BoolParam::new("LFO 3", false),
            lfo2_target: EnumParam::new("LFO 3 target", Target::Off),
            lfo2_shape: EnumParam::new("LFO 3 shape", Shape::Sine),
            lfo2_rate: FloatParam::new("LFO 3 rate", 0.2, FloatRange::Skewed { min: 0.01, max: 20.0, factor: FloatRange::skew_factor(-2.0) }).with_value_to_string(Arc::new(rate_text)),
            lfo2_depth: unit("LFO 3 depth", 0.3),
            lfo2_polarity: EnumParam::new("LFO 3 direction", Polarity::Both),
            lfo2_walk: unit("LFO 3 step", 1.0),
            lfo2_jitter: unit("LFO 3 irregularity", 0.0),
            lfo2_glide: unit("LFO 3 glide", 1.0),
            lfo2_chance: unit("LFO 3 chance", 1.0),
            lfo3_on: BoolParam::new("LFO 4", false),
            lfo3_target: EnumParam::new("LFO 4 target", Target::Off),
            lfo3_shape: EnumParam::new("LFO 4 shape", Shape::Sine),
            lfo3_rate: FloatParam::new("LFO 4 rate", 0.2, FloatRange::Skewed { min: 0.01, max: 20.0, factor: FloatRange::skew_factor(-2.0) }).with_value_to_string(Arc::new(rate_text)),
            lfo3_depth: unit("LFO 4 depth", 0.3),
            lfo3_polarity: EnumParam::new("LFO 4 direction", Polarity::Both),
            lfo3_walk: unit("LFO 4 step", 1.0),
            lfo3_jitter: unit("LFO 4 irregularity", 0.0),
            lfo3_glide: unit("LFO 4 glide", 1.0),
            lfo3_chance: unit("LFO 4 chance", 1.0),
            chord: EnumParam::new("Chord", Chord::Unison),
            res_count: IntParam::new("Resonances", 2, IntRange::Linear { min: 1, max: CHORD as i32 }),
            bpm: FloatParam::new("BPM", 120.0, FloatRange::Linear { min: 40.0, max: 240.0 })
                .with_step_size(1.0)
                .with_value_to_string(Arc::new(|v| format!("{v:.0}"))),
            lfo0_sync: BoolParam::new("LFO 1 sync", false),
            lfo1_sync: BoolParam::new("LFO 2 sync", false),
            lfo2_sync: BoolParam::new("LFO 3 sync", false),
            lfo3_sync: BoolParam::new("LFO 4 sync", false),
            shift: FloatParam::new("Transpose", 0.0, FloatRange::Linear { min: -24.0, max: 24.0 })
                .with_step_size(1.0)
                .with_value_to_string(Arc::new(|v| if v.abs() < 0.5 { "0 st".into() } else { format!("{v:+.0} st") })),
            rise: FloatParam::new("Rise", 0.5, FloatRange::Linear { min: -1.0, max: 1.0 })
                .with_value_to_string(Arc::new(|v| {
                    if v.abs() < 0.01 {
                        "still".into()
                    } else {
                        let s = 6.0 * 40f32.powf(1.0 - v.abs());
                        let t = if s < 90.0 { format!("{s:.0} s/oct") } else { format!("{:.1} min/oct", s / 60.0) };
                        format!("{} {t}", if v > 0.0 { "↑" } else { "↓" })
                    }
                })),
        }
    }
}

impl RumorParams {
    fn eq_params(&self) -> [&FloatParam; 10] {
        [&self.eq0, &self.eq1, &self.eq2, &self.eq3, &self.eq4, &self.eq5, &self.eq6, &self.eq7, &self.eq8, &self.eq9]
    }

    fn lfo(&self, k: usize) -> LfoParams<'_> {
        match k {
            0 => LfoParams { on: &self.lfo0_on, target: &self.lfo0_target, shape: &self.lfo0_shape, rate: &self.lfo0_rate, depth: &self.lfo0_depth, polarity: &self.lfo0_polarity, walk: &self.lfo0_walk, jitter: &self.lfo0_jitter, glide: &self.lfo0_glide, chance: &self.lfo0_chance, sync: &self.lfo0_sync },
            1 => LfoParams { on: &self.lfo1_on, target: &self.lfo1_target, shape: &self.lfo1_shape, rate: &self.lfo1_rate, depth: &self.lfo1_depth, polarity: &self.lfo1_polarity, walk: &self.lfo1_walk, jitter: &self.lfo1_jitter, glide: &self.lfo1_glide, chance: &self.lfo1_chance, sync: &self.lfo1_sync },
            2 => LfoParams { on: &self.lfo2_on, target: &self.lfo2_target, shape: &self.lfo2_shape, rate: &self.lfo2_rate, depth: &self.lfo2_depth, polarity: &self.lfo2_polarity, walk: &self.lfo2_walk, jitter: &self.lfo2_jitter, glide: &self.lfo2_glide, chance: &self.lfo2_chance, sync: &self.lfo2_sync },
            _ => LfoParams { on: &self.lfo3_on, target: &self.lfo3_target, shape: &self.lfo3_shape, rate: &self.lfo3_rate, depth: &self.lfo3_depth, polarity: &self.lfo3_polarity, walk: &self.lfo3_walk, jitter: &self.lfo3_jitter, glide: &self.lfo3_glide, chance: &self.lfo3_chance, sync: &self.lfo3_sync },
        }
    }
}

// ------------------------------------------------------------------ LFOs

#[inline]
fn xorshift(s: &mut u64) -> f32 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    ((*s >> 40) as f32 / (1u32 << 23) as f32) - 1.0
}

#[inline]
fn hash(i: i64, seed: u32) -> f32 {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (seed as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    ((x >> 40) as f32 / (1u64 << 23) as f32) - 1.0
}

/// Fractal Perlin noise in time, three octaves, about −1..1.
fn perlin(x: f64, seed: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0f32, 1.0f32, 1.0f64, 0.0f32);
    for o in 0..3u32 {
        let xo = x * freq + o as f64 * 13.17;
        let i = xo.floor();
        let f = (xo - i) as f32;
        let i = i as i64;
        let s = seed.wrapping_add(o * 977);
        let (a, b) = (hash(i, s) * f, hash(i + 1, s) * (f - 1.0));
        let fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        sum += amp * (a + (b - a) * fade) * 2.0;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    (sum / norm * 1.6).clamp(-1.0, 1.0)
}

/// One stream of a random LFO: steps from value to value, each step a cycle long
/// (or irregular), moving freely or by small walks, sometimes holding still.
#[derive(Clone, Copy, Default)]
struct Stream {
    started: bool,
    t: f32,
    dur: f32,
    prev: f32,
    next: f32,
}

impl Stream {
    fn advance(&mut self, rng: &mut u64, cycles: f32, smooth: bool, l: &LfoValues) -> f32 {
        if !self.started {
            self.started = true;
            self.dur = 1.0;
            self.prev = xorshift(rng);
            self.next = self.prev;
        }
        self.t += cycles / self.dur;
        while self.t >= 1.0 {
            self.t -= 1.0;
            self.dur = (1.0 + l.jitter * 0.9 * xorshift(rng)).max(0.1);
            self.prev = self.next;
            if (xorshift(rng) + 1.0) * 0.5 <= l.chance {
                let d = xorshift(rng);
                self.next = if l.walk >= 0.999 { d } else { reflect(self.next + d * l.walk * l.walk * 2.0) };
            }
        }
        if !smooth {
            return self.next;
        }
        let x = if l.glide <= 0.001 { 1.0 } else { (self.t / l.glide).min(1.0) };
        self.prev + (self.next - self.prev) * (0.5 - 0.5 * (PI * x).cos())
    }
}

fn reflect(mut v: f32) -> f32 {
    for _ in 0..4 {
        if v > 1.0 {
            v = 2.0 - v;
        } else if v < -1.0 {
            v = -2.0 - v;
        }
    }
    v.clamp(-1.0, 1.0)
}

/// One LFO's settings for a control stretch.
struct LfoValues {
    walk: f32,
    jitter: f32,
    glide: f32,
    chance: f32,
}

struct Lfo {
    phase: f64,
    streams: [Stream; 10],
    rng: u64,
}

/// The modulators' offsets for this stretch, in each target's normalized travel
/// (pitch in semitones). LFOs that move LFOs act a stretch later, as in the app.
/// Cycle lengths an LFO locks to, in beats, and how they read.
const DIVISIONS: [(f64, &str); 13] = [
    (0.25, "1/16"), (0.5, "1/8"), (0.75, "3/16"), (1.0, "1/4"), (1.5, "3/8"), (2.0, "1/2"), (3.0, "3/4"),
    (4.0, "1 bar"), (6.0, "1.5 bars"), (8.0, "2 bars"), (16.0, "4 bars"), (32.0, "8 bars"), (64.0, "16 bars"),
];

/// The division nearest (in ratio) to a free rate at this tempo.
fn division(rate_hz: f32, bpm: f64) -> (f64, &'static str) {
    let beats = bpm / 60.0 / (rate_hz.max(1e-4) as f64);
    *DIVISIONS
        .iter()
        .min_by(|a, b| (a.0 / beats).ln().abs().partial_cmp(&(b.0 / beats).ln().abs()).unwrap())
        .unwrap()
}

struct Mods {
    lfos: Vec<Lfo>,
    off: [f32; TARGETS],
    eq: [f32; 10],
    pitch: f32,
    rate_off: [f32; LFOS],
    depth_off: [f32; LFOS],
    /// Each LFO's latest output, for the window's scopes.
    out: [f32; LFOS],
}

impl Mods {
    fn new() -> Self {
        Mods {
            lfos: (0..LFOS)
                .map(|k| Lfo { phase: 0.0, streams: [Stream::default(); 10], rng: 0x9E37_79B9_7F4A_7C15 ^ ((k as u64 + 1) << 40) })
                .collect(),
            off: [0.0; TARGETS],
            eq: [0.0; 10],
            pitch: 0.0,
            rate_off: [0.0; LFOS],
            depth_off: [0.0; LFOS],
            out: [0.0; LFOS],
        }
    }

    #[cfg(test)]
    fn update(&mut self, p: &RumorParams, dt: f32) {
        self.update_at(p, dt, 120.0, None);
    }

    /// `beats` is the host's song position when it is playing: synced LFOs
    /// then lock their phase to it, so they land on the beat.
    fn update_at(&mut self, p: &RumorParams, dt: f32, bpm: f64, beats: Option<f64>) {
        self.off = [0.0; TARGETS];
        self.eq = [0.0; 10];
        self.pitch = 0.0;
        let (mut next_rate, mut next_depth) = ([0.0f32; LFOS], [0.0f32; LFOS]);
        for k in 0..LFOS {
            let l = p.lfo(k);
            let target = l.target.value();
            if !l.on.value() || target == Target::Off {
                self.out[k] = 0.0;
                continue;
            }
            // Rate offsets are in octaves: full depth moves a rate three octaves each way.
            let synced = l.sync.value();
            let base = if synced { (bpm / 60.0 / division(l.rate.value(), bpm).0) as f32 } else { l.rate.value() };
            let rate = (base * (self.rate_off[k] * 3.0).exp2()).clamp(0.002, 40.0);
            let depth = (l.depth.value() + self.depth_off[k]).clamp(0.0, 1.0);
            let shape = l.shape.value();
            let values = LfoValues { walk: l.walk.value(), jitter: l.jitter.value(), glide: l.glide.value(), chance: l.chance.value() };
            let lfo = &mut self.lfos[k];
            lfo.phase = match beats {
                Some(b) if synced && self.rate_off[k] == 0.0 => b / division(l.rate.value(), bpm).0,
                _ => (lfo.phase + (rate * dt) as f64) % 1.0e6,
            };
            let channels = if target == Target::Eq { 10 } else { 1 };
            for c in 0..channels {
                let spread = c as f64 * 0.137;
                let ph = lfo.phase + spread;
                let x = (ph - ph.floor()) as f32;
                let v = match shape {
                    Shape::Sine => (2.0 * PI * x).sin(),
                    Shape::Triangle => 1.0 - 4.0 * (x - 0.5).abs(),
                    Shape::Square => if x < 0.5 { 1.0 } else { -1.0 },
                    Shape::Saw => 2.0 * x - 1.0,
                    Shape::Random => lfo.streams[c].advance(&mut lfo.rng, rate * dt, true, &values),
                    Shape::Steps => lfo.streams[c].advance(&mut lfo.rng, rate * dt, false, &values),
                    Shape::Perlin => perlin(ph, 7919 * (k as u32 + 1) + c as u32 * 31),
                };
                let v = match l.polarity.value() {
                    Polarity::Both => v,
                    Polarity::Up => (v + 1.0) * 0.5,
                    Polarity::Down => -(v + 1.0) * 0.5,
                };
                if c == 0 {
                    self.out[k] = v;
                }
                match (target, target.lfo()) {
                    (Target::Eq, _) => self.eq[c] += depth * v * 0.5,
                    (Target::Pitch, _) => self.pitch += depth * v * 12.0,
                    (_, Some((j, false))) if j != k => next_rate[j] += depth * v,
                    (_, Some((j, true))) if j != k => next_depth[j] += depth * v * 0.5,
                    (_, Some(_)) => {}
                    _ => self.off[target as usize] += depth * v * 0.5,
                }
            }
        }
        self.rate_off = next_rate;
        self.depth_off = next_depth;
    }

    /// A parameter's value moved by the modulators aimed at `target`.
    fn value(&self, param: &FloatParam, target: Target) -> f32 {
        let off = self.off[target as usize];
        if off == 0.0 {
            param.value()
        } else {
            param.preview_plain((param.unmodulated_normalized_value() + off).clamp(0.0, 1.0))
        }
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

/// Control values for one stretch of `CONTROL` samples.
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
    /// With notes, the plain noise follows the loudest voice too.
    gated: bool,
    /// The Volume knob alone (the leveller leaves it out).
    knob: f32,
    /// A note is held past its attack (or the drone sounds): the leveller learns.
    steady: bool,
}

/// Evens out the average loudness of different sounds: it measures the output
/// slowly (a few seconds, so rhythms, volume LFOs and attacks stay as they are)
/// while notes are held, leaves the Volume knob out, and moves the gain gently.
struct Leveller {
    ms: f32,
    gain: f32,
    learn: f32,
    follow: f32,
}

/// The level every sound is brought to (mean square), the default sound's own.
const LEVEL: f32 = 0.015;

impl Leveller {
    fn new(sr: f32) -> Self {
        Leveller { ms: LEVEL, gain: 1.0, learn: 1.0 / (3.0 * sr), follow: 1.0 / (1.0 * sr) }
    }

    #[inline]
    fn next(&mut self, l: f32, r: f32, knob: f32, steady: bool) -> f32 {
        if steady {
            let e = (l * l + r * r) * 0.5 / (knob * knob).max(1e-8);
            self.ms += (e - self.ms) * self.learn;
        }
        let target = (LEVEL / self.ms.max(1e-9)).sqrt().clamp(0.1, 4.0);
        self.gain += (target - self.gain) * self.follow;
        self.gain
    }
}

struct Engine {
    sr: f32,
    mods: Mods,
    /// Tempo in use and the host's song position (beats) while it plays.
    bpm: f64,
    beats: Option<f64>,
    src: [Source; 2],
    eq: [[Biquad; 10]; 2],
    eq_set: [f32; 10],
    eq_on: [bool; 10],
    hp: [Biquad; 2],
    lp: [Biquad; 2],
    cuts: (f32, f32),
    voices: Vec<Voice>,
    res_g: f32,
    /// Resonances sounding in each voice.
    res_n: usize,
    /// The note each key is sounding as (after Transpose).
    keys_as: [u8; 128],
    /// Each comb's weight (the Shepard bell), the Shepard climb 0..1, and whether it is on.
    res_w: [f32; COMBS],
    climb: f32,
    shepard: bool,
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
    volume: Glide,
    level: Leveller,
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
    held: [u8; HELD],
    n_held: usize,
}

impl Engine {
    fn new(sr: f32) -> Self {
        Engine {
            sr,
            mods: Mods::new(),
            bpm: 120.0,
            beats: None,
            src: [Source::new(0x9E37_79B9_7F4A_7C15), Source::new(0xD1B5_4A32_D192_ED03)],
            eq: [[Biquad::default(); 10]; 2],
            eq_set: [f32::NAN; 10],
            eq_on: [false; 10],
            hp: [Biquad::default(); 2],
            lp: [Biquad::default(); 2],
            cuts: (f32::NAN, f32::NAN),
            voices: (0..POLY).map(|i| Voice::new(sr, i)).collect(),
            res_g: 0.99,
            res_n: 2,
            keys_as: std::array::from_fn(|k| k as u8),
            res_w: [1.0; COMBS],
            climb: 0.0,
            shepard: false,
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
            level: Leveller::new(sr),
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

    /// A key from MIDI or the window: transposed, and remembered so its release
    /// finds the same note even if Transpose moved in between.
    fn key_on(&mut self, p: &RumorParams, key: u8, velocity: f32) {
        let note = (key as i32 + p.shift.value().round() as i32).clamp(0, 127) as u8;
        self.keys_as[key as usize & 127] = note;
        self.note_on(p, note, velocity);
    }

    fn key_off(&mut self, p: &RumorParams, key: u8) {
        let note = self.keys_as[key as usize & 127];
        self.note_off(p, note);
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

    /// Advance the modulators, read the parameters, retune what changed, and
    /// return this stretch's targets.
    fn control(&mut self, p: &RumorParams) -> Control {
        let sr = self.sr;
        let dt = CONTROL as f32 / sr;
        self.mods.update_at(p, dt, self.bpm, self.beats);
        if let Some(b) = self.beats.as_mut() {
            *b += self.bpm / 60.0 * dt as f64;
        }
        let m = &self.mods;

        // Equaliser: only bands away from 0 dB run at all.
        for (i, param) in p.eq_params().iter().enumerate() {
            let db = if m.eq[i] == 0.0 {
                param.value()
            } else {
                param.preview_plain((param.unmodulated_normalized_value() + m.eq[i]).clamp(0.0, 1.0))
            };
            if db != self.eq_set[i] {
                self.eq_set[i] = db;
                let c = Coefs::peaking(sr, EQ_FREQS[i], EQ_Q, db);
                self.eq[0][i].c = c;
                self.eq[1][i].c = c;
                self.eq_on[i] = db.abs() > 0.01;
            }
        }
        let cuts = (m.value(&p.low_cut, Target::LowCut), m.value(&p.high_cut, Target::HighCut));
        if cuts != self.cuts {
            self.cuts = cuts;
            let hp = Coefs::highpass(sr, cuts.0.clamp(10.0, 2000.0));
            let lp = if cuts.1 >= 19_900.0 { Coefs::identity() } else { Coefs::lowpass(sr, cuts.1.max(200.0)) };
            for c in 0..2 {
                self.hp[c].c = hp;
                self.lp[c].c = lp;
            }
        }

        // Voices. With notes off, voice 0 is a drone at the Drone pitch.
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
        let det = m.value(&p.detune, Target::Detune);
        let bend = m.pitch;
        let chord = p.chord.value();
        let shepard = chord == Chord::Shepard;
        if shepard != self.shepard {
            // Between chords and the Shepard tone the combs mean other notes: start clean.
            self.shepard = shepard;
            self.climb = 0.0;
            self.voices.iter_mut().for_each(|v| v.combs.iter_mut().flatten().for_each(CombVoice::clear));
        }
        let glide = 1.0 - (-1.0 / (0.004 * sr)).exp();
        if shepard {
            // Six octaves of each note, all gliding the same way; a bell over
            // log-frequency fades the top one out as a new one fades in at the
            // bottom, so the climb never ends. From one octave every four
            // minutes up to one every six seconds.
            let rise = p.rise.value();
            if rise.abs() > 0.01 {
                self.climb += rise.signum() * dt / (6.0 * 40f32.powf(1.0 - rise.abs()));
            }
            // Wrapping round: each comb now plays what its neighbour played.
            let turn = if self.climb >= 1.0 { 1 } else if self.climb < 0.0 { -1 } else { 0 };
            self.climb -= turn as f32;
            for v in self.voices.iter_mut() {
                for ch in v.combs.iter_mut() {
                    if turn > 0 {
                        ch.rotate_right(1);
                        ch[0].clear();
                    } else if turn < 0 {
                        ch.rotate_left(1);
                        ch[COMBS - 1].clear();
                    }
                }
            }
            for k in 0..COMBS {
                let x = (k as f32 + self.climb) / COMBS as f32;
                self.res_w[k] = (PI * x).sin().powi(2) * 0.6;
            }
            self.res_n = COMBS;
        } else {
            self.res_w = [1.0; COMBS];
            self.res_n = (p.res_count.value() as usize).clamp(1, CHORD);
        }
        let notes = chord.notes();
        for v in self.voices.iter_mut().filter(|v| v.sounding()) {
            v.pitch += (v.target - v.pitch) * step;
            let root = 440.0 * ((v.pitch + bend - 69.0) / 12.0).exp2();
            for (c, combs) in v.combs.iter_mut().enumerate() {
                let side = if c == 0 { 4.0 } else { -4.0 };
                for (k, comb) in combs.iter_mut().enumerate() {
                    let cents = if shepard {
                        1200.0 * (k as f32 + self.climb - 2.0) + det * side
                    } else if k < CHORD {
                        notes[k] * 100.0 + det * (14.0 * [-1.0, 1.0, -0.5, 0.5][k] + side)
                    } else {
                        continue;
                    };
                    let f = root * (cents / 1200.0).exp2();
                    comb.retarget(sr / f.clamp(14.0, sr * 0.25), glide);
                }
            }
        }
        self.res_g = 1.0 - 10f32.powf(-1.0 - 2.6 * m.value(&p.sustain, Target::Ring));
        self.res_b = 0.08 + 0.92 * m.value(&p.bright, Target::Brightness).powf(1.5);

        let filt_mode = p.filter_mode.value();
        let filt = (m.value(&p.filter_freq, Target::FilterFreq), m.value(&p.filter_res, Target::FilterRes));
        if filt != self.filt_set {
            self.filt_set = filt;
            for s in self.svf.iter_mut() {
                s.set(sr, filt.0, filt.1);
            }
        }
        let dist_mode = p.dist_mode.value();
        let tone = m.value(&p.dist_tone, Target::DistTone);
        if tone != self.tone_set {
            self.tone_set = tone;
            let c = if tone >= 19_500.0 { Coefs::identity() } else { Coefs::lowpass(sr, tone.clamp(300.0, 20000.0)) };
            self.tone[0].c = c;
            self.tone[1].c = c;
        }
        let drive = m.value(&p.drive, Target::Drive);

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

        Control {
            volume: m.value(&p.volume, Target::Volume) * 1.6,
            colour: m.value(&p.colour, Target::Colour),
            width: m.value(&p.width, Target::Width),
            pan: m.value(&p.pan, Target::Pan),
            res: m.value(&p.res_mix, Target::Resonance),
            filt: if filt_mode == FilterMode::Off { 0.0 } else { 1.0 },
            filt_mode,
            dist: if dist_mode == DistMode::Off { 0.0 } else { m.value(&p.dist_mix, Target::DistMix) },
            dist_mode,
            pre: 1.0 + drive * drive * 30.0,
            drive,
            reverb: m.value(&p.reverb_mix, Target::Reverb),
            size: m.value(&p.reverb_size, Target::Room),
            damp: p.reverb_damp.value(),
            rev_width: p.reverb_width.value(),
            predelay: p.reverb_predelay.value(),
            breath: m.value(&p.breath_depth, Target::Breath),
            breath_inc: 1.0 / (p.breath_period.value() * sr),
            env,
            gated: mode != NoteMode::Off,
            knob: p.volume.value() * 1.6,
            steady: mode == NoteMode::Off || self.voices.iter().any(|v| matches!(v.stage, Stage::Hold | Stage::Decay)),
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
        let (g_loop, bright, e_in, n, w) = (self.res_g, self.res_b, l * l + r * r, self.res_n, self.res_w);
        for v in self.voices.iter_mut().filter(|v| v.sounding()) {
            let env = v.envelope(&c.env) * v.velocity;
            loudest = loudest.max(env);
            sum += env;
            if mix <= 0.0005 {
                continue;
            }
            let (mut vl, mut vr) = (0.0, 0.0);
            for k in 0..n {
                vl += w[k] * v.combs[0][k].process(l, g_loop, bright);
                vr += w[k] * v.combs[1][k].process(r, g_loop, bright);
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

        // Equal-power balance and volume.
        let th = (self.pan.next(c.pan) + 1.0) * FRAC_PI_4;
        let vol = self.volume.next(c.volume);
        let (l, r) = (l * th.cos() * SQRT_2 * vol, r * th.sin() * SQRT_2 * vol);
        let g = self.level.next(l, r, c.knob, c.steady);
        (soft_clip(l * g), soft_clip(r * g))
    }
}

// ------------------------------------------------------------------ window

const WIDTH: f32 = 1010.0;
const HEIGHT: f32 = 900.0;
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
    v.window_fill = egui::Color32::WHITE;
    v.override_text_color = Some(INK);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.bg_fill = egui::Color32::WHITE;
        w.weak_bg_fill = egui::Color32::WHITE;
        w.bg_stroke = egui::Stroke::new(1.0, FAINT);
        w.fg_stroke = egui::Stroke::new(1.0, INK);
        w.corner_radius = egui::CornerRadius::ZERO;
    }
    v.selection.bg_fill = FAINT;
    ctx.set_visuals(v);
}

/// Small spaced capitals, the app's labels.
fn caps(text: &str) -> String {
    text.to_uppercase().chars().flat_map(|c| [c, '\u{2009}']).collect()
}

fn bold(text: &str) -> egui::RichText {
    egui::RichText::new(caps(text)).size(9.0).family(egui::FontFamily::Name("bold".into()))
}

fn value_text(painter: &egui::Painter, pos: egui::Pos2, text: &str) {
    painter.text(pos, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(10.0), INK);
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

fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

/// A round knob: a ring and a pointer, label above, value below.
fn knob<P: Param>(ui: &mut egui::Ui, setter: &ParamSetter, param: &P, label: &str, radius: f32) {
    let size = egui::vec2((radius * 2.0 + 26.0).max(56.0), radius * 2.0 + 38.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    drag(&response, setter, param, 0.006);
    let painter = ui.painter_at(rect);
    let label_colour = if response.hovered() || response.dragged() { INK } else { GREY };
    painter.text(egui::pos2(rect.center().x, rect.top() + 6.0), egui::Align2::CENTER_CENTER, caps(label), egui::FontId::proportional(8.0), label_colour);
    let centre = egui::pos2(rect.center().x, rect.top() + 17.0 + radius);
    painter.circle_stroke(centre, radius, egui::Stroke::new(1.0, INK));
    let a = (-135.0f32 + 270.0 * param.unmodulated_normalized_value()).to_radians();
    let dir = egui::vec2(a.sin(), -a.cos());
    painter.line_segment([centre + dir * radius * 0.45, centre + dir * radius], egui::Stroke::new(1.0, INK));
    value_text(&painter, egui::pos2(rect.center().x, rect.bottom() - 8.0), &param.to_string());
}

/// The equaliser: ten vertical faders on a shared zero line, like the app's console.
fn equaliser(ui: &mut egui::Ui, setter: &ParamSetter, p: &RumorParams) {
    let (w, h) = (36.0, 120.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, param) in p.eq_params().iter().enumerate() {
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

/// Mutually exclusive words, the chosen one underlined.
fn words<T: Enum + PartialEq + Copy + Send + Sync + 'static>(ui: &mut egui::Ui, setter: &ParamSetter, param: &EnumParam<T>, options: &[(T, &str)]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 9.0;
        for &(value, name) in options {
            let on = param.value() == value;
            let text = egui::RichText::new(caps(name)).size(8.5).color(if on { INK } else { GREY });
            if ui.add(egui::Label::new(if on { text.underline() } else { text }).sense(egui::Sense::click())).clicked() {
                set(setter, param, value);
            }
        }
    });
}

fn toggle(ui: &mut egui::Ui, setter: &ParamSetter, param: &BoolParam, name: &str) {
    let on = param.value();
    let label = format!("{name} {}", if on { "on" } else { "off" });
    let text = egui::RichText::new(caps(&label)).size(8.5).color(if on { INK } else { GREY });
    if ui.add(egui::Label::new(if on { text.underline() } else { text }).sense(egui::Sense::click())).clicked() {
        set(setter, param, !on);
    }
}

/// How many resonances ring on each note: 1 2 3 4.
fn count(ui: &mut egui::Ui, setter: &ParamSetter, param: &IntParam) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 9.0;
        ui.label(egui::RichText::new(caps("Resonances")).size(8.5).color(GREY));
        for n in 1..=CHORD as i32 {
            let on = param.value() == n;
            let text = egui::RichText::new(n.to_string()).size(8.5).color(if on { INK } else { GREY });
            if ui.add(egui::Label::new(if on { text.underline() } else { text }).sense(egui::Sense::click())).clicked() {
                set(setter, param, n);
            }
        }
    });
}

fn link(ui: &mut egui::Ui, name: &str) -> bool {
    ui.add(egui::Label::new(egui::RichText::new(caps(name)).size(8.5).underline()).sense(egui::Sense::click())).clicked()
}

/// A titled group: words on top, knobs in a row.
fn group(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.label(bold(title));
        ui.add_space(2.0);
        body(ui);
    });
}

fn row(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        body(ui);
    });
}

fn rule(ui: &mut egui::Ui) {
    ui.add_space(6.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment([egui::pos2(r.left(), r.top()), egui::pos2(r.right(), r.top())], egui::Stroke::new(1.0, FAINT));
    ui.add_space(8.0);
}

// ------------------------------------------------------------------ playing from the window

/// What the window's keyboard is doing: the note under the mouse, the computer
/// keys held down, and the octave they play in.
struct Play {
    mouse: Option<u8>,
    held: Vec<(egui::Key, u8)>,
    octave: i32,
    /// The last seconds of each LFO, for its scope.
    traces: [VecDeque<f32>; LFOS],
    sampled: std::time::Instant,
    /// The preset library: the name being typed, the one loaded, the list.
    preset_name: String,
    preset: String,
    presets: Vec<String>,
}

impl Default for Play {
    fn default() -> Self {
        Play {
            mouse: None,
            held: Vec::new(),
            octave: 3,
            traces: Default::default(),
            sampled: std::time::Instant::now(),
            preset_name: String::new(),
            preset: String::new(),
            presets: presets::list(),
        }
    }
}

impl Play {
    fn lowest(&self) -> u8 {
        (12 * (self.octave + 1)).clamp(0, 108) as u8
    }
    fn sounding(&self, note: u8) -> bool {
        self.mouse == Some(note) || self.held.iter().any(|(_, n)| *n == note)
    }
}

/// The computer keyboard as a piano, as in most DAWs: A W S E D F T G Y H U J K O L P,
/// with Z and X for an octave down and up.
const KEYMAP: [(egui::Key, u8); 16] = [
    (egui::Key::A, 0),
    (egui::Key::W, 1),
    (egui::Key::S, 2),
    (egui::Key::E, 3),
    (egui::Key::D, 4),
    (egui::Key::F, 5),
    (egui::Key::T, 6),
    (egui::Key::G, 7),
    (egui::Key::Y, 8),
    (egui::Key::H, 9),
    (egui::Key::U, 10),
    (egui::Key::J, 11),
    (egui::Key::K, 12),
    (egui::Key::O, 13),
    (egui::Key::L, 14),
    (egui::Key::P, 15),
];

/// Hosts like Carla keep the keyboard on their own window, so a click inside
/// Rumor's window makes Rumor's view the first responder: from then on the
/// computer keys reach it.
#[cfg(target_os = "macos")]
fn take_keyboard() {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    use std::ffi::CStr;
    unsafe fn find(view: *mut Object) -> *mut Object {
        let class = objc::runtime::object_getClass(view);
        let name = CStr::from_ptr(objc::runtime::class_getName(class)).to_string_lossy();
        if name.starts_with("BaseviewNSView") {
            return view;
        }
        let subviews: *mut Object = msg_send![view, subviews];
        let n: usize = msg_send![subviews, count];
        for i in 0..n {
            let found = find(msg_send![subviews, objectAtIndex: i]);
            if !found.is_null() {
                return found;
            }
        }
        std::ptr::null_mut()
    }
    unsafe {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let window: *mut Object = msg_send![app, keyWindow];
        if window.is_null() {
            return;
        }
        let content: *mut Object = msg_send![window, contentView];
        if content.is_null() {
            return;
        }
        let view = find(content);
        let current: *mut Object = msg_send![window, firstResponder];
        if !view.is_null() && current != view {
            let _: bool = msg_send![window, makeFirstResponder: view];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn take_keyboard() {}

fn computer_keys(ctx: &egui::Context, keys: &Keys, play: &mut Play) {
    if ctx.input(|i| i.pointer.any_pressed()) {
        take_keyboard();
    }
    if ctx.wants_keyboard_input() {
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    for event in events {
        let egui::Event::Key { key, pressed, repeat, .. } = event else { continue };
        if repeat {
            continue;
        }
        if pressed && key == egui::Key::Z {
            play.octave = (play.octave - 1).max(0);
        } else if pressed && key == egui::Key::X {
            play.octave = (play.octave + 1).min(7);
        } else if let Some(&(_, step)) = KEYMAP.iter().find(|(k, _)| *k == key) {
            if pressed {
                if !play.held.iter().any(|(k, _)| *k == key) {
                    let note = play.lowest().saturating_add(step).min(127);
                    play.held.push((key, note));
                    keys.send(note, true);
                }
            } else if let Some(i) = play.held.iter().position(|(k, _)| *k == key) {
                let (_, note) = play.held.remove(i);
                keys.send(note, false);
            }
        }
    }
}

/// Two octaves of keys to play with the mouse; drag across them for a glissando.
fn piano(ui: &mut egui::Ui, keys: &Keys, play: &mut Play) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        ui.label(bold("Play"));
        ui.label(egui::RichText::new(caps(&format!("keys A to K · Z X octave · C{}", play.octave))).size(8.5).color(GREY));
    });
    ui.add_space(4.0);
    let (white_w, white_h) = (27.0, 64.0);
    let whites = 15;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(white_w * whites as f32, white_h), egui::Sense::click_and_drag());
    let painter = ui.painter_at(rect.expand(1.0));
    let low = play.lowest();
    // Semitone of each white key within an octave, and which whites have a black key after them.
    const WHITE: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
    let white_note = |i: usize| low + 12 * (i / 7) as u8 + WHITE[i % 7];
    let has_black = |i: usize| matches!(i % 7, 0 | 1 | 3 | 4 | 5);
    let black_rect = |i: usize| {
        let x = rect.left() + (i + 1) as f32 * white_w - white_w * 0.3;
        egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(white_w * 0.6, white_h * 0.6))
    };
    for i in 0..whites {
        let r = egui::Rect::from_min_size(egui::pos2(rect.left() + i as f32 * white_w, rect.top()), egui::vec2(white_w, white_h));
        let fill = if play.sounding(white_note(i)) { FAINT } else { egui::Color32::WHITE };
        painter.rect(r, 0.0, fill, egui::Stroke::new(1.0, INK), egui::StrokeKind::Inside);
    }
    for i in 0..whites - 1 {
        if has_black(i) {
            let note = white_note(i) + 1;
            let fill = if play.sounding(note) { GREY } else { INK };
            painter.rect_filled(black_rect(i), 0.0, fill);
        }
    }
    // Which key is under the pointer: black keys sit on top.
    let under = response.interact_pointer_pos().filter(|p| rect.contains(*p)).map(|p| {
        (0..whites - 1)
            .find(|&i| has_black(i) && black_rect(i).contains(p))
            .map(|i| white_note(i) + 1)
            .unwrap_or_else(|| white_note((((p.x - rect.left()) / white_w) as usize).min(whites - 1)))
    });
    let down = response.is_pointer_button_down_on() || response.dragged();
    let now = if down { under } else { None };
    if now != play.mouse {
        if let Some(old) = play.mouse {
            keys.send(old, false);
        }
        if let Some(new) = now {
            keys.send(new, true);
        }
        play.mouse = now;
    }
}

const SHAPES: [(Shape, &str); 7] = [
    (Shape::Sine, "Sine"),
    (Shape::Triangle, "Tri"),
    (Shape::Square, "Square"),
    (Shape::Saw, "Saw"),
    (Shape::Random, "Random"),
    (Shape::Steps, "Steps"),
    (Shape::Perlin, "Perlin"),
];

/// One LFO: on/off, what it moves, its shape, speed and depth, and for the
/// random shapes the character of their randomness.
fn lfo_card(ui: &mut egui::Ui, setter: &ParamSetter, p: &RumorParams, k: usize, trace: &VecDeque<f32>, keys: &Keys) {
    let l = p.lfo(k);
    ui.vertical(|ui| {
        ui.set_width(232.0);
        ui.horizontal(|ui| {
            ui.label(bold(&format!("LFO {}", k + 1)));
            toggle(ui, setter, l.on, "");
            toggle(ui, setter, l.sync, "Sync");
            if l.sync.value() {
                let host = f32::from_bits(keys.host_bpm.load(Ordering::Relaxed));
                let bpm = if host > 0.0 { host as f64 } else { p.bpm.value() as f64 };
                ui.label(egui::RichText::new(division(l.rate.value(), bpm).1).size(8.5).color(INK));
            }
        });
        scope(ui, trace, l.on.value() && l.target.value() != Target::Off);
        let current = l.target.value();
        egui::ComboBox::from_id_salt(("target", k))
            .width(200.0)
            .selected_text(egui::RichText::new(Target::variants()[current.to_index()]).size(11.0))
            .show_ui(ui, |ui| {
                for (i, name) in Target::variants().iter().enumerate() {
                    let t = Target::from_index(i);
                    if t.lfo().is_some_and(|(j, _)| j == k) {
                        continue;
                    }
                    if ui.selectable_label(t == current, *name).clicked() {
                        set(setter, l.target, t);
                        if t != Target::Off && !l.on.value() {
                            set(setter, l.on, true);
                        }
                    }
                }
            });
        ui.add_space(2.0);
        words(ui, setter, l.shape, &SHAPES);
        words(ui, setter, l.polarity, &[(Polarity::Both, "Both"), (Polarity::Up, "Above"), (Polarity::Down, "Below")]);
        row(ui, |ui| {
            knob(ui, setter, l.rate, "Rate", 13.0);
            knob(ui, setter, l.depth, "Depth", 13.0);
            if matches!(l.shape.value(), Shape::Random | Shape::Steps) {
                knob(ui, setter, l.walk, "Step", 13.0);
                knob(ui, setter, l.jitter, "Irregular", 13.0);
            }
        });
        if matches!(l.shape.value(), Shape::Random | Shape::Steps) {
            row(ui, |ui| {
                if l.shape.value() == Shape::Random {
                    knob(ui, setter, l.glide, "Glide", 13.0);
                }
                knob(ui, setter, l.chance, "Chance", 13.0);
            });
        }
    });
}

/// Small dice for the window: the randomizer runs on the window's thread.
struct Dice(u64);

impl Dice {
    fn new() -> Self {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Dice(t | 1)
    }
    fn unit(&mut self) -> f32 {
        (xorshift(&mut self.0) + 1.0) * 0.5
    }
    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
    fn log_between(&mut self, a: f32, b: f32) -> f32 {
        a * (b / a).powf(self.unit())
    }
    fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[((self.unit() * xs.len() as f32) as usize).min(xs.len() - 1)]
    }
}

/// A musical movement: what it moves, the shapes that suit it, its speed and depth.
struct Gesture {
    target: Target,
    shapes: &'static [Shape],
    rate: (f32, f32),
    depth: (f32, f32),
    polarity: Polarity,
}

const fn g(target: Target, shapes: &'static [Shape], rate: (f32, f32), depth: (f32, f32), polarity: Polarity) -> Gesture {
    Gesture { target, shapes, rate, depth, polarity }
}

const GESTURES: [Gesture; 17] = [
    g(Target::Pitch, &[Shape::Perlin, Shape::Random], (0.03, 0.3), (0.03, 0.12), Polarity::Both),
    g(Target::Pitch, &[Shape::Steps], (0.2, 3.0), (0.05, 0.2), Polarity::Both),
    g(Target::FilterFreq, &[Shape::Perlin, Shape::Random, Shape::Sine], (0.03, 0.4), (0.15, 0.45), Polarity::Both),
    g(Target::FilterFreq, &[Shape::Sine, Shape::Triangle, Shape::Saw], (1.5, 7.0), (0.08, 0.25), Polarity::Both),
    g(Target::Volume, &[Shape::Sine, Shape::Triangle], (2.0, 9.0), (0.15, 0.45), Polarity::Down),
    g(Target::Volume, &[Shape::Square, Shape::Saw, Shape::Steps], (0.4, 4.0), (0.25, 0.6), Polarity::Down),
    g(Target::Pan, &[Shape::Sine, Shape::Perlin], (0.03, 0.5), (0.2, 0.6), Polarity::Both),
    g(Target::Pan, &[Shape::Sine, Shape::Square, Shape::Triangle], (1.5, 6.0), (0.2, 0.5), Polarity::Both),
    g(Target::Eq, &[Shape::Perlin, Shape::Perlin, Shape::Random, Shape::Steps], (0.05, 1.0), (0.15, 0.45), Polarity::Both),
    g(Target::Colour, &[Shape::Perlin, Shape::Random, Shape::Sine], (0.03, 0.5), (0.2, 0.6), Polarity::Both),
    g(Target::Brightness, &[Shape::Perlin, Shape::Random, Shape::Sine], (0.05, 0.6), (0.2, 0.6), Polarity::Both),
    g(Target::Ring, &[Shape::Perlin, Shape::Random], (0.05, 0.5), (0.2, 0.5), Polarity::Both),
    g(Target::Detune, &[Shape::Perlin], (0.05, 0.5), (0.2, 0.6), Polarity::Both),
    g(Target::Drive, &[Shape::Perlin, Shape::Random, Shape::Sine, Shape::Steps], (0.05, 2.0), (0.2, 0.5), Polarity::Both),
    g(Target::Reverb, &[Shape::Perlin, Shape::Random], (0.03, 0.3), (0.15, 0.4), Polarity::Both),
    g(Target::Breath, &[Shape::Perlin], (0.03, 0.2), (0.2, 0.6), Polarity::Up),
    g(Target::Width, &[Shape::Perlin], (0.05, 0.5), (0.2, 0.5), Polarity::Both),
];

/// Roll new LFOs: two to four musical movements, random characters for the random
/// shapes, and sometimes one more LFO that moves another's speed or depth.
fn randomize(setter: &ParamSetter, p: &RumorParams) {
    let mut d = Dice::new();
    let count = 2 + (d.unit() * 3.0) as usize;
    let mut used: Vec<usize> = Vec::new();
    let mut slot = 0;
    while slot < count.min(LFOS) {
        let i = (d.unit() * GESTURES.len() as f32) as usize % GESTURES.len();
        if used.contains(&i) {
            continue;
        }
        used.push(i);
        let gst = &GESTURES[i];
        let l = p.lfo(slot);
        let shape = d.pick(gst.shapes);
        set(setter, l.on, true);
        set(setter, l.target, gst.target);
        set(setter, l.shape, shape);
        set(setter, l.rate, d.log_between(gst.rate.0, gst.rate.1));
        let depth = d.between(gst.depth.0, gst.depth.1);
        set(setter, l.depth, depth);
        set(setter, l.polarity, gst.polarity);
        set(setter, l.walk, if d.chance(0.5) { 1.0 } else { d.between(0.2, 0.6) });
        set(setter, l.jitter, if d.chance(0.5) { 0.0 } else { d.between(0.1, 0.5) });
        set(setter, l.glide, d.between(0.4, 1.0));
        set(setter, l.chance, d.between(0.6, 1.0));
        // A strong movement of the volume is a rhythm: it locks to the tempo.
        set(setter, l.sync, gst.target == Target::Volume && depth >= 0.3);
        // A movement needs its effect switched on to be heard.
        if gst.target == Target::FilterFreq && p.filter_mode.value() == FilterMode::Off {
            set(setter, &p.filter_mode, d.pick(&[FilterMode::Lp, FilterMode::Lp, FilterMode::Bp]));
        }
        if gst.target == Target::Drive && p.dist_mode.value() == DistMode::Off {
            set(setter, &p.dist_mode, d.pick(&[DistMode::Soft, DistMode::Soft, DistMode::Fold]));
        }
        slot += 1;
    }
    // Random on random: one more LFO that moves another's speed or depth.
    if slot < LFOS && d.chance(0.4) {
        let other = (d.unit() * slot as f32) as usize % slot;
        let target = Target::from_index(Target::Lfo1Rate as usize + other * 2 + d.chance(0.5) as usize);
        let l = p.lfo(slot);
        set(setter, l.on, true);
        set(setter, l.target, target);
        set(setter, l.shape, d.pick(&[Shape::Perlin, Shape::Random]));
        set(setter, l.rate, d.log_between(0.02, 0.15));
        set(setter, l.depth, d.between(0.2, 0.5));
        set(setter, l.polarity, Polarity::Both);
        set(setter, l.sync, false);
        slot += 1;
    }
    for k in slot..LFOS {
        let l = p.lfo(k);
        set(setter, l.on, false);
        set(setter, l.target, Target::Off);
        set(setter, l.sync, false);
    }
}

/// A new scene, in the app's vein (dark, low, wide, in vast rooms): tone,
/// resonance, effects and movement. Notes, envelope and volume stay as they are.
fn explore(setter: &ParamSetter, p: &RumorParams) {
    let mut d = Dice::new();
    set(setter, &p.colour, if d.chance(0.15) { d.between(0.0, 0.4) } else { d.between(0.55, 1.0) });
    // EQ: two or three soft hills and valleys rather than independent bands.
    let bumps: Vec<(f32, f32, f32)> = (0..2 + d.chance(0.5) as usize)
        .map(|_| (d.between(0.0, 9.0), d.between(-1.0, 1.0) * 9.0, d.between(0.8, 2.2)))
        .collect();
    for (i, band) in p.eq_params().iter().enumerate() {
        let g: f32 = bumps.iter().map(|&(c, g, w)| g * (-((i as f32 - c).powi(2)) / (2.0 * w * w)).exp()).sum();
        set(setter, *band, (g.clamp(-12.0, 12.0) * 10.0).round() / 10.0);
    }
    set(setter, &p.low_cut, if d.chance(0.7) { 20.0 } else { d.log_between(25.0, 300.0) });
    set(setter, &p.high_cut, if d.chance(0.55) { 20_000.0 } else { d.log_between(2500.0, 20_000.0) });
    set(setter, &p.width, d.between(0.3, 1.0));
    set(setter, &p.res_mix, d.between(0.4, 0.95));
    set(setter, &p.res_pitch, 440.0 * ((d.between(-38.0, -14.0)).round() / 12.0).exp2());
    set(setter, &p.sustain, d.between(0.45, 0.95));
    set(setter, &p.bright, d.between(0.2, 0.85));
    set(setter, &p.detune, d.between(0.0, 0.5));
    set(setter, &p.filter_mode, if d.chance(0.55) {
        d.pick(&[FilterMode::Lp, FilterMode::Lp, FilterMode::Lp, FilterMode::Lp, FilterMode::Bp, FilterMode::Hp])
    } else {
        FilterMode::Off
    });
    set(setter, &p.filter_freq, d.log_between(200.0, 6000.0));
    set(setter, &p.filter_res, d.between(0.0, 0.75));
    set(setter, &p.dist_mode, if d.chance(0.55) {
        d.pick(&[DistMode::Soft, DistMode::Soft, DistMode::Soft, DistMode::Fold, DistMode::Fold, DistMode::Hard, DistMode::Crush])
    } else {
        DistMode::Off
    });
    set(setter, &p.drive, d.between(0.2, 0.6));
    set(setter, &p.dist_tone, d.log_between(1500.0, 9000.0));
    set(setter, &p.dist_mix, d.between(0.3, 0.9));
    set(setter, &p.reverb_mix, if d.chance(0.12) { 0.0 } else { d.between(0.3, 0.75) });
    set(setter, &p.reverb_size, d.between(0.65, 0.98));
    set(setter, &p.reverb_damp, d.between(0.2, 0.8));
    set(setter, &p.reverb_predelay, d.between(0.0, 90.0));
    set(setter, &p.breath_depth, if d.chance(0.4) { d.between(0.2, 0.7) } else { 0.0 });
    set(setter, &p.breath_period, 1.0 / d.log_between(0.04, 0.2));
    randomize(setter, p);
}

fn clear_lfos(setter: &ParamSetter, p: &RumorParams) {
    for k in 0..LFOS {
        let l = p.lfo(k);
        set(setter, l.on, false);
        set(setter, l.target, Target::Off);
        set(setter, l.sync, false);
    }
}

fn panel(ui: &mut egui::Ui, p: &RumorParams, s: &ParamSetter, play: &mut Play, keys: &Keys) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        ui.label(egui::RichText::new("Rumor").size(15.0).family(egui::FontFamily::Name("bold".into())));
        ui.add_space(12.0);
        if link(ui, "Explore") {
            explore(s, p);
        }
        ui.add_space(6.0);
        words(ui, s, &p.notes, &[(NoteMode::Off, "Drone"), (NoteMode::Mono, "Mono"), (NoteMode::Poly, "Poly")]);
        toggle(ui, s, &p.slide, "Slide");
        transpose(ui, s, p);
        ui.add_space(16.0);
        preset_row(ui, p, s, play);
    });
    ui.add_space(10.0);
    // The console: colour and width, the equaliser, volume and pan, the cuts.
    row(ui, |ui| {
        ui.vertical(|ui| {
            knob(ui, s, &p.colour, "Colour", 26.0);
            knob(ui, s, &p.width, "Width", 15.0);
        });
        ui.add_space(20.0);
        ui.vertical(|ui| {
            ui.label(bold("Equaliser"));
            equaliser(ui, s, p);
        });
        ui.add_space(20.0);
        ui.vertical(|ui| {
            knob(ui, s, &p.volume, "Volume", 26.0);
            knob(ui, s, &p.pan, "Pan", 15.0);
        });
        ui.add_space(6.0);
        ui.vertical(|ui| {
            knob(ui, s, &p.low_cut, "Low cut", 15.0);
            knob(ui, s, &p.high_cut, "High cut", 15.0);
        });
    });
    rule(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        group(ui, "Resonance", |ui| {
            row(ui, |ui| {
                knob(ui, s, &p.res_mix, "Amount", 15.0);
                knob(ui, s, &p.res_pitch, "Drone", 15.0);
                knob(ui, s, &p.sustain, "Ring", 15.0);
                knob(ui, s, &p.bright, "Bright", 15.0);
                knob(ui, s, &p.detune, "Detune", 15.0);
                if p.chord.value() == Chord::Shepard {
                    knob(ui, s, &p.rise, "Rise", 15.0);
                }
            });
            ui.vertical(|ui| {
                count(ui, s, &p.res_count);
                words(ui, s, &p.chord, &[
                    (Chord::Unison, "Unison"), (Chord::Octave, "Octave"), (Chord::Fifth, "Fifth"), (Chord::Major, "Major"),
                    (Chord::Minor, "Minor"), (Chord::Sus, "Sus"), (Chord::Seventh, "7th"), (Chord::Cluster, "Cluster"), (Chord::Shepard, "Shepard"),
                ]);
            });
        });
        group(ui, "Envelope", |ui| {
            row(ui, |ui| {
                knob(ui, s, &p.attack, "Attack", 15.0);
                knob(ui, s, &p.hold, "Hold", 15.0);
                knob(ui, s, &p.decay, "Decay", 15.0);
                knob(ui, s, &p.env_sustain, "Sustain", 15.0);
                knob(ui, s, &p.release, "Release", 15.0);
                knob(ui, s, &p.slide_time, "Slide", 15.0);
            });
        });
    });
    rule(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        group(ui, "Filter", |ui| {
            words(ui, s, &p.filter_mode, &[(FilterMode::Off, "Off"), (FilterMode::Lp, "Low"), (FilterMode::Bp, "Band"), (FilterMode::Hp, "High")]);
            row(ui, |ui| {
                knob(ui, s, &p.filter_freq, "Freq", 15.0);
                knob(ui, s, &p.filter_res, "Reso", 15.0);
            });
        });
        group(ui, "Distortion", |ui| {
            words(ui, s, &p.dist_mode, &[(DistMode::Off, "Off"), (DistMode::Soft, "Soft"), (DistMode::Hard, "Hard"), (DistMode::Fold, "Fold"), (DistMode::Crush, "Crush")]);
            row(ui, |ui| {
                knob(ui, s, &p.drive, "Drive", 15.0);
                knob(ui, s, &p.dist_tone, "Tone", 15.0);
                knob(ui, s, &p.dist_mix, "Mix", 15.0);
            });
        });
        group(ui, "Space", |ui| {
            ui.add_space(14.0);
            row(ui, |ui| {
                knob(ui, s, &p.reverb_mix, "Reverb", 15.0);
                knob(ui, s, &p.reverb_size, "Room", 15.0);
                knob(ui, s, &p.reverb_damp, "Damp", 15.0);
                knob(ui, s, &p.reverb_predelay, "Pre-delay", 15.0);
                knob(ui, s, &p.breath_depth, "Breath", 15.0);
                knob(ui, s, &p.breath_period, "Period", 15.0);
            });
        });
    });
    rule(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        ui.label(bold("Modulation"));
        if link(ui, "Randomize") {
            randomize(s, p);
        }
        if link(ui, "Clear") {
            clear_lfos(s, p);
        }
        ui.add_space(12.0);
        tempo(ui, s, p, keys);
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for k in 0..LFOS {
            lfo_card(ui, s, p, k, &play.traces[k], keys);
        }
    });
}


// ------------------------------------------------------------------ presets

/// The preset library: a preset is every parameter's plain value by name, as
/// JSON. Rumor's own presets are built in; yours live in
/// ~/Library/Audio/Presets/Rumor. Hosts like Carla 2.5 can't keep a VST3's
/// sound, so this is where sounds are kept.
mod presets {
    use super::*;
    use std::path::PathBuf;

    const FACTORY: &[(&str, &str)] = &[("Pazzesco", include_str!("../presets/Pazzesco.json"))];

    pub fn dir() -> PathBuf {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        home.join("Library/Audio/Presets/Rumor")
    }

    /// Built-in presets first, then yours, alphabetically.
    pub fn list() -> Vec<String> {
        let mut names: Vec<String> = FACTORY.iter().map(|(n, _)| n.to_string()).collect();
        let mut mine: Vec<String> = std::fs::read_dir(dir())
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|_| e.path().extension().is_some_and(|x| x == "json")))
                    .collect()
            })
            .unwrap_or_default();
        mine.sort_by_key(|n| n.to_lowercase());
        for n in mine {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        names
    }

    fn text(name: &str) -> Option<String> {
        std::fs::read_to_string(dir().join(format!("{name}.json")))
            .ok()
            .or_else(|| FACTORY.iter().find(|(n, _)| *n == name).map(|(_, t)| t.to_string()))
    }

    /// Every parameter's plain value, by name.
    pub fn capture(p: &RumorParams) -> serde_json::Map<String, serde_json::Value> {
        let mut values = serde_json::Map::new();
        for (_, ptr, _) in p.param_map() {
            let (name, plain) = unsafe { (ptr.name().to_string(), ptr.unmodulated_plain_value()) };
            values.insert(name, serde_json::json!((plain * 1e4).round() / 1e4));
        }
        values
    }

    pub fn save(p: &RumorParams, name: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(dir())?;
        let doc = serde_json::json!({ "name": name, "values": capture(p) });
        std::fs::write(dir().join(format!("{name}.json")), serde_json::to_string_pretty(&doc).unwrap_or_default())
    }

    /// Set every parameter from the preset; any it lacks go back to default.
    pub fn load(setter: &ParamSetter, p: &RumorParams, name: &str) -> bool {
        let Some(doc) = text(name).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else {
            return false;
        };
        let Some(values) = doc.get("values").and_then(|v| v.as_object()) else {
            return false;
        };
        apply(setter, p, values);
        true
    }

    pub fn apply(setter: &ParamSetter, p: &RumorParams, values: &serde_json::Map<String, serde_json::Value>) {
        for (_, ptr, _) in p.param_map() {
            unsafe {
                let normalized = match values.get(ptr.name()).and_then(|v| v.as_f64()) {
                    Some(plain) => ptr.preview_normalized(plain as f32),
                    None => ptr.default_normalized_value(),
                };
                setter.raw_context.raw_begin_set_parameter(ptr);
                setter.raw_context.raw_set_parameter_normalized(ptr, normalized);
                setter.raw_context.raw_end_set_parameter(ptr);
            }
        }
    }
}

/// The preset row: pick one to load it; type a name and Save to keep the sound.
fn preset_row(ui: &mut egui::Ui, p: &RumorParams, s: &ParamSetter, play: &mut Play) {
    ui.label(egui::RichText::new(caps("Preset")).size(8.5).color(GREY));
    let shown = if play.preset.is_empty() { "—".to_string() } else { play.preset.clone() };
    let mut chosen = None;
    egui::ComboBox::from_id_salt("preset")
        .width(130.0)
        .selected_text(egui::RichText::new(shown).size(11.0))
        .show_ui(ui, |ui| {
            for name in &play.presets {
                if ui.selectable_label(*name == play.preset, name).clicked() {
                    chosen = Some(name.clone());
                }
            }
        });
    if let Some(name) = chosen {
        if presets::load(s, p, &name) {
            play.preset = name;
        }
    }
    ui.add(egui::TextEdit::singleline(&mut play.preset_name).hint_text("name").desired_width(110.0).font(egui::FontId::proportional(11.0)));
    if link(ui, "Save") {
        let name: String = play.preset_name.trim().chars().filter(|c| !matches!(c, '/' | '\\' | ':')).collect();
        let name = if name.is_empty() { format!("Sound {}", play.presets.len() + 1) } else { name };
        if presets::save(p, &name).is_ok() {
            play.presets = presets::list();
            play.preset = name;
            play.preset_name.clear();
        }
    }
}

/// An LFO's last seconds, drawn as a line: what it is really doing, randomness
/// and other LFOs' pushes included.
fn scope(ui: &mut egui::Ui, trace: &VecDeque<f32>, on: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(220.0, 30.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let mid = rect.center().y;
    painter.line_segment([egui::pos2(rect.left(), mid), egui::pos2(rect.right(), mid)], egui::Stroke::new(1.0, FAINT));
    if !on || trace.len() < 2 {
        return;
    }
    let step = rect.width() / (SCOPE - 1) as f32;
    let x0 = rect.right() - step * (trace.len() - 1) as f32;
    let points: Vec<egui::Pos2> = trace
        .iter()
        .enumerate()
        .map(|(i, v)| egui::pos2(x0 + step * i as f32, mid - v.clamp(-1.0, 1.0) * (rect.height() * 0.5 - 2.0)))
        .collect();
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.2, INK)));
}

/// Scope samples kept per LFO (at about 30 a second, four seconds).
const SCOPE: usize = 120;

/// Take the LFOs' latest outputs into the scopes, and keep the window drawing
/// while any LFO runs.
fn sample_lfos(ctx: &egui::Context, keys: &Keys, p: &RumorParams, play: &mut Play) {
    let running = (0..LFOS).any(|k| p.lfo(k).on.value() && p.lfo(k).target.value() != Target::Off);
    if !running {
        return;
    }
    if play.sampled.elapsed() >= std::time::Duration::from_millis(33) {
        play.sampled = std::time::Instant::now();
        for (k, trace) in play.traces.iter_mut().enumerate() {
            if trace.len() == SCOPE {
                trace.pop_front();
            }
            trace.push_back(f32::from_bits(keys.lfo[k].load(Ordering::Relaxed)));
        }
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(33));
}

/// Whole octaves pull hard: within three semitones of one, land on it.
fn snap_octave(raw: f32) -> f32 {
    let octave = (raw / 12.0).round() * 12.0;
    if (raw - octave).abs() <= 3.0 { octave } else { raw.round() }
}

/// Transpose: a small knob on the header line. Every MIDI note (and the
/// window's keys) moves by semitones; dragging snaps hard to whole octaves
/// (within three semitones of one it lands on it). Double-click: back to 0.
fn transpose(ui: &mut egui::Ui, s: &ParamSetter, p: &RumorParams) {
    let v = p.shift.value().round();
    ui.label(egui::RichText::new(caps("Transpose")).size(8.5).color(GREY));
    let (rect, response) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click_and_drag());
    let id = response.id.with("raw");
    if response.drag_started() {
        s.begin_set_parameter(&p.shift);
        ui.data_mut(|d| d.insert_temp(id, v));
    }
    if response.dragged() {
        let d = response.drag_delta();
        let raw: f32 = ui.data(|m| m.get_temp(id)).unwrap_or(v) + (d.x - d.y) * 0.12;
        let raw = raw.clamp(-24.0, 24.0);
        ui.data_mut(|m| m.insert_temp(id, raw));
        let snapped = snap_octave(raw);
        if snapped != v {
            s.set_parameter(&p.shift, snapped);
        }
    }
    if response.drag_stopped() {
        s.end_set_parameter(&p.shift);
    }
    if response.double_clicked() {
        set(s, &p.shift, 0.0);
    }
    let painter = ui.painter_at(rect.expand(1.0));
    let (centre, radius) = (rect.center(), 8.0);
    painter.circle_stroke(centre, radius, egui::Stroke::new(1.0, INK));
    let a = (-135.0f32 + 270.0 * (v + 24.0) / 48.0).to_radians();
    let dir = egui::vec2(a.sin(), -a.cos());
    painter.line_segment([centre + dir * radius * 0.35, centre + dir * radius], egui::Stroke::new(1.0, INK));
    let text = if v == 0.0 { "0".to_string() } else if v % 12.0 == 0.0 { format!("{:+} oct", v / 12.0) } else { format!("{v:+} st") };
    ui.label(egui::RichText::new(text).size(10.0).color(INK));
}

/// Tempo: the host's when it gives one, otherwise Rumor's own (drag it).
fn tempo(ui: &mut egui::Ui, s: &ParamSetter, p: &RumorParams, keys: &Keys) {
    let host = f32::from_bits(keys.host_bpm.load(Ordering::Relaxed));
    let text = if host > 0.0 { format!("{host:.0} BPM · HOST") } else { format!("{:.0} BPM", p.bpm.value()) };
    let response = ui.add(egui::Label::new(egui::RichText::new(text).size(8.5).color(INK)).sense(egui::Sense::click_and_drag()));
    if host <= 0.0 {
        drag(&response, s, &p.bpm, 0.004);
    }
}


// ------------------------------------------------------------------ plugin

pub struct Rumor {
    params: Arc<RumorParams>,
    engine: Option<Engine>,
    /// Notes played in the window, waiting for the audio thread.
    keys: Arc<Keys>,
}

impl Default for Rumor {
    fn default() -> Self {
        Rumor { params: Arc::new(RumorParams::default()), engine: None, keys: Arc::new(Keys::default()) }
    }
}

/// Notes from the window's keyboard (mouse or computer keys): (note, pressed).
/// The audio thread only ever tries the lock, so it never waits on the window.
#[derive(Default)]
struct Keys {
    queue: std::sync::Mutex<Vec<(u8, bool)>>,
    /// Each LFO's latest output, for the scopes.
    lfo: [AtomicU32; LFOS],
    /// The host's tempo, 0 when it gives none.
    host_bpm: AtomicU32,
}

impl Keys {
    /// Hand the notes played in the window to the engine (audio thread).
    fn play(&self, engine: &mut Engine, p: &RumorParams) {
        if let Ok(mut played) = self.queue.try_lock() {
            for (note, on) in played.drain(..) {
                if on {
                    engine.key_on(p, note, 0.8);
                } else {
                    engine.key_off(p, note);
                }
            }
        }
    }

    fn send(&self, note: u8, on: bool) {
        if let Ok(mut q) = self.queue.lock() {
            q.push((note, on));
        }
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
        let keys = self.keys.clone();
        create_egui_editor(self.params.editor_state.clone(), Play::default(), |ctx, _| paper(ctx), move |ctx, setter, play| {
            computer_keys(ctx, &keys, play);
            sample_lfos(ctx, &keys, &params, play);
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(egui::Color32::WHITE).inner_margin(18.0))
                .show(ctx, |ui| {
                    panel(ui, &params, setter, play, &keys);
                    rule(ui);
                    piano(ui, &keys, play);
                });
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
        self.keys.play(engine, &self.params);
        while let Some(event) = context.next_event() {
            match event {
                NoteEvent::NoteOn { note, velocity, .. } => engine.key_on(&self.params, note, velocity),
                NoteEvent::NoteOff { note, .. } => engine.key_off(&self.params, note),
                _ => {}
            }
        }
        let transport = context.transport();
        let host = transport.tempo;
        engine.bpm = host.unwrap_or(self.params.bpm.value() as f64);
        engine.beats = if transport.playing { transport.pos_beats() } else { None };
        self.keys.host_bpm.store((host.unwrap_or(0.0) as f32).to_bits(), Ordering::Relaxed);
        let channels = buffer.as_slice();
        if let [left, right, ..] = channels {
            engine.render(&self.params, left, right);
        }
        for (k, out) in self.keys.lfo.iter().enumerate() {
            out.store(engine.mods.out[k].to_bits(), Ordering::Relaxed);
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
        let map = RumorParams::default().param_map();
        assert_eq!(map.len(), 92);
        for (i, (id, _, _)) in map.iter().enumerate() {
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
    fn every_effect_runs_and_stays_bounded() {
        for (f, d) in [(FilterMode::Lp, DistMode::Soft), (FilterMode::Bp, DistMode::Hard), (FilterMode::Hp, DistMode::Fold), (FilterMode::Lp, DistMode::Crush)] {
            let p = RumorParams {
                filter_mode: EnumParam::new("Filter", f),
                dist_mode: EnumParam::new("Distortion", d),
                drive: unit("Drive", 0.8),
                breath_depth: unit("Breath", 0.5),
                reverb_mix: unit("Reverb", 0.6),
                pan: FloatParam::new("Pan", 0.5, FloatRange::Linear { min: -1.0, max: 1.0 }),
                ..with(NoteMode::Off, false)
            };
            let mut e = Engine::new(SR);
            assert!(rms(&run(&mut e, &p, 1.0)) > 0.01, "{f:?} {d:?}");
        }
    }

    #[test]
    fn every_chord_sounds_and_octave_differs_from_unison() {
        let mut levels = Vec::new();
        for chord in [Chord::Unison, Chord::Octave, Chord::Fifth, Chord::Major, Chord::Minor, Chord::Sus, Chord::Seventh, Chord::Cluster] {
            let p = RumorParams {
                chord: EnumParam::new("Chord", chord),
                res_count: IntParam::new("Resonances", 4, IntRange::Linear { min: 1, max: 4 }),
                ..with(NoteMode::Mono, false)
            };
            let mut e = Engine::new(SR);
            e.note_on(&p, 45, 1.0);
            let out = run(&mut e, &p, 0.5);
            assert!(rms(&out) > 0.02, "{chord:?}");
            levels.push(out);
        }
        let diff: f32 = levels[0].iter().zip(&levels[1]).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "octave sounds like unison");
    }

    #[test]
    fn more_resonances_add_notes_on_the_carrier() {
        let render = |n: i32| {
            let p = RumorParams {
                chord: EnumParam::new("Chord", Chord::Fifth),
                res_count: IntParam::new("Resonances", n, IntRange::Linear { min: 1, max: 4 }),
                ..with(NoteMode::Mono, false)
            };
            let mut e = Engine::new(SR);
            e.note_on(&p, 45, 1.0);
            run(&mut e, &p, 0.5)
        };
        let (one, four) = (render(1), render(4));
        assert!(rms(&one) > 0.02 && rms(&four) > 0.02);
        let diff: f32 = one.iter().zip(&four).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "four resonances sound like one");
    }

    #[test]
    fn presets_name_every_parameter_once_and_the_factory_ones_parse() {
        let p = RumorParams::default();
        let values = presets::capture(&p);
        assert_eq!(values.len(), p.param_map().len(), "parameter names are unique");
        let doc: serde_json::Value = serde_json::from_str(include_str!("../presets/Pazzesco.json")).unwrap();
        for (name, v) in doc["values"].as_object().unwrap() {
            assert!(values.contains_key(name), "unknown parameter {name}");
            assert!(v.as_f64().is_some());
        }
    }

    #[test]
    fn synced_rates_snap_to_musical_divisions() {
        assert_eq!(division(3.49, 120.0).1, "1/8");
        assert_eq!(division(2.0, 120.0).1, "1/4");
        assert_eq!(division(0.5, 120.0).1, "1 bar");
        assert_eq!(division(1.0, 60.0).1, "1/4");
    }

    #[test]
    fn a_synced_lfo_lands_on_the_hosts_beat() {
        let p = RumorParams { lfo0_sync: BoolParam::new("sync", true), ..lfo(Target::Volume, Shape::Saw, 2.0, 1.0) };
        // Two LFOs with different pasts agree once the host gives the position.
        let (mut a, mut b) = (Mods::new(), Mods::new());
        a.update_at(&p, 0.37, 120.0, None);
        for beat in [4.0, 4.25, 4.5, 7.75] {
            a.update_at(&p, 0.002, 120.0, Some(beat));
            b.update_at(&p, 0.002, 120.0, Some(beat));
            assert!((a.out[0] - b.out[0]).abs() < 1e-6);
        }
        b.update_at(&p, 0.002, 120.0, Some(5.0));
        assert!((b.out[0] + 1.0).abs() < 1e-4, "a quarter-note saw restarts on the beat: {}", b.out[0]);
    }

    #[test]
    fn different_sounds_settle_to_about_the_same_loudness() {
        let quiet = RumorParams { colour: unit("Colour", 0.1), reverb_mix: unit("Reverb", 0.0), ..with(NoteMode::Poly, false) };
        let mut loud = RumorParams { reverb_mix: unit("Reverb", 0.6), ..lfo(Target::Volume, Shape::Saw, 3.5, 0.6) };
        loud.notes = EnumParam::new("Notes", NoteMode::Poly);
        loud.eq0 = FloatParam::new("EQ 31 Hz", 9.0, FloatRange::Linear { min: -12.0, max: 12.0 });
        loud.eq1 = FloatParam::new("EQ 63 Hz", 9.0, FloatRange::Linear { min: -12.0, max: 12.0 });
        loud.eq2 = FloatParam::new("EQ 125 Hz", 7.0, FloatRange::Linear { min: -12.0, max: 12.0 });
        let level = |p: &RumorParams, learn: bool| {
            let mut e = Engine::new(SR);
            if !learn {
                e.level.learn = 0.0;
            }
            for n in [45, 52] {
                e.note_on(p, n, 1.0);
            }
            run(&mut e, p, 12.0);
            println!("settled mean square {}", e.level.ms);
            rms(&run(&mut e, p, 4.0))
        };
        let (q0, l0) = (level(&quiet, false), level(&loud, false));
        let (q1, l1) = (level(&quiet, true), level(&loud, true));
        let db = |a: f32, b: f32| 20.0 * (a / b).log10();
        println!("without: {:.1} dB apart, with: {:.1} dB apart", db(l0, q0).abs(), db(l1, q1).abs());
        assert!(db(l1, q1).abs() < 2.5 && db(l1, q1).abs() < db(l0, q0).abs());
        let def = RumorParams::default();
        println!("default sound changes by {:.1} dB", db(level(&def, true), level(&def, false)));
    }

    #[test]
    fn transpose_moves_midi_notes_and_releases_them_cleanly() {
        let shifted = RumorParams { shift: FloatParam::new("Transpose", 12.0, FloatRange::Linear { min: -24.0, max: 24.0 }), ..with(NoteMode::Poly, false) };
        let plain = with(NoteMode::Poly, false);
        let mut e = Engine::new(SR);
        e.key_on(&shifted, 45, 1.0);
        assert_eq!(e.voices.iter().find(|v| v.sounding()).unwrap().note, 57);
        // Transpose moves while the key is down: the release still finds it.
        e.key_off(&plain, 45);
        run(&mut e, &plain, 1.5);
        assert!(e.voices.iter().all(|v| !v.sounding()), "no stuck note");
    }

    #[test]
    fn a_shepard_resonance_keeps_climbing_at_a_steady_level() {
        let p = RumorParams {
            chord: EnumParam::new("Chord", Chord::Shepard),
            rise: FloatParam::new("Rise", 1.0, FloatRange::Linear { min: -1.0, max: 1.0 }),
            ..with(NoteMode::Mono, false)
        };
        let mut e = Engine::new(SR);
        e.note_on(&p, 45, 1.0);
        run(&mut e, &p, 1.0);
        // One octave every six seconds: across two wraps the level holds.
        let levels: Vec<f32> = (0..12).map(|_| rms(&run(&mut e, &p, 1.0))).collect();
        let (lo, hi) = (levels.iter().cloned().fold(1.0, f32::min), levels.iter().cloned().fold(0.0, f32::max));
        assert!(lo > 0.02 && hi < lo * 2.0, "{levels:?}");
        assert!(e.climb > 0.0 && e.climb < 1.0);
    }

    #[test]
    fn transpose_snaps_to_octaves() {
        assert_eq!(snap_octave(2.9), 0.0);
        assert_eq!(snap_octave(4.2), 4.0);
        assert_eq!(snap_octave(9.5), 12.0);
        assert_eq!(snap_octave(-14.6), -12.0);
        assert_eq!(snap_octave(-19.4), -19.0);
        assert_eq!(snap_octave(22.0), 24.0);
    }

    fn lfo(target: Target, shape: Shape, rate: f32, depth: f32) -> RumorParams {
        RumorParams {
            lfo0_on: BoolParam::new("on", true),
            lfo0_target: EnumParam::new("target", target),
            lfo0_shape: EnumParam::new("shape", shape),
            lfo0_rate: FloatParam::new("rate", rate, FloatRange::Linear { min: 0.01, max: 20.0 }),
            lfo0_depth: unit("depth", depth),
            ..with(NoteMode::Off, false)
        }
    }

    #[test]
    fn notes_played_in_the_window_sound() {
        let p = RumorParams::default();
        let (keys, mut e) = (Keys::default(), Engine::new(SR));
        keys.send(60, true);
        keys.play(&mut e, &p);
        assert!(rms(&run(&mut e, &p, 0.4)) > 0.02, "the key sounds");
        keys.send(60, false);
        keys.play(&mut e, &p);
        run(&mut e, &p, 3.0);
        assert!(e.voices.iter().all(|v| !v.sounding()), "and stops");
    }

    #[test]
    fn an_lfo_moves_its_target() {
        // A slow square on the volume: loud half a second, quiet the next.
        let p = lfo(Target::Volume, Shape::Square, 1.0, 1.0);
        let mut e = Engine::new(SR);
        run(&mut e, &p, 0.1);
        let out = run(&mut e, &p, 2.0);
        let half = (SR * 0.5) as usize;
        let levels: Vec<f32> = out.chunks(half).map(rms).collect();
        let (lo, hi) = (levels.iter().cloned().fold(1.0, f32::min), levels.iter().cloned().fold(0.0, f32::max));
        assert!(hi > lo * 3.0, "volume does not move: {levels:?}");
    }

    #[test]
    fn every_shape_stays_within_its_depth() {
        for shape in [Shape::Sine, Shape::Triangle, Shape::Square, Shape::Saw, Shape::Random, Shape::Steps, Shape::Perlin] {
            let p = lfo(Target::Colour, shape, 5.0, 1.0);
            let mut m = Mods::new();
            let mut seen = (0.0f32, 0.0f32);
            for _ in 0..4000 {
                m.update(&p, 0.002);
                let v = m.off[Target::Colour as usize];
                assert!((-0.5..=0.5).contains(&v), "{shape:?}: {v}");
                seen = (seen.0.min(v), seen.1.max(v));
            }
            assert!(seen.1 - seen.0 > 0.3, "{shape:?} barely moves: {seen:?}");
        }
    }

    #[test]
    fn an_lfo_can_move_another_lfo() {
        let p = RumorParams {
            lfo1_on: BoolParam::new("on", true),
            lfo1_target: EnumParam::new("target", Target::Lfo1Rate),
            lfo1_shape: EnumParam::new("shape", Shape::Sine),
            lfo1_rate: FloatParam::new("rate", 1.0, FloatRange::Linear { min: 0.01, max: 20.0 }),
            lfo1_depth: unit("depth", 1.0),
            ..lfo(Target::Pan, Shape::Sine, 0.5, 0.5)
        };
        let mut m = Mods::new();
        let mut moved = 0.0f32;
        for _ in 0..500 {
            m.update(&p, 0.002);
            moved = moved.max(m.rate_off[0].abs());
        }
        assert!(moved > 0.5, "LFO 2 does not reach LFO 1's rate: {moved}");
    }

    #[test]
    fn a_pitch_lfo_bends_the_notes() {
        let p = RumorParams { notes: EnumParam::new("Notes", NoteMode::Mono), ..lfo(Target::Pitch, Shape::Square, 1.0, 0.5) };
        let mut m = Mods::new();
        m.update(&p, 0.1);
        assert!((m.pitch.abs() - 6.0).abs() < 0.01, "half depth is six semitones: {}", m.pitch);
    }

    #[test]
    fn eight_voices_and_four_lfos_run_far_faster_than_real_time() {
        let p = RumorParams {
            reverb_mix: unit("Reverb", 0.5),
            filter_mode: EnumParam::new("Filter", FilterMode::Bp),
            dist_mode: EnumParam::new("Distortion", DistMode::Fold),
            lfo1_on: BoolParam::new("on", true),
            lfo1_target: EnumParam::new("target", Target::Eq),
            lfo1_shape: EnumParam::new("shape", Shape::Random),
            lfo2_on: BoolParam::new("on", true),
            lfo2_target: EnumParam::new("target", Target::FilterFreq),
            lfo2_shape: EnumParam::new("shape", Shape::Perlin),
            lfo3_on: BoolParam::new("on", true),
            lfo3_target: EnumParam::new("target", Target::Lfo2Rate),
            notes: EnumParam::new("Notes", NoteMode::Poly),
            slide: BoolParam::new("Slide", true),
            ..lfo(Target::Pitch, Shape::Perlin, 0.3, 0.2)
        };
        let mut e = Engine::new(SR);
        for n in 40..48 {
            e.note_on(&p, n, 1.0);
        }
        let t = std::time::Instant::now();
        run(&mut e, &p, 10.0);
        let factor = 10.0 / t.elapsed().as_secs_f32();
        println!("realtime factor with eight voices, four LFOs and every effect: {factor:.0}x");
        assert!(factor > 30.0, "only {factor:.0}x");
    }
}

