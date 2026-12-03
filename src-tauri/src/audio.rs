//! The audio engine: a cpal output stream fed by the noise → EQ → space chain.

use crate::drum::{Drums, Risset};
use crate::dsp::{
    shape_fold, shape_hard, shape_soft, smooth_coef, soft_clip, Agc, Biquad, Coefs, CombVoice,
    Crusher, Reverb, Rng, Source, Svf, EQ_FREQS,
};
use crate::modulation::{Mods, MAX_MODS};
use crate::settings::{Chord, DistMode, FilterMode, Resonator, Settings};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::{Mutex, RwLock, RwLockReadGuard};
use std::f32::consts::{FRAC_PI_4, PI, SQRT_2};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::Thread;
use std::time::Instant;

/// Frames rendered per control block: modulators, glides and coefficients step at this rate.
const BLOCK: usize = 512;
/// Frames asked of the device per callback: fewer wake-ups, same control rate.
const DEVICE_BUFFER: u32 = 1024;

/// The settings shared by the UI and the engine, with a version the engine polls cheaply.
pub struct Shared {
    settings: RwLock<Settings>,
    version: AtomicU64,
    /// The thread that starts and stops the stream.
    waker: OnceLock<Thread>,
    engine: OnceLock<Arc<Mutex<Engine>>>,
    /// The stream is stopped: nothing renders until it starts again.
    stopped: AtomicBool,
    /// Drums struck by hand, waiting for the next block.
    hits: Mutex<Vec<u32>>,
}

impl Shared {
    pub fn new(settings: Settings) -> Self {
        Shared {
            settings: RwLock::new(settings),
            version: AtomicU64::new(0),
            waker: OnceLock::new(),
            engine: OnceLock::new(),
            stopped: AtomicBool::new(false),
            hits: Mutex::new(Vec::new()),
        }
    }

    /// Strike drum `id` now; starts the stream if it was stopped.
    pub fn hit(&self, id: u32) {
        self.hits.lock().push(id);
        self.wake();
    }

    /// While the stream is stopped, bring the modulators up to now so the picture keeps following them.
    pub fn catch_up(&self) {
        if !self.stopped.load(Ordering::Acquire) {
            return;
        }
        if let Some(e) = self.engine.get() {
            e.lock().catch_up(self);
        }
    }

    pub fn read(&self) -> RwLockReadGuard<'_, Settings> {
        self.settings.read()
    }

    /// Change the settings and let the engine know.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Settings) -> R) -> R {
        let r = f(&mut self.settings.write());
        self.version.fetch_add(1, Ordering::Release);
        self.wake();
        r
    }

    fn wake(&self) {
        if let Some(t) = self.waker.get() {
            t.unpark();
        }
    }
}

/// Values the UI reads back to keep the picture in phase with the sound.
#[derive(Default)]
pub struct Meter {
    level: AtomicU32,
    breath: AtomicU32,
    env: AtomicU32,
    /// Recent peak of the drums, for the picture.
    drum: AtomicU32,
    mods: [AtomicU32; MAX_MODS],
    /// The settings as currently modulated (None when no modulator runs).
    live: Mutex<Option<Settings>>,
    /// The engine is paused and faded out: the stream may stop.
    idle: AtomicBool,
}

impl Meter {
    fn set(a: &AtomicU32, v: f32) {
        a.store(v.to_bits(), Ordering::Relaxed);
    }
    fn get(a: &AtomicU32) -> f32 {
        f32::from_bits(a.load(Ordering::Relaxed))
    }
    pub fn read(&self) -> (f32, f32, f32) {
        (
            Self::get(&self.level),
            Self::get(&self.breath),
            Self::get(&self.env),
        )
    }
    pub fn drum(&self) -> f32 {
        Self::get(&self.drum)
    }
    pub fn mods(&self) -> Vec<f32> {
        self.mods.iter().map(Self::get).collect()
    }
    pub fn live(&self) -> Option<Settings> {
        self.live.lock().clone()
    }
}

struct Smoothed {
    v: f32,
    k: f32,
}

/// Remembers the last result of an expensive function of one value.
struct Memo<T> {
    x: f32,
    y: T,
}

impl<T: Copy + Default> Memo<T> {
    fn new() -> Self {
        Memo {
            x: f32::NAN,
            y: T::default(),
        }
    }
    #[inline]
    fn get(&mut self, x: f32, f: impl FnOnce(f32) -> T) -> T {
        if x != self.x {
            self.x = x;
            self.y = f(x);
        }
        self.y
    }
}

impl Smoothed {
    fn new(v: f32, k: f32) -> Self {
        Smoothed { v, k }
    }
    #[inline]
    fn next(&mut self, target: f32) -> f32 {
        self.v = target + (self.v - target) * self.k;
        self.v
    }
}

const MAX_RES: usize = 4;
/// Comb voices per channel of a resonator, one per chord tone.
const VOICES: usize = 4;
/// A Shepard tone uses more: octaves fading in at the bottom and out at the top.
const MAX_VOICES: usize = 6;

/// One resonator's running state.
struct ResState {
    id: u32,
    combs: [[CombVoice; MAX_VOICES]; 2],
    /// Voices in use and the weight of each (Shepard voices fade in and out).
    voices: usize,
    weight: [f32; MAX_VOICES],
    /// Shepard tone: where the octaves are in their climb, 0..1.
    climb: f32,
    /// Loop gain and damping-lowpass coefficient.
    mix: Smoothed,
    agc: Agc,
    g: f32,
    b: f32,
}

impl ResState {
    fn new(sr: f32, slot: usize) -> Self {
        let stagger = |c: usize, v: usize| ((slot * 2 + c) * MAX_VOICES + v) * 17;
        ResState {
            id: u32::MAX,
            combs: std::array::from_fn(|c| {
                std::array::from_fn(|v| CombVoice::new(sr, stagger(c, v)))
            }),
            voices: VOICES,
            weight: [1.0; MAX_VOICES],
            climb: 0.0,
            mix: Smoothed::new(0.0, smooth_coef(sr, 0.12)),
            agc: Agc::new(sr, 0.5),
            g: 0.99,
            b: 0.5,
        }
    }
}

impl ResState {
    /// Six octaves of one note, all gliding the same way; a bell over log-frequency
    /// fades the top one out as a new one fades in at the bottom, so the climb never ends.
    fn shepard(&mut self, rp: &Resonator, sr: f32, dt: f32, glide: f32) {
        let rise = rp.rise.clamp(-1.0, 1.0);
        if rise.abs() > 0.01 {
            // From one octave every four minutes up to one every six seconds.
            let period = 6.0 * 40f32.powf(1.0 - rise.abs());
            self.climb += rise.signum() * dt / period;
        }
        if self.voices != MAX_VOICES {
            self.voices = MAX_VOICES;
            for ch in self.combs.iter_mut() {
                ch.iter_mut().for_each(CombVoice::clear);
            }
        }
        // Wrapping round: each voice now plays what its neighbour played.
        if self.climb >= 1.0 {
            self.climb -= 1.0;
            for ch in self.combs.iter_mut() {
                ch.rotate_right(1);
                ch[0].clear();
            }
        } else if self.climb < 0.0 {
            self.climb += 1.0;
            for ch in self.combs.iter_mut() {
                ch.rotate_left(1);
                ch[MAX_VOICES - 1].clear();
            }
        }
        let root = rp.root.clamp(20.0, 2000.0);
        let det = rp.detune.clamp(0.0, 1.0);
        for v in 0..MAX_VOICES {
            let x = (v as f32 + self.climb) / MAX_VOICES as f32;
            self.weight[v] = (PI * x).sin().powi(2) * 0.6;
            let f = root * (v as f32 + self.climb - 2.0).exp2();
            for (c, ch) in self.combs.iter_mut().enumerate() {
                let cents = det * if c == 0 { 4.0 } else { -4.0 };
                let f = f * (cents / 1200.0).exp2();
                ch[v].retarget(sr / f.clamp(14.0, sr * 0.25), glide);
            }
        }
    }
}

struct Engine {
    sr: f32,
    /// Version of the shared settings copied into `base`.
    seen: u64,
    /// When the modulators last moved while the stream was stopped.
    caught_up: Instant,
    base: Settings,
    p: Settings,
    mods: Mods,
    src_l: Source,
    src_r: Source,
    eq_l: [Biquad; 10],
    eq_r: [Biquad; 10],
    eq_db: [f32; 10],
    eq_q: f32,
    hp: [Biquad; 2],
    lp: [Biquad; 2],
    hp_f: f32,
    lp_f: f32,
    reverb: Reverb,
    volume: Smoothed,
    color: Smoothed,
    pan: Smoothed,
    width: Smoothed,
    reverb_mix: Smoothed,
    breath_depth: Smoothed,
    breath_phase: f32,
    env: f32,
    level: f32,
    env_gain: Memo<f32>,
    width_comp: Memo<f32>,
    pan_gains: Memo<(f32, f32)>,
    reverb_dry: Memo<f32>,
    meter: Arc<Meter>,
    res: Vec<ResState>,
    /// Resonator mix targets for the current block.
    res_targets: [f32; MAX_RES],
    // ----- resonant filter
    svf: [Svf; 2],
    filt_f: f32,
    filt_mode: FilterMode,
    filt_mix: Smoothed,
    filt_agc: Agc,
    // ----- distortion
    dist_mode: DistMode,
    dist_mix: Smoothed,
    dist_pre: Smoothed,
    dist_tone: [Biquad; 2],
    crush: [Crusher; 2],
    dist_agc: Agc,
    // ----- drums and the tempo clock
    drums: Drums,
    beats: f64,
    was_playing: bool,
    /// One Risset clock per drum that plays the endless accelerando.
    rissets: Vec<Risset>,
    /// Semitones the harmony currently moves the resonances, gliding toward the chord's.
    harm_shift: f32,
    /// The chord being glided to, and the share of the set glide this change takes.
    harm_target: f32,
    harm_glide: f32,
    harm_rng: Rng,
}

impl Engine {
    fn new(sr: f32, shared: &Shared, meter: Arc<Meter>) -> Self {
        let seen = shared.version.load(Ordering::Acquire);
        let p = shared.read().clone();
        let k = smooth_coef(sr, 0.04);
        let mut e = Engine {
            sr,
            seen,
            caught_up: Instant::now(),
            src_l: Source::new(0x9E37_79B9_7F4A_7C15),
            src_r: Source::new(0xD1B5_4A32_D192_ED03),
            eq_l: [Biquad::default(); 10],
            eq_r: [Biquad::default(); 10],
            eq_db: [f32::NAN; 10],
            eq_q: f32::NAN,
            hp: [Biquad::default(); 2],
            lp: [Biquad::default(); 2],
            hp_f: f32::NAN,
            lp_f: f32::NAN,
            reverb: Reverb::new(sr),
            volume: Smoothed::new(p.volume, k),
            color: Smoothed::new(p.color, smooth_coef(sr, 0.15)),
            pan: Smoothed::new(p.pan, k),
            width: Smoothed::new(p.width, k),
            reverb_mix: Smoothed::new(p.reverb_mix, smooth_coef(sr, 0.1)),
            breath_depth: Smoothed::new(p.breath_depth, smooth_coef(sr, 0.3)),
            breath_phase: 0.0,
            env: 0.0,
            level: 0.0,
            env_gain: Memo::new(),
            width_comp: Memo::new(),
            pan_gains: Memo::new(),
            reverb_dry: Memo::new(),
            meter,
            res: (0..MAX_RES).map(|i| ResState::new(sr, i)).collect(),
            res_targets: [0.0; MAX_RES],
            svf: [Svf::default(); 2],
            filt_f: p.filter_freq,
            filt_mode: FilterMode::Lp,
            filt_mix: Smoothed::new(0.0, smooth_coef(sr, 0.08)),
            filt_agc: Agc::new(sr, 0.8),
            dist_mode: DistMode::Soft,
            dist_mix: Smoothed::new(0.0, smooth_coef(sr, 0.08)),
            dist_pre: Smoothed::new(1.0, smooth_coef(sr, 0.05)),
            dist_tone: [Biquad::default(); 2],
            crush: [Crusher::default(), Crusher::default()],
            dist_agc: Agc::new(sr, 0.4),
            drums: Drums::new(sr),
            beats: 0.0,
            was_playing: false,
            rissets: Vec::with_capacity(4),
            harm_shift: 0.0,
            harm_target: 0.0,
            harm_glide: 1.0,
            harm_rng: Rng::new(0x51_7CC1_B727_220A),
            base: p.clone(),
            mods: Mods::new(),
            p,
        };
        e.update_filters(1.0);
        e.update_colour(1.0, 0.0);
        e
    }

    /// Per-block coefficients for the resonator, filter and distortion.
    fn update_colour(&mut self, amount: f32, dt: f32) {
        let p = &self.p;
        let glide = 1.0 - (-1.0 / (0.06 * self.sr)).exp();
        // Resonator voices: root snapped to the scale, chord, detune spread.
        for (i, st) in self.res.iter_mut().enumerate() {
            let Some(rp) = p.resonators.get(i) else {
                continue;
            };
            if st.id != rp.id {
                // A different resonator took this slot: silence the old ringing.
                st.id = rp.id;
                for ch in st.combs.iter_mut() {
                    for v in ch.iter_mut() {
                        v.clear();
                    }
                }
                st.mix.v = 0.0;
            }
            if rp.chord == Chord::Shepard {
                st.shepard(rp, self.sr, dt, glide);
                st.g = 1.0 - 10f32.powf(-1.0 - 2.6 * rp.feedback.clamp(0.0, 1.0));
                st.b = 0.08 + 0.92 * rp.bright.clamp(0.0, 1.0).powf(1.5);
                continue;
            }
            st.voices = VOICES;
            st.weight = [1.0; MAX_VOICES];
            let root = rp.scale.quantize(rp.root.clamp(20.0, 2000.0));
            let iv = rp.chord.intervals();
            let det = rp.detune.clamp(0.0, 1.0);
            for (c, voices) in st.combs.iter_mut().enumerate() {
                // The channels are detuned in opposite directions for width.
                let side = if c == 0 { 4.0 } else { -4.0 };
                for (v, voice) in voices.iter_mut().take(VOICES).enumerate() {
                    let spread = (v as f32 - 1.5) / 1.5;
                    let cents = det * (18.0 * spread + side);
                    let f = root * 2f32.powf((iv[v] + cents / 100.0) / 12.0);
                    voice.retarget(self.sr / f.clamp(14.0, self.sr * 0.25), glide);
                }
            }
            // Feedback maps to decay on a log scale: 0.9 .. 0.99975.
            st.g = 1.0 - 10f32.powf(-1.0 - 2.6 * rp.feedback.clamp(0.0, 1.0));
            st.b = 0.08 + 0.92 * rp.bright.clamp(0.0, 1.0).powf(1.5);
        }
        // Filter frequency glides in the log domain.
        let ft = p.filter_freq.clamp(20.0, 20000.0);
        self.filt_f = (self.filt_f.max(20.0).ln()
            + (ft.ln() - self.filt_f.max(20.0).ln()) * amount.max(0.5))
        .exp();
        for s in self.svf.iter_mut() {
            s.set(self.sr, self.filt_f, p.filter_res);
        }
        if p.filter_mode != FilterMode::Off {
            self.filt_mode = p.filter_mode;
        }
        if p.dist_mode != DistMode::Off {
            self.dist_mode = p.dist_mode;
        }
        let tone = if p.dist_tone >= 19_500.0 {
            Coefs::identity()
        } else {
            Coefs::lowpass(self.sr, p.dist_tone.clamp(300.0, 20000.0))
        };
        self.dist_tone[0].c = tone;
        self.dist_tone[1].c = tone;
    }

    /// Glide the filter parameters toward the targets; `amount` = 1 jumps.
    fn update_filters(&mut self, amount: f32) {
        let q = self.p.eq_q.clamp(0.2, 6.0);
        let q_changed = (q - self.eq_q).abs() > 1e-4 || self.eq_q.is_nan();
        self.eq_q = q;
        for i in 0..10 {
            let target = self.p.eq[i].clamp(-30.0, 30.0);
            let cur = if self.eq_db[i].is_nan() {
                target
            } else {
                self.eq_db[i]
            };
            let next = cur + (target - cur) * amount;
            let next = if (next - target).abs() < 0.005 {
                target
            } else {
                next
            };
            if next != self.eq_db[i] || q_changed {
                self.eq_db[i] = next;
                let c = Coefs::peaking(self.sr, EQ_FREQS[i], q, next);
                self.eq_l[i].c = c;
                self.eq_r[i].c = c;
            }
        }
        // Cut filters glide in the log domain.
        let glide = |cur: f32, target: f32| -> f32 {
            if cur.is_nan() {
                return target;
            }
            let (lc, lt) = (cur.ln(), target.ln());
            let n = (lc + (lt - lc) * amount).exp();
            if (n - target).abs() / target < 1e-3 {
                target
            } else {
                n
            }
        };
        let hp = glide(self.hp_f, self.p.low_cut.clamp(10.0, 2000.0));
        if hp != self.hp_f {
            self.hp_f = hp;
            let c = Coefs::highpass(self.sr, hp);
            self.hp[0].c = c;
            self.hp[1].c = c;
        }
        let lp = glide(self.lp_f, self.p.high_cut.clamp(500.0, 22000.0));
        if lp != self.lp_f {
            self.lp_f = lp;
            let c = if lp >= 19_900.0 {
                Coefs::identity()
            } else {
                Coefs::lowpass(self.sr, lp)
            };
            self.lp[0].c = c;
            self.lp[1].c = c;
        }
    }

    /// Effective settings for this block: the base moved by the modulators.
    fn modulate(&mut self, frames: usize, changed: bool) {
        let active = !self.base.mods.is_empty();
        let harmonic = self.base.mode != "simple"
            && self.base.harmony != "off"
            && !self.base.progression.is_empty();
        let refreshed = active || changed || harmonic || self.harm_shift != 0.0;
        if refreshed {
            self.p.clone_from(&self.base);
        }
        if active {
            self.mods.beats = self.beats;
            self.mods.apply(&mut self.p, frames as f32 / self.sr);
        }
        if refreshed && self.p.transpose != 0.0 {
            let k = (self.p.transpose.clamp(-24.0, 24.0) / 12.0).exp2();
            self.p.resonators.iter_mut().for_each(|r| r.root *= k);
            self.p.drums.iter_mut().for_each(|d| d.pitch *= k);
        }
        if refreshed {
            self.follow_harmony(harmonic, frames);
        }
        if self.p.mode == "simple" {
            self.p.drums.clear();
        }
        if let Some(mut live) = self.meter.live.try_lock() {
            match (active, live.as_mut()) {
                (true, Some(x)) => x.clone_from(&self.p),
                (true, None) => *live = Some(self.p.clone()),
                (false, _) => *live = None,
            }
        }
        for (a, v) in self.meter.mods.iter().zip(self.mods.values.iter()) {
            Meter::set(a, if active { *v } else { 0.0 });
        }
    }

    /// The resonances move through the progression in time with the tempo, gliding
    /// from chord to chord over the portamento.
    fn follow_harmony(&mut self, on: bool, frames: usize) {
        let mut target = 0.0;
        let mut chord = None;
        if on {
            let prog = &self.p.progression;
            let len = self.p.chord_beats.clamp(1.0, 64.0) as f64;
            let i = ((self.beats / len).floor() as i64).rem_euclid(prog.len() as i64) as usize;
            target = prog[i].shift.clamp(-24.0, 24.0);
            chord = Some(prog[i].chord);
        }
        if target != self.harm_target {
            // Each change of chord draws its own glide: up to a hundred times shorter than the set one.
            self.harm_target = target;
            let u = (self.harm_rng.next() + 1.0) * 0.5;
            self.harm_glide = (u * self.p.glide_spread.clamp(0.0, 1.0) * 0.01f32.ln()).exp();
        }
        let tau = self.p.portamento.clamp(0.0, 20.0) * self.harm_glide;
        let dt = frames as f32 / self.sr;
        self.harm_shift = if tau < 0.01 {
            target
        } else {
            target + (self.harm_shift - target) * (-dt / tau).exp()
        };
        if (self.harm_shift - target).abs() < 1e-3 {
            self.harm_shift = target;
        }
        if self.harm_shift == 0.0 && chord.is_none() {
            return;
        }
        let k = (self.harm_shift / 12.0).exp2();
        for r in self.p.resonators.iter_mut() {
            r.root *= k;
            if let Some(c) = chord {
                if r.chord != Chord::Shepard {
                    r.chord = c;
                }
            }
        }
    }

    /// Four tuned combs per channel turn the noise into a drone. Several
    /// resonators run in parallel, each level-matched; their mixes share the signal.
    #[inline]
    fn resonate(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (mut sum_l, mut sum_r, mut mix_sum) = (0.0f32, 0.0f32, 0.0f32);
        for (st, target) in self.res.iter_mut().zip(self.res_targets) {
            let mix = st.mix.next(target);
            if mix <= 0.0005 {
                continue;
            }
            let (mut wl, mut wr) = (0.0, 0.0);
            for v in 0..st.voices {
                let w = st.weight[v];
                wl += st.combs[0][v].process(l, st.g, st.b) * w;
                wr += st.combs[1][v].process(r, st.g, st.b) * w;
            }
            let g = st.agc.track(l * l + r * r, wl * wl + wr * wr).min(8.0);
            sum_l += wl * g * mix;
            sum_r += wr * g * mix;
            mix_sum += mix;
        }
        if mix_sum <= 0.0 {
            return (l, r);
        }
        let norm = mix_sum.max(1.0);
        let dry = 1.0 - mix_sum.min(1.0);
        (l * dry + sum_l / norm, r * dry + sum_r / norm)
    }

    #[inline]
    fn filter(&mut self, l: f32, r: f32, target: f32) -> (f32, f32) {
        let fm = self.filt_mix.next(target);
        if fm <= 0.0005 {
            return (l, r);
        }
        let mode = self.filt_mode;
        let k = self.svf[0].k;
        let pick = |(low, band, high): (f32, f32, f32)| match mode {
            FilterMode::Lp | FilterMode::Off => low,
            // Scaled so the band output peaks near unity whatever the resonance.
            FilterMode::Bp => band * k.sqrt(),
            FilterMode::Hp => high,
        };
        let yl = pick(self.svf[0].process(l));
        let yr = pick(self.svf[1].process(r));
        // Half-way loudness compensation: sweeps still breathe.
        let g = self
            .filt_agc
            .track(l * l + r * r, yl * yl + yr * yr)
            .sqrt()
            .clamp(0.3, 3.0);
        (l + (yl * g - l) * fm, r + (yr * g - r) * fm)
    }

    #[inline]
    fn distort(&mut self, l: f32, r: f32, target: f32, pre_target: f32, drive: f32) -> (f32, f32) {
        let dm = self.dist_mix.next(target);
        if dm <= 0.0005 {
            return (l, r);
        }
        let pre = self.dist_pre.next(pre_target);
        let mode = self.dist_mode;
        let shape = |x: f32, crusher: &mut Crusher| -> f32 {
            let x = x * 3.0;
            match mode {
                DistMode::Soft | DistMode::Off => shape_soft(x, pre),
                DistMode::Hard => shape_hard(x, pre),
                DistMode::Fold => shape_fold(x, pre),
                DistMode::Crush => crusher.process(x.clamp(-1.0, 1.0), drive),
            }
        };
        let yl = self.dist_tone[0].process(shape(l, &mut self.crush[0]));
        let yr = self.dist_tone[1].process(shape(r, &mut self.crush[1]));
        let g = self
            .dist_agc
            .track(l * l + r * r, yl * yl + yr * yr)
            .min(4.0);
        (l + (yl * g - l) * dm, r + (yr * g - r) * dm)
    }

    /// Fill an interleaved buffer of any length, one control block at a time.
    fn process(&mut self, out: &mut [f32], channels: usize, shared: &Shared) {
        for block in out.chunks_mut(BLOCK * channels.max(1)) {
            self.render(block, channels, shared);
        }
    }

    /// Pick up new settings and advance the modulators by `frames`.
    fn sync(&mut self, shared: &Shared, frames: usize) {
        let version = shared.version.load(Ordering::Acquire);
        let mut changed = false;
        if version != self.seen {
            if let Some(s) = shared.settings.try_read() {
                self.base.clone_from(&s);
                self.seen = version;
                changed = true;
            }
        }
        self.modulate(frames, changed);
    }

    fn catch_up(&mut self, shared: &Shared) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.caught_up).as_secs_f32();
        self.caught_up = now;
        self.beats += (elapsed * self.p.bpm / 60.0) as f64;
        self.sync(shared, (elapsed * self.sr) as usize);
    }

    fn render(&mut self, out: &mut [f32], channels: usize, shared: &Shared) {
        let frames = out.len() / channels.max(1);
        self.sync(shared, frames);
        // ~10 ms block → reach 1 - e^-1 of the new EQ in ~40 ms.
        let block_amt = 1.0 - (-(frames as f32) / (0.04 * self.sr)).exp();
        self.update_filters(block_amt);
        self.update_colour(block_amt, frames as f32 / self.sr);

        let p = &self.p;
        self.res_targets = [0.0; MAX_RES];
        for (t, rp) in self.res_targets.iter_mut().zip(&p.resonators) {
            *t = if rp.on { rp.mix.clamp(0.0, 1.0) } else { 0.0 };
        }
        let filt_t = if p.filter_mode == FilterMode::Off {
            0.0
        } else {
            1.0
        };
        let dist_t = if p.dist_mode == DistMode::Off {
            0.0
        } else {
            p.dist_mix.clamp(0.0, 1.0)
        };
        let drive = p.dist_drive.clamp(0.0, 1.0);
        let pre_t = 1.0 + drive * drive * 30.0;
        let fade_step = 1.0 / (p.fade.max(0.02) * self.sr);
        let env_target = if p.playing { 1.0 } else { 0.0 };
        let breath_inc = p.breath_rate.clamp(0.005, 2.0) / self.sr;
        let vol_t = p.volume.clamp(0.0, 1.0).powf(2.0);
        let col_t = p.color.clamp(0.0, 1.0);
        let pan_t = p.pan.clamp(-1.0, 1.0);
        let wid_t = p.width.clamp(0.0, 1.0);
        let mix_t = p.reverb_mix.clamp(0.0, 1.0);
        let bd_t = p.breath_depth.clamp(0.0, 1.0);
        let size = p.reverb_size.clamp(0.0, 1.0);
        let damp = p.reverb_damp.clamp(0.0, 1.0);
        let rev_width = p.reverb_width.clamp(0.0, 1.0);
        let predelay = p.reverb_predelay.clamp(0.0, 240.0);

        // Drums: those struck by hand, then the ones that keep time while playing.
        self.drums.set(&self.p.drums);
        if let Some(mut hits) = shared.hits.try_lock() {
            for id in hits.drain(..) {
                if let Some(d) = self.p.drums.iter().find(|d| d.id == id) {
                    self.drums.hit(d, 1.0);
                }
            }
        }
        let hall = self.p.hall();
        let pattern = self.p.playing
            && self.p.drums.iter().any(|d| {
                d.on && match d.pattern.as_str() {
                    "hand" => false,
                    "pulse" => d.every > 0.0,
                    "risset" => true,
                    _ => !d.steps.is_empty(),
                }
            });
        // A Risset clock restarts when its drum leaves the pattern.
        let drums = &self.p.drums;
        self.rissets
            .retain(|r| drums.iter().any(|d| d.id == r.id && d.pattern == "risset"));
        let beat_step = (self.p.bpm.clamp(20.0, 300.0) / 60.0 / self.sr) as f64;
        // Pressing play starts a new bar: the first stroke lands at once.
        if self.p.playing && !self.was_playing {
            self.beats = -beat_step * 0.5;
        }
        self.was_playing = self.p.playing;
        let drums_live = pattern || self.drums.busy();

        // Fully silent and settled: skip the work, and offer to stop the stream.
        if self.env <= 0.0 && env_target == 0.0 && !drums_live {
            out.fill(0.0);
            self.level = 0.0;
            Meter::set(&self.meter.level, 0.0);
            Meter::set(&self.meter.env, 0.0);
            if !self.meter.idle.swap(true, Ordering::Relaxed) {
                shared.wake();
            }
            return;
        }
        self.meter.idle.store(false, Ordering::Relaxed);

        // Bands that would pass the signal through untouched are skipped.
        let mut eq_active = [0usize; 10];
        let mut eq_n = 0;
        for (i, (bl, br)) in self.eq_l.iter().zip(&self.eq_r).enumerate() {
            if !(bl.is_bypass() && br.is_bypass()) {
                eq_active[eq_n] = i;
                eq_n += 1;
            }
        }
        let eq_active = &eq_active[..eq_n];
        let lp_on = !(self.lp[0].is_bypass() && self.lp[1].is_bypass());

        let mut energy = 0.0f32;
        let mut breath_g = 1.0;
        for frame in out.chunks_exact_mut(channels.max(1)) {
            let before = self.beats;
            self.beats += beat_step;
            if pattern {
                self.keep_time(before);
            }
            if self.env < env_target {
                self.env = (self.env + fade_step).min(1.0);
            } else if self.env > env_target {
                self.env = (self.env - fade_step).max(0.0);
            }
            // Raised-cosine fade shape sounds smoother than linear.
            let env = self.env_gain.get(self.env, |e| 0.5 - 0.5 * (PI * e).cos());

            let col = self.color.next(col_t);
            let mut l = self.src_l.next(col);
            let mut r = self.src_r.next(col);

            // Stereo width via mid/side, compensated so loudness stays put.
            let w = self.width.next(wid_t);
            let m = (l + r) * 0.5;
            let s = (l - r) * 0.5;
            let comp = self.width_comp.get(w, |w| (2.0 / (1.0 + w * w)).sqrt());
            l = (m + s * w) * comp;
            r = (m - s * w) * comp;

            for &i in eq_active {
                l = self.eq_l[i].process(l);
                r = self.eq_r[i].process(r);
            }
            l = self.hp[0].process(l);
            r = self.hp[1].process(r);
            if lp_on {
                l = self.lp[0].process(l);
                r = self.lp[1].process(r);
            }

            (l, r) = self.resonate(l, r);
            (l, r) = self.filter(l, r, filt_t);
            (l, r) = self.distort(l, r, dist_t, pre_t, drive);

            // Breathing: a slow swell eased so it lingers at the top, like a wave.
            self.breath_phase += breath_inc;
            if self.breath_phase >= 1.0 {
                self.breath_phase -= 1.0;
            }
            let bd = self.breath_depth.next(bd_t);
            breath_g = if bd == 0.0 {
                1.0
            } else {
                let wave = 0.5 - 0.5 * (2.0 * PI * self.breath_phase).cos();
                1.0 - bd * (1.0 - wave * wave * (3.0 - 2.0 * wave))
            };
            l *= breath_g;
            r *= breath_g;

            let mix = self.reverb_mix.next(mix_t);
            if mix > 0.0005 {
                let (wl, wr) = self.reverb.process(l, r, size, damp, rev_width, predelay);
                let dry = self.reverb_dry.get(mix, |m| (1.0 - m * m).sqrt());
                l = l * dry + wl * mix * 2.2;
                r = r * dry + wr * mix * 2.2;
            }

            // Equal-power balance.
            let pan = self.pan.next(pan_t);
            let (gl, gr) = self.pan_gains.get(pan, |pan| {
                let th = (pan + 1.0) * FRAC_PI_4;
                (th.cos() * SQRT_2, th.sin() * SQRT_2)
            });
            l *= gl;
            r *= gr;

            let master = self.volume.next(vol_t) * 1.6;
            let vol = master * env;
            let (dl, dr) = if drums_live {
                self.drums.next(&hall)
            } else {
                (0.0, 0.0)
            };
            l = soft_clip(l * vol + dl * master);
            r = soft_clip(r * vol + dr * master);
            energy += l * l + r * r;

            frame[0] = l;
            if let Some((right, rest)) = frame[1..].split_first_mut() {
                *right = r;
                rest.fill(0.0);
            }
        }
        let rms = (energy / (2.0 * frames.max(1) as f32)).sqrt();
        self.level = self.level * 0.6 + rms * 0.4;
        Meter::set(&self.meter.level, self.level);
        Meter::set(&self.meter.breath, breath_g);
        Meter::set(&self.meter.env, self.env);
        Meter::set(&self.meter.drum, self.drums.env);
    }

    /// Strike every drum whose beat falls between `before` and now; the bar's first beat is accented.
    #[inline]
    fn keep_time(&mut self, before: f64) {
        let now = self.beats;
        let bps = (self.p.bpm.clamp(20.0, 300.0) / 60.0) as f64;
        let crossed = |len: f64| (now / len).floor() > (before / len).floor();
        for d in self.p.drums.iter().filter(|d| d.on) {
            match d.pattern.as_str() {
                "hand" => {}
                "risset" => {
                    let r = match self.rissets.iter().position(|r| r.id == d.id) {
                        Some(i) => &mut self.rissets[i],
                        None => {
                            self.rissets.push(Risset::new(d.id));
                            self.rissets.last_mut().expect("just pushed")
                        }
                    };
                    let drums = &mut self.drums;
                    r.advance(d, bps, self.sr as f64, |d, v| drums.hit(d, v));
                }
                "pulse" => {
                    if d.every > 0.0 && crossed(d.every as f64) {
                        self.drums.hit(d, if crossed(4.0) { 1.0 } else { 0.8 });
                    }
                }
                _ => {
                    let step = d.step_beats.clamp(1.0 / 12.0, 4.0) as f64;
                    if !d.steps.is_empty() && crossed(step) {
                        let i = ((now / step).floor() as i64).rem_euclid(d.steps.len() as i64);
                        let v = d.steps[i as usize].clamp(0.0, 1.0);
                        if v > 0.001 {
                            self.drums.hit(d, v);
                        }
                    }
                }
            }
        }
    }
}

fn build_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: cpal::SampleFormat,
    shared: &Arc<Shared>,
    engine: &Arc<Mutex<Engine>>,
) -> Result<cpal::Stream, String> {
    let channels = config.channels as usize;
    let (shared, engine) = (shared.clone(), engine.clone());
    // The lock is only ever held elsewhere while the stream is stopped.
    let fill = move |data: &mut [f32]| match engine.try_lock() {
        Some(mut e) => e.process(data, channels, &shared),
        None => data.fill(0.0),
    };
    let err = |e| eprintln!("rumor: stream error: {e}");
    match format {
        cpal::SampleFormat::F32 => {
            device.build_output_stream(config, move |data: &mut [f32], _| fill(data), err, None)
        }
        cpal::SampleFormat::I16 => {
            // Render in f32 and convert.
            let mut scratch: Vec<f32> = Vec::new();
            device.build_output_stream(
                config,
                move |data: &mut [i16], _| {
                    scratch.resize(data.len(), 0.0);
                    fill(&mut scratch);
                    for (d, s) in data.iter_mut().zip(&scratch) {
                        *d = (s * i16::MAX as f32) as i16;
                    }
                },
                err,
                None,
            )
        }
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| e.to_string())
}

/// Start the output stream on its own thread (cpal streams are not Send on macOS).
/// The thread then sleeps, waking only to stop the stream once the sound has faded
/// out and to start it again on play.
pub fn start(shared: Arc<Shared>, meter: Arc<Meter>) {
    std::thread::Builder::new()
        .name("rumor-audio".into())
        .spawn(move || {
            let host = cpal::default_host();
            let Some(device) = host.default_output_device() else {
                eprintln!("rumor: no output device");
                return;
            };
            let Ok(supported) = device.default_output_config() else {
                eprintln!("rumor: no output config");
                return;
            };
            let format = supported.sample_format();
            let config: cpal::StreamConfig = supported.config();
            let mut large = config.clone();
            if let cpal::SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
                large.buffer_size = cpal::BufferSize::Fixed(DEVICE_BUFFER.clamp(min, max));
            }
            let sr = config.sample_rate.0 as f32;
            let engine = Arc::new(Mutex::new(Engine::new(sr, &shared, meter.clone())));
            let stream = build_stream(&device, &large, format, &shared, &engine)
                .or_else(|_| build_stream(&device, &config, format, &shared, &engine));
            let stream = match stream {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("rumor: cannot open stream: {e}");
                    return;
                }
            };
            let _ = shared.engine.set(engine.clone());
            let _ = shared.waker.set(std::thread::current());
            let mut running = false;
            loop {
                let wanted = !meter.idle.load(Ordering::Relaxed)
                    || shared.read().playing
                    || !shared.hits.lock().is_empty();
                if wanted && !running {
                    shared.catch_up();
                    shared.stopped.store(false, Ordering::Release);
                    match stream.play() {
                        Ok(()) => running = true,
                        Err(e) => eprintln!("rumor: cannot start the stream: {e}"),
                    }
                } else if !wanted && running {
                    match stream.pause() {
                        Ok(()) => {
                            running = false;
                            engine.lock().caught_up = Instant::now();
                            shared.stopped.store(true, Ordering::Release);
                        }
                        Err(e) => eprintln!("rumor: cannot stop the stream: {e}"),
                    }
                }
                std::thread::park();
            }
        })
        .expect("audio thread");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drum::Drum;
    use crate::settings::{Chord, HarmonyStep, Resonator};

    const SR: f32 = 48000.0;

    fn engine(s: Settings) -> (Engine, Shared) {
        let shared = Shared::new(s);
        (Engine::new(SR, &shared, Arc::new(Meter::default())), shared)
    }

    /// Peak of each 0.1 s window over `seconds`, stereo interleaved.
    fn peaks(e: &mut Engine, shared: &Shared, seconds: f32) -> Vec<f32> {
        let mut buf = vec![0.0f32; (SR * 0.1) as usize * 2];
        (0..(seconds * 10.0) as usize)
            .map(|_| {
                e.process(&mut buf, 2, shared);
                assert!(buf.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
                buf.iter().fold(0.0f32, |a, v| a.max(v.abs()))
            })
            .collect()
    }

    #[test]
    fn a_drum_struck_while_paused_sounds_then_lets_the_stream_stop() {
        let s = Settings {
            volume: 0.8,
            drums: vec![Drum::default()],
            ..Default::default()
        };
        let (mut e, shared) = engine(s);
        peaks(&mut e, &shared, 0.3);
        assert!(
            e.meter.idle.load(Ordering::Relaxed),
            "silent before the hit"
        );
        shared.hit(1);
        let p = peaks(&mut e, &shared, 25.0);
        assert!(
            p[..5].iter().any(|v| *v > 0.1),
            "the hit is heard: {:?}",
            &p[..5]
        );
        assert!(
            !e.drums.busy() && e.meter.idle.load(Ordering::Relaxed),
            "the tail ends and the stream may stop"
        );
    }

    #[test]
    fn the_pattern_keeps_time() {
        // 120 BPM, a hit every 2 beats: a stroke each second.
        let drum = Drum {
            every: 2.0,
            decay: 0.3,
            send: 0.0,
            ensemble: 1.0,
            ..Drum::default()
        };
        let s = Settings {
            playing: true,
            volume: 0.0,
            bpm: 120.0,
            drums: vec![drum],
            ..Default::default()
        };
        let (mut e, shared) = engine(s);
        let mut buf = vec![0.0f32; 480 * 2];
        let mut onsets = Vec::new();
        let mut prev = 0.0f32;
        for block in 0..(SR as usize * 4 / 480) {
            e.process(&mut buf, 2, &shared);
            let env = e.drums.env;
            if env > 0.05 && prev < 0.01 {
                onsets.push(block as f32 * 480.0 / SR);
            }
            prev = env;
        }
        assert_eq!(onsets.len(), 4, "{onsets:?}");
        for w in onsets.windows(2) {
            assert!((w[1] - w[0] - 1.0).abs() < 0.02, "{onsets:?}");
        }
    }

    #[test]
    fn step_patterns_play_their_steps() {
        // 120 BPM, sixteenths, strong-rest-rest-soft: two strokes a beat, four a second.
        let drum = Drum {
            pattern: "custom".into(),
            steps: vec![1.0, 0.0, 0.0, 0.5],
            decay: 0.2,
            send: 0.0,
            ensemble: 1.0,
            ..Drum::default()
        };
        let s = Settings {
            playing: true,
            volume: 0.0,
            bpm: 120.0,
            drums: vec![drum],
            ..Default::default()
        };
        let (mut e, shared) = engine(s);
        let mut buf = vec![0.0f32; 240 * 2];
        let (mut onsets, mut prev) = (0, 0.0f32);
        for _ in 0..(SR as usize * 2 / 240) {
            e.process(&mut buf, 2, &shared);
            if e.drums.env > prev * 1.5 + 0.02 {
                onsets += 1;
            }
            prev = e.drums.env;
        }
        assert_eq!(onsets, 8);
    }

    #[test]
    fn a_shepard_resonance_keeps_climbing_at_a_steady_level() {
        let s = Settings {
            playing: true,
            volume: 0.7,
            resonators: vec![Resonator {
                chord: Chord::Shepard,
                rise: 1.0,
                mix: 1.0,
                root: 110.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let (mut e, shared) = engine(s);
        let p = peaks(&mut e, &shared, 20.0); // several octaves of climb at 3 s each
        let rms: Vec<f32> = p[30..].to_vec();
        let (lo, hi) = (
            rms.iter().cloned().fold(1.0, f32::min),
            rms.iter().cloned().fold(0.0, f32::max),
        );
        assert!(lo > 0.05 && hi / lo < 2.5, "level wanders: {lo}..{hi}");
        assert!(e.res[0].climb >= 0.0 && e.res[0].climb < 1.0);
    }

    #[test]
    fn the_harmony_moves_the_resonances_through_the_progression_on_the_beat() {
        // 120 BPM, a chord every 4 beats (2 s), no portamento: the root follows the shifts.
        let s = Settings {
            playing: true,
            bpm: 120.0,
            resonators: vec![Resonator {
                root: 110.0,
                ..Default::default()
            }],
            harmony: "custom".into(),
            progression: vec![
                HarmonyStep {
                    shift: 0.0,
                    chord: Chord::Minor,
                },
                HarmonyStep {
                    shift: 8.0,
                    chord: Chord::Major,
                },
            ],
            chord_beats: 4.0,
            portamento: 0.0,
            ..Default::default()
        };
        let (mut e, shared) = engine(s);
        let mut buf = vec![0.0f32; 480 * 2];
        let mut seen = Vec::new();
        for _ in 0..(SR as usize * 5 / 480) {
            e.process(&mut buf, 2, &shared);
            let r = &e.p.resonators[0];
            let step = (r.root, r.chord);
            if seen.last() != Some(&step) {
                seen.push(step);
            }
        }
        let up = 110.0 * (8.0f32 / 12.0).exp2();
        assert!(seen.len() >= 3, "{seen:?}");
        assert!((seen[0].0 - 110.0).abs() < 0.01 && seen[0].1 == Chord::Minor);
        assert!(
            (seen[1].0 - up).abs() < 0.05 && seen[1].1 == Chord::Major,
            "{seen:?}"
        );
    }

    #[test]
    fn each_change_of_chord_draws_its_own_glide() {
        // A chord every 2 beats at 120 BPM; glides up to 0.4 s with full spread.
        let s = Settings {
            playing: true,
            bpm: 120.0,
            resonators: vec![Resonator {
                root: 110.0,
                ..Default::default()
            }],
            harmony: "custom".into(),
            progression: vec![
                HarmonyStep {
                    shift: 0.0,
                    chord: Chord::Minor,
                },
                HarmonyStep {
                    shift: 12.0,
                    chord: Chord::Minor,
                },
            ],
            chord_beats: 2.0,
            portamento: 0.4,
            glide_spread: 1.0,
            ..Default::default()
        };
        let (mut e, shared) = engine(s);
        let mut buf = vec![0.0f32; 128 * 2];
        let (mut times, mut since, mut target) = (Vec::new(), 0usize, 0.0f32);
        for _ in 0..(SR as usize * 20 / 128) {
            e.process(&mut buf, 2, &shared);
            if e.harm_target != target {
                target = e.harm_target;
                since = 0;
            }
            since += 128;
            if since > 0 && (e.harm_shift - target).abs() < 6.0 && since < usize::MAX / 2 {
                times.push(since as f32 / SR);
                since = usize::MAX / 2;
            }
        }
        let (lo, hi) = (
            times.iter().cloned().fold(9.0, f32::min),
            times.iter().cloned().fold(0.0, f32::max),
        );
        assert!(
            times.len() >= 15 && hi > lo * 4.0,
            "glides all alike: {times:?}"
        );
    }

    #[test]
    fn simple_mode_silences_drums_and_harmony() {
        let s = Settings {
            playing: true,
            mode: "simple".into(),
            drums: vec![Drum {
                every: 1.0,
                ..Drum::default()
            }],
            resonators: vec![Resonator {
                root: 110.0,
                ..Default::default()
            }],
            harmony: "custom".into(),
            progression: vec![HarmonyStep {
                shift: 5.0,
                chord: Chord::Major,
            }],
            ..Default::default()
        };
        let (mut e, shared) = engine(s);
        shared.hit(1);
        peaks(&mut e, &shared, 2.0);
        assert!(!e.drums.busy());
        assert!((e.p.resonators[0].root - 110.0).abs() < 0.01);
    }

    #[test]
    fn renders_finite_and_bounded() {
        let s = Settings {
            playing: true,
            volume: 1.0,
            eq: [12.0; 10],
            reverb_mix: 1.0,
            breath_depth: 1.0,
            resonators: vec![
                Resonator {
                    id: 1,
                    mix: 1.0,
                    feedback: 1.0,
                    ..Default::default()
                },
                Resonator {
                    id: 2,
                    mix: 0.8,
                    root: 330.0,
                    ..Default::default()
                },
            ],
            filter_mode: FilterMode::Bp,
            filter_res: 1.0,
            dist_mode: DistMode::Fold,
            dist_drive: 1.0,
            ..Default::default()
        };
        let (mut e, shared) = engine(s);
        let mut buf = vec![0.0f32; 1024];
        for _ in 0..400 {
            e.process(&mut buf, 2, &shared);
            assert!(buf.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        }
    }

    #[test]
    fn resonator_is_pitched_and_level_matched() {
        let run = |resonators: Vec<Resonator>| -> (f32, Vec<f32>) {
            let s = Settings {
                playing: true,
                volume: 0.7,
                fade: 0.02,
                resonators,
                ..Default::default()
            };
            let (mut e, shared) = engine(s);
            let mut buf = vec![0.0f32; 1024];
            let mut mono = Vec::new();
            for i in 0..200 {
                e.process(&mut buf, 2, &shared);
                if i > 100 {
                    mono.extend(buf.chunks(2).map(|c| c[0]));
                }
            }
            let rms = (mono.iter().map(|v| v * v).sum::<f32>() / mono.len() as f32).sqrt();
            (rms, mono)
        };
        let (dry, _) = run(Vec::new());
        let (wet, x) = run(vec![Resonator {
            mix: 1.0,
            root: 110.0,
            feedback: 0.8,
            bright: 0.5,
            detune: 0.0,
            chord: Chord::Unison,
            ..Default::default()
        }]);
        let ratio = wet / dry;
        assert!(ratio > 0.5 && ratio < 2.0, "level ratio {ratio}");
        // Normalised autocorrelation at the 110 Hz period should be strong.
        let lag = (SR / 110.0).round() as usize;
        let ac = |l: usize| -> f32 {
            let (a, b) = x
                .iter()
                .zip(&x[l..])
                .fold((0.0f32, 0.0f32), |(a, b), (u, v)| (a + u * v, b + u * u));
            a / b
        };
        let at_period = ac(lag).max(ac(lag + 1)).max(ac(lag - 1));
        let off = ac(lag / 2 + 37);
        assert!(at_period > 0.5, "autocorr at period {at_period}, off {off}");
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use crate::settings::{Chord, Modulator, Resonator, Shape};

    /// Four resonators, filter, distortion, reverb, breathing and six modulators.
    fn heavy() -> Settings {
        let res = |id, root, chord| Resonator {
            id,
            root,
            chord,
            mix: 0.6,
            feedback: 0.9,
            ..Default::default()
        };
        let m = |id, shape, target: &str| Modulator {
            id,
            shape,
            target: target.into(),
            rate: 0.3,
            depth: 0.5,
            ..Default::default()
        };
        Settings {
            playing: true,
            eq: [3.0, -2.0, 4.0, 0.0, 1.0, -3.0, 2.0, 0.0, -1.0, 2.0],
            reverb_mix: 0.4,
            breath_depth: 0.4,
            resonators: vec![
                res(1, 110.0, Chord::Fifth),
                res(2, 165.0, Chord::Major),
                res(3, 220.0, Chord::Minor),
                res(4, 82.0, Chord::Seventh),
            ],
            filter_mode: FilterMode::Bp,
            filter_res: 0.6,
            dist_mode: DistMode::Soft,
            dist_drive: 0.5,
            dist_tone: 6000.0,
            mods: vec![
                m(1, Shape::Perlin, "filterFreq"),
                m(2, Shape::Smooth, "eq"),
                m(3, Shape::Sine, "res2.root"),
                m(4, Shape::Steps, "pan"),
                m(5, Shape::Triangle, "lowCut"),
                m(6, Shape::Sine, "mod1.rate"),
            ],
            ..Default::default()
        }
    }

    /// Seconds of audio rendered per second of CPU, best of several runs.
    fn realtime(s: &Settings) -> f64 {
        let secs = 10.0;
        let mut best = 0.0f64;
        for _ in 0..5 {
            let shared = Shared::new(s.clone());
            let mut e = Engine::new(48000.0, &shared, Arc::new(Meter::default()));
            let mut buf = vec![0.0f32; DEVICE_BUFFER as usize * 2];
            let t = Instant::now();
            for _ in 0..(secs * 48000.0) as usize / DEVICE_BUFFER as usize {
                e.process(&mut buf, 2, &shared);
            }
            best = best.max(secs / t.elapsed().as_secs_f64());
        }
        best
    }

    #[test]
    #[ignore = "benchmark: cargo test --release -- --ignored --nocapture"]
    fn realtime_factor() {
        let plain = Settings {
            playing: true,
            ..Default::default()
        };
        println!("heavy: {:.0}x realtime", realtime(&heavy()));
        println!("plain: {:.0}x realtime", realtime(&plain));
    }
}
