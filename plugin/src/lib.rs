//! Rumor as a plugin: the app's noise → EQ → resonance → filter → drive → space
//! chain, without drums, patterns or harmony. Every control is a host parameter,
//! so the host's automation stands in for the app's modulators.

use nih_plug::prelude::*;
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
enum MidiMode {
    /// The noise plays on its own; notes are ignored.
    Off,
    /// Notes set the resonance's pitch; the noise keeps playing.
    Pitch,
    /// Notes set the pitch and open the sound; silence between them.
    #[name = "Pitch and gate"]
    Gate,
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

#[derive(Params)]
struct RumorParams {
    #[id = "volume"]
    volume: FloatParam,
    #[id = "colour"]
    colour: FloatParam,
    #[id = "width"]
    width: FloatParam,
    #[id = "pan"]
    pan: FloatParam,

    #[id = "eq0"]
    eq0: FloatParam,
    #[id = "eq1"]
    eq1: FloatParam,
    #[id = "eq2"]
    eq2: FloatParam,
    #[id = "eq3"]
    eq3: FloatParam,
    #[id = "eq4"]
    eq4: FloatParam,
    #[id = "eq5"]
    eq5: FloatParam,
    #[id = "eq6"]
    eq6: FloatParam,
    #[id = "eq7"]
    eq7: FloatParam,
    #[id = "eq8"]
    eq8: FloatParam,
    #[id = "eq9"]
    eq9: FloatParam,
    #[id = "eqq"]
    eq_q: FloatParam,
    #[id = "locut"]
    low_cut: FloatParam,
    #[id = "hicut"]
    high_cut: FloatParam,

    #[id = "resmix"]
    res_mix: FloatParam,
    #[id = "respitch"]
    res_pitch: FloatParam,
    #[id = "chord"]
    chord: EnumParam<Chord>,
    #[id = "sustain"]
    sustain: FloatParam,
    #[id = "bright"]
    bright: FloatParam,
    #[id = "detune"]
    detune: FloatParam,
    #[id = "midi"]
    midi: EnumParam<MidiMode>,

    #[id = "fmode"]
    filter_mode: EnumParam<FilterMode>,
    #[id = "ffreq"]
    filter_freq: FloatParam,
    #[id = "fres"]
    filter_res: FloatParam,

    #[id = "dmode"]
    dist_mode: EnumParam<DistMode>,
    #[id = "ddrive"]
    dist_drive: FloatParam,
    #[id = "dtone"]
    dist_tone: FloatParam,
    #[id = "dmix"]
    dist_mix: FloatParam,

    #[id = "rvmix"]
    reverb_mix: FloatParam,
    #[id = "rvsize"]
    reverb_size: FloatParam,
    #[id = "rvdamp"]
    reverb_damp: FloatParam,
    #[id = "rvwidth"]
    reverb_width: FloatParam,
    #[id = "rvpre"]
    reverb_predelay: FloatParam,

    #[id = "breath"]
    breath_depth: FloatParam,
    #[id = "breathp"]
    breath_period: FloatParam,
}

impl Default for RumorParams {
    fn default() -> Self {
        Self {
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

            res_mix: unit("Resonance", 0.0),
            res_pitch: hz("Resonance pitch", 110.0, 27.5, 880.0),
            chord: EnumParam::new("Chord", Chord::Fifth),
            sustain: unit("Sustain", 0.7),
            bright: unit("Brightness", 0.5),
            detune: unit("Detune", 0.15),
            midi: EnumParam::new("MIDI", MidiMode::Pitch),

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
    gate: f32,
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
    combs: [[CombVoice; VOICES]; 2],
    res_g: f32,
    res_b: f32,
    res_agc: Agc,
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
    gate: Glide,
    // MIDI.
    held: [u8; HELD],
    n_held: usize,
    note: Option<u8>,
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
            combs: std::array::from_fn(|c| std::array::from_fn(|v| CombVoice::new(sr, (c * VOICES + v) * 17))),
            res_g: 0.99,
            res_b: 0.5,
            res_agc: Agc::new(sr, 0.5),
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
            gate: Glide::new(0.0, sr, 0.02),
            held: [0; HELD],
            n_held: 0,
            note: None,
        }
    }

    fn note_on(&mut self, note: u8) {
        self.note_off(note);
        if self.n_held == HELD {
            self.held.copy_within(1.., 0);
            self.n_held -= 1;
        }
        self.held[self.n_held] = note;
        self.n_held += 1;
        self.note = Some(note);
    }

    fn note_off(&mut self, note: u8) {
        if let Some(i) = self.held[..self.n_held].iter().position(|n| *n == note) {
            self.held.copy_within(i + 1..self.n_held, i);
            self.n_held -= 1;
        }
        // Back to the last note still held, if any (legato).
        if self.n_held > 0 {
            self.note = Some(self.held[self.n_held - 1]);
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

        // Resonance: four tuned combs per channel, detuned apart for width.
        let midi = p.midi.value();
        let root = match (midi, self.note) {
            (MidiMode::Off, _) | (_, None) => p.res_pitch.value(),
            (_, Some(n)) => util::midi_note_to_freq(n),
        };
        let iv = p.chord.value().intervals();
        let det = p.detune.value();
        let glide = 1.0 - (-1.0 / (0.06 * sr)).exp();
        for (c, voices) in self.combs.iter_mut().enumerate() {
            let side = if c == 0 { 4.0 } else { -4.0 };
            for (v, voice) in voices.iter_mut().enumerate() {
                let spread = (v as f32 - 1.5) / 1.5;
                let cents = det * (18.0 * spread + side);
                let f = root * ((iv[v] + cents / 100.0) / 12.0).exp2();
                voice.retarget(sr / f.clamp(14.0, sr * 0.25), glide);
            }
        }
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
        let gate = match midi {
            MidiMode::Gate => (self.n_held > 0) as u8 as f32,
            _ => 1.0,
        };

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
            gate,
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

        // Resonance: skipped entirely while its mix is off.
        let mix = self.res.next(c.res);
        if mix > 0.0005 {
            let (mut wl, mut wr) = (0.0, 0.0);
            for v in 0..VOICES {
                wl += self.combs[0][v].process(l, self.res_g, self.res_b);
                wr += self.combs[1][v].process(r, self.res_g, self.res_b);
            }
            let g = self.res_agc.track(l * l + r * r, wl * wl + wr * wr).min(8.0);
            l = l * (1.0 - mix) + wl * g * mix;
            r = r * (1.0 - mix) + wr * g * mix;
        }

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
        let vol = self.volume.next(c.volume) * self.gate.next(c.gate);
        (soft_clip(l * th.cos() * SQRT_2 * vol), soft_clip(r * th.sin() * SQRT_2 * vol))
    }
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
                NoteEvent::NoteOn { note, .. } => engine.note_on(note),
                NoteEvent::NoteOff { note, .. } => engine.note_off(note),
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

    #[test]
    fn makes_bounded_noise_out_of_the_box() {
        let (l, r) = render(&RumorParams::default(), 1.0);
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
