//! LFOs and random LFOs that move the controls, evaluated on the audio thread
//! so they keep running while the window is hidden.

use crate::drum::Drum;
use crate::dsp::Rng;
use crate::settings::{Modulator, Resonator, Settings, Shape};
use std::borrow::Cow;
use std::f32::consts::PI;

pub const MAX_MODS: usize = 8;

/// The `eq` target drives the ten bands with ten decorrelated channels.
const BANDS: usize = 10;
/// Phase offset between neighbouring channels of an `eq` modulator.
const BAND_SPREAD: f64 = 0.137;
/// Longest repeating sequence of a random modulator.
const MAX_LOOP: usize = 16;

/// Travel of a modulatable value. Full depth sweeps half of it each way.
#[derive(Clone, Copy)]
struct Range {
    lo: f32,
    hi: f32,
    log: bool,
}

const fn lin(lo: f32, hi: f32) -> Range {
    Range { lo, hi, log: false }
}

const fn log(lo: f32, hi: f32) -> Range {
    Range { lo, hi, log: true }
}

const UNIT: Range = lin(0.0, 1.0);

impl Range {
    /// Move `x` by `amount` (−1..1) of half the travel; log ranges move in ratio.
    fn shift(self, x: f32, amount: f32) -> f32 {
        if self.log {
            let half = (self.hi / self.lo).ln() * 0.5;
            (x.max(self.lo).ln() + amount * half)
                .exp()
                .clamp(self.lo, self.hi)
        } else {
            (x + amount * (self.hi - self.lo) * 0.5).clamp(self.lo, self.hi)
        }
    }
}

/// A modulatable setting (camelCase key) and its travel.
fn setting<'a>(s: &'a mut Settings, key: &str) -> Option<(&'a mut f32, Range)> {
    Some(match key {
        "volume" => (&mut s.volume, UNIT),
        "color" => (&mut s.color, UNIT),
        "eqQ" => (&mut s.eq_q, log(0.3, 4.0)),
        "lowCut" => (&mut s.low_cut, log(20.0, 1000.0)),
        "highCut" => (&mut s.high_cut, log(1000.0, 20000.0)),
        "pan" => (&mut s.pan, lin(-1.0, 1.0)),
        "width" => (&mut s.width, UNIT),
        "reverbMix" => (&mut s.reverb_mix, UNIT),
        "reverbSize" => (&mut s.reverb_size, UNIT),
        "reverbDamp" => (&mut s.reverb_damp, UNIT),
        "reverbWidth" => (&mut s.reverb_width, UNIT),
        "reverbPredelay" => (&mut s.reverb_predelay, lin(0.0, 200.0)),
        "breathDepth" => (&mut s.breath_depth, UNIT),
        "breathRate" => (&mut s.breath_rate, log(0.02, 0.5)),
        "filterFreq" => (&mut s.filter_freq, log(30.0, 18000.0)),
        "filterRes" => (&mut s.filter_res, UNIT),
        "distDrive" => (&mut s.dist_drive, UNIT),
        "distTone" => (&mut s.dist_tone, log(500.0, 20000.0)),
        "distMix" => (&mut s.dist_mix, UNIT),
        "palHue" => (&mut s.pal_hue, lin(0.0, 360.0)),
        "palSpan" => (&mut s.pal_span, lin(-360.0, 360.0)),
        "palSat" => (&mut s.pal_sat, UNIT),
        "palLight" => (&mut s.pal_light, UNIT),
        "palDrift" => (&mut s.pal_drift, UNIT),
        "palSpread" => (&mut s.pal_spread, UNIT),
        "vStrands" => (&mut s.v_strands, UNIT),
        "vGrain" => (&mut s.v_grain, UNIT),
        "vSpeed" => (&mut s.v_speed, UNIT),
        "vTrail" => (&mut s.v_trail, UNIT),
        "vWeight" => (&mut s.v_weight, UNIT),
        "vHeight" => (&mut s.v_height, UNIT),
        "vTwist" => (&mut s.v_twist, UNIT),
        "bpm" => (&mut s.bpm, log(40.0, 200.0)),
        "transpose" => (&mut s.transpose, lin(-12.0, 12.0)),
        "drumHallMix" => (&mut s.drum_hall_mix, UNIT),
        "drumHallSize" => (&mut s.drum_hall_size, UNIT),
        "drumHallDecay" => (&mut s.drum_hall_decay, log(0.3, 15.0)),
        "drumHallDamp" => (&mut s.drum_hall_damp, UNIT),
        "drumHallPredelay" => (&mut s.drum_hall_predelay, lin(0.0, 190.0)),
        _ => return None,
    })
}

/// A modulatable resonator parameter and its travel.
fn resonator_param<'a>(r: &'a mut Resonator, param: &str) -> Option<(&'a mut f32, Range)> {
    Some(match param {
        "mix" => (&mut r.mix, UNIT),
        "root" => (&mut r.root, log(27.5, 880.0)),
        "feedback" => (&mut r.feedback, UNIT),
        "bright" => (&mut r.bright, UNIT),
        "detune" => (&mut r.detune, UNIT),
        "rise" => (&mut r.rise, lin(-1.0, 1.0)),
        _ => return None,
    })
}

/// A modulatable drum parameter and its travel.
fn drum_param<'a>(d: &'a mut Drum, param: &str) -> Option<(&'a mut f32, Range)> {
    Some(match param {
        "pitch" => (&mut d.pitch, log(20.0, 160.0)),
        "bend" => (&mut d.bend, UNIT),
        "bendTime" => (&mut d.bend_time, log(0.005, 1.0)),
        "decay" => (&mut d.decay, log(0.2, 12.0)),
        "tone" => (&mut d.tone, UNIT),
        "damping" => (&mut d.damping, UNIT),
        "hardness" => (&mut d.hardness, UNIT),
        "strike" => (&mut d.strike, UNIT),
        "slap" => (&mut d.slap, UNIT),
        "body" => (&mut d.body, UNIT),
        "bass" => (&mut d.bass, UNIT),
        "drive" => (&mut d.drive, UNIT),
        "level" => (&mut d.level, UNIT),
        "pan" => (&mut d.pan, lin(-1.0, 1.0)),
        "ensemble" => (&mut d.ensemble, lin(1.0, 8.0)),
        "loose" => (&mut d.loose, UNIT),
        "spread" => (&mut d.spread, UNIT),
        "send" => (&mut d.send, UNIT),
        "rissetBars" => (&mut d.risset_bars, log(2.0, 64.0)),
        _ => return None,
    })
}

/// Parameters of a modulator that other modulators may move, in offset order.
const MOD_PARAMS: [&str; 9] = [
    "rate", "depth", "phase", "walk", "jitter", "chance", "glide", "mutate", "rough",
];
type Offsets = [f32; MOD_PARAMS.len()];

/// `{prefix}{id}.{param}` → (id, param).
fn split_target<'a>(target: &'a str, prefix: &str) -> Option<(u32, &'a str)> {
    let (id, param) = target.strip_prefix(prefix)?.split_once('.')?;
    Some((id.parse().ok()?, param))
}

/// `mod{id}.{param}` → (id, index into `MOD_PARAMS`).
fn mod_target(target: &str) -> Option<(u32, usize)> {
    let (id, param) = split_target(target, "mod")?;
    Some((id, MOD_PARAMS.iter().position(|p| *p == param)?))
}

/// Move a modulator's own parameters by the offsets other modulators put on it.
fn offset_params(m: &mut Modulator, o: &Offsets) {
    // Rate moves in ratio: full depth spans a factor of √800 each way.
    m.rate = (m.rate.max(0.001).ln() + o[0] * 800f32.ln() * 0.5)
        .exp()
        .clamp(0.005, 16.0);
    m.depth = (m.depth + o[1]).clamp(0.0, 1.0);
    m.phase = (m.phase + o[2]).rem_euclid(1.0);
    m.walk = (m.walk + o[3]).clamp(0.0, 1.0);
    m.jitter = (m.jitter + o[4]).clamp(0.0, 1.0);
    m.chance = (m.chance + o[5]).clamp(0.0, 1.0);
    m.glide = (m.glide + o[6]).clamp(0.0, 1.0);
    m.mutate = (m.mutate + o[7]).clamp(0.0, 1.0);
    m.rough = (m.rough + o[8]).clamp(0.0, 1.0);
}

// ---------------------------------------------------------------- Perlin

#[inline]
fn hash(i: i64, seed: u32) -> f32 {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (seed as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    ((x >> 40) as f32 / (1u64 << 23) as f32) - 1.0
}

/// 1-D gradient (Perlin) noise, roughly −1..1.
fn perlin(x: f64, seed: u32) -> f32 {
    let i = x.floor();
    let f = (x - i) as f32;
    let i = i as i64;
    let (g0, g1) = (hash(i, seed), hash(i + 1, seed));
    let fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = g0 * f;
    let b = g1 * (f - 1.0);
    (a + (b - a) * fade) * 2.0
}

/// Fractal sum of Perlin octaves, normalised to about −1..1.
fn fbm(x: f64, octaves: u32, rough: f32, seed: u32) -> f32 {
    let persistence = 0.25 + 0.55 * rough.clamp(0.0, 1.0);
    let (mut sum, mut norm, mut amp, mut freq) = (0.0f32, 0.0f32, 1.0f32, 1.0f64);
    for o in 0..octaves.clamp(1, 6) {
        sum += amp * perlin(x * freq + o as f64 * 13.17, seed.wrapping_add(o * 977));
        norm += amp;
        amp *= persistence;
        freq *= 2.0;
    }
    (sum / norm * 1.6).clamp(-1.0, 1.0)
}

/// Periodic shapes, `x` the phase in 0..1.
fn periodic(shape: Shape, x: f32) -> f32 {
    match shape {
        Shape::Sine => (2.0 * PI * x).sin(),
        Shape::Triangle => 1.0 - 4.0 * (x - 0.5).abs(),
        Shape::Square => {
            if x < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        _ => 2.0 * x - 1.0,
    }
}

// ---------------------------------------------------------------- random streams

/// State of one random stream (one per channel of a modulator).
#[derive(Clone, Copy)]
struct Chan {
    started: bool,
    /// Position inside the current step, 0..1.
    t: f32,
    /// Length of the current step, in nominal cycles (jitter stretches it).
    dur: f32,
    step: u64,
    prev: f32,
    next: f32,
    /// The looped sequence and which of its cells were written.
    seq: [f32; MAX_LOOP],
    filled: u16,
}

impl Chan {
    const EMPTY: Chan = Chan {
        started: false,
        t: 0.0,
        dur: 1.0,
        step: 0,
        prev: 0.0,
        next: 0.0,
        seq: [0.0; MAX_LOOP],
        filled: 0,
    };

    /// Advance by `cycles` nominal cycles and return the current value.
    fn advance(&mut self, m: &Modulator, rng: &mut Rng, cycles: f32, start: f32) -> f32 {
        if !self.started {
            self.started = true;
            self.t = start;
            // An arc sets out from the base value itself.
            self.prev = if m.shape == Shape::Arch {
                0.0
            } else {
                draw(rng, &m.dist)
            };
            self.next = self.prev;
            self.next = next_value(self, m, rng);
        }
        self.t += cycles / self.dur;
        while self.t >= 1.0 {
            self.t -= 1.0;
            self.step += 1;
            // Jitter: each step lasts between ~0.1× and ~1.9× a cycle.
            let j = m.jitter.clamp(0.0, 1.0);
            self.dur = (1.0 + j * 0.9 * rng.next()).max(0.1);
            self.prev = self.next;
            self.next = next_value(self, m, rng);
        }
        if m.shape == Shape::Arch {
            let e = 0.5 - 0.5 * (PI * self.t.min(1.0)).cos();
            return self.prev + (self.next - self.prev) * e;
        }
        if m.shape != Shape::Smooth {
            return self.next;
        }
        let g = m.glide.clamp(0.0, 1.0);
        let x = if g <= 0.001 {
            1.0
        } else {
            (self.t / g).min(1.0)
        };
        let e = 0.5 - 0.5 * (PI * x).cos();
        self.prev + (self.next - self.prev) * e
    }
}

#[inline]
fn unit(rng: &mut Rng) -> f32 {
    (rng.next() + 1.0) * 0.5
}

/// One draw in −1..1 with the chosen distribution.
fn draw(rng: &mut Rng, dist: &str) -> f32 {
    match dist {
        // Bell-shaped: stays near the base, wanders off now and then.
        "center" => (rng.next() + rng.next() + rng.next()) / 3.0 * 1.6,
        // Prefers the extremes.
        "edges" => {
            let r = rng.next();
            r.signum() * r.abs().powf(0.3)
        }
        _ => rng.next(),
    }
    .clamp(-1.0, 1.0)
}

/// Reflect into −1..1 (keeps a random walk inside its range).
fn reflect(mut v: f32) -> f32 {
    for _ in 0..4 {
        if v > 1.0 {
            v = 2.0 - v;
        } else if v < -1.0 {
            v = -2.0 - v;
        } else {
            break;
        }
    }
    v.clamp(-1.0, 1.0)
}

/// The next turning point of an arc: after a rise it would rather fall, after a fall rise.
fn arch_next(ch: &Chan, rng: &mut Rng) -> f32 {
    let rose = ch.next > ch.prev;
    let up = unit(rng) < if rose { 0.25 } else { 0.75 };
    let size = 0.35 + 0.65 * unit(rng);
    reflect(if up { ch.next + size } else { ch.next - size })
}

/// Choose the next value of a random stream according to the modulator's character.
fn next_value(ch: &mut Chan, m: &Modulator, rng: &mut Rng) -> f32 {
    if m.shape == Shape::Arch {
        return arch_next(ch, rng);
    }
    let fresh = |rng: &mut Rng, from: f32| -> f32 {
        let d = draw(rng, &m.dist);
        let walk = m.walk.clamp(0.0, 1.0);
        if walk >= 0.999 {
            d
        } else {
            reflect(from + d * walk * walk * 2.0)
        }
    };
    let loop_len = (m.loop_len.max(0.0).round() as usize).min(MAX_LOOP);
    if loop_len >= 2 {
        let idx = (ch.step as usize) % loop_len;
        let bit = 1u16 << idx;
        if ch.filled & bit == 0 || unit(rng) < m.mutate.clamp(0.0, 1.0) {
            let from = ch.seq[(idx + loop_len - 1) % loop_len];
            ch.seq[idx] = fresh(rng, from);
            ch.filled |= bit;
        }
        return ch.seq[idx];
    }
    if unit(rng) > m.chance.clamp(0.0, 1.0) {
        return ch.next; // this step holds still
    }
    fresh(rng, ch.next)
}

/// Map a −1..1 value to the chosen direction: around the base, only above, or only below.
fn polarize(v: f32, polarity: &str) -> f32 {
    match polarity {
        "up" => (v + 1.0) * 0.5,
        "down" => -(v + 1.0) * 0.5,
        _ => v,
    }
}

// ---------------------------------------------------------------- engine

struct Slot {
    id: u32,
    seed: u32,
    phase: f64,
    rng: Rng,
    chans: [Chan; BANDS],
}

pub struct Mods {
    slots: Vec<Slot>,
    /// Seeds the streams of unseeded modulators.
    rng: Rng,
    /// Offsets that modulators put on other modulators' parameters (applied next block).
    off: [Offsets; MAX_MODS],
    /// Current output of each modulator (channel 0), for the UI.
    pub values: [f32; MAX_MODS],
    /// Position of the tempo clock, in beats: tempo-synced modulators lock to it.
    pub beats: f64,
}

impl Mods {
    pub fn new() -> Self {
        Mods {
            slots: Vec::with_capacity(MAX_MODS),
            rng: Rng::new(0xA076_1D64_78BD_642F),
            off: [[0.0; MOD_PARAMS.len()]; MAX_MODS],
            values: [0.0; MAX_MODS],
            beats: 0.0,
        }
    }

    /// The state for modulator `i`, started fresh when a different modulator
    /// (or a new seed) takes the slot. A seed makes the sequence reproducible.
    fn slot(&mut self, i: usize, id: u32, seed: u32) -> &mut Slot {
        let stale = self
            .slots
            .get(i)
            .is_none_or(|s| s.id != id || s.seed != seed);
        if stale {
            let rng_seed = if seed == 0 {
                self.rng.next_u64()
            } else {
                0x9E37_79B9
                    ^ (seed as u64).wrapping_mul(0x2545_F491_4F6C_DD1D)
                    ^ ((id as u64) << 32)
            };
            let slot = Slot {
                id,
                seed,
                phase: 0.0,
                rng: Rng::new(rng_seed),
                chans: [Chan::EMPTY; BANDS],
            };
            if i < self.slots.len() {
                self.slots[i] = slot;
            } else {
                self.slots.push(slot);
            }
        }
        &mut self.slots[i]
    }

    /// Advance modulator `i` by `dt` seconds and return its output per channel
    /// (one channel, or one per band for the `eq` target).
    fn evaluate(&mut self, i: usize, m: &Modulator, dt: f32, bpm: f32) -> [f32; BANDS] {
        let synced = m.sync > 0.0;
        let rate = if synced {
            bpm.clamp(20.0, 300.0) / 60.0 / m.sync
        } else {
            m.rate.clamp(0.001, 20.0)
        };
        let all_eq = m.target == "eq";
        let channels = if all_eq { BANDS } else { 1 };
        let beats = self.beats;
        let slot = self.slot(i, m.id, m.seed);
        if synced {
            // Locked to the bar: the cycle starts on the beat.
            slot.phase = (beats / m.sync as f64).rem_euclid(1.0e6);
        } else {
            slot.phase += (rate * dt) as f64;
            if slot.phase > 1.0e6 {
                slot.phase -= 1.0e6;
            }
        }
        let mut out = [0.0f32; BANDS];
        for (c, o) in out.iter_mut().enumerate().take(channels) {
            let spread = if all_eq { c as f64 * BAND_SPREAD } else { 0.0 };
            let v = match m.shape {
                Shape::Smooth | Shape::Steps | Shape::Arch => {
                    slot.chans[c].advance(m, &mut slot.rng, rate * dt, (spread as f32).fract())
                }
                Shape::Perlin => {
                    let seed =
                        m.seed.wrapping_mul(7919) ^ m.id.wrapping_mul(104_729) ^ (c as u32 * 31);
                    let ph = slot.phase + m.phase as f64 + spread;
                    fbm(ph, m.octaves.round().max(1.0) as u32, m.rough, seed)
                }
                shape => {
                    let ph = slot.phase + m.phase as f64 + spread;
                    periodic(shape, (ph - ph.floor()) as f32)
                }
            };
            *o = polarize(v, &m.polarity);
        }
        out
    }

    /// Advance every modulator by `dt` seconds and apply them to `s` in place.
    pub fn apply(&mut self, s: &mut Settings, dt: f32) {
        let mods = std::mem::take(&mut s.mods);
        let n = mods.len().min(MAX_MODS);
        self.values[n..].fill(0.0);
        let mut next_off = [[0.0f32; MOD_PARAMS.len()]; MAX_MODS];
        for i in 0..n {
            let m = if self.off[i].iter().all(|v| *v == 0.0) {
                Cow::Borrowed(&mods[i])
            } else {
                let mut m = mods[i].clone();
                offset_params(&mut m, &self.off[i]);
                Cow::Owned(m)
            };
            let out = self.evaluate(i, &m, dt, s.bpm);
            self.values[i] = if m.on { out[0] } else { 0.0 };
            if !m.on || m.depth <= 0.0 {
                continue;
            }
            let depth = m.depth.clamp(0.0, 1.0);
            if let Some((id, param)) = mod_target(&m.target) {
                let target = mods[..n]
                    .iter()
                    .position(|x| x.id == id)
                    .filter(|j| *j != i);
                if let Some(j) = target {
                    // Rate offsets are in log units and get the full swing.
                    next_off[j][param] += depth * out[0] * if param == 0 { 1.0 } else { 0.5 };
                }
            } else {
                modulate_settings(s, &m.target, depth, &out);
            }
        }
        self.off = next_off;
        s.mods = mods;
    }
}

/// Apply one modulator's output to the settings it targets.
fn modulate_settings(s: &mut Settings, target: &str, depth: f32, out: &[f32; BANDS]) {
    let v = out[0];
    if let Some((id, param)) = split_target(target, "drum") {
        let d = s.drums.iter_mut().find(|d| d.id == id);
        if let Some((f, range)) = d.and_then(|d| drum_param(d, param)) {
            *f = range.shift(*f, depth * v);
        }
        return;
    }
    if let Some((id, param)) = split_target(target, "res") {
        let r = s.resonators.iter_mut().find(|r| r.id == id);
        if let Some((f, range)) = r.and_then(|r| resonator_param(r, param)) {
            *f = range.shift(*f, depth * v);
        }
        return;
    }
    let eq_range = s.eq_range.max(1.0);
    let band = |db: &mut f32, v: f32| *db = (*db + depth * eq_range * v).clamp(-eq_range, eq_range);
    if target == "eq" {
        for (db, v) in s.eq.iter_mut().zip(out) {
            band(db, *v);
        }
        return;
    }
    if let Some(b) = target
        .strip_prefix("eq")
        .and_then(|b| b.parse::<usize>().ok())
    {
        if let Some(db) = s.eq.get_mut(b) {
            band(db, v);
        }
        return;
    }
    if target == "palHue" {
        // Hue goes round the circle instead of stopping at the ends.
        s.pal_hue = (s.pal_hue + depth * 360.0 * v).rem_euclid(360.0);
        return;
    }
    if let Some((f, range)) = setting(s, target) {
        *f = range.shift(*f, depth * v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_mods(mods: Vec<Modulator>) -> Settings {
        Settings {
            mods,
            ..Default::default()
        }
    }

    /// Run `steps` blocks of 10 ms and collect each block's modulated settings.
    fn run(s: &Settings, steps: usize) -> (Mods, Vec<Settings>) {
        let mut m = Mods::new();
        let out = (0..steps)
            .map(|_| {
                let mut e = s.clone();
                m.apply(&mut e, 0.01);
                e
            })
            .collect();
        (m, out)
    }

    #[test]
    fn a_synced_lfo_follows_the_tempo_and_starts_on_the_beat() {
        // One cycle per bar of 4 beats at 120 BPM: a 2 s period, at phase 0 on each downbeat.
        let s = with_mods(vec![Modulator {
            id: 1,
            target: "pan".into(),
            depth: 1.0,
            rate: 7.0,
            sync: 4.0,
            ..Default::default()
        }]);
        let s = Settings { bpm: 120.0, ..s };
        let mut m = Mods::new();
        let mut at = |beats: f64| {
            m.beats = beats;
            let mut e = s.clone();
            m.apply(&mut e, 0.01);
            e.pan
        };
        assert!(at(0.0).abs() < 1e-3);
        assert!(
            (at(1.0) - 1.0).abs() < 1e-3,
            "a quarter bar in is the sine's peak"
        );
        assert!(at(4.0).abs() < 1e-3 && at(8.0).abs() < 1e-3);
    }

    #[test]
    fn an_arch_sets_out_from_the_base_and_rises_then_falls() {
        let s = Settings {
            bpm: 90.0,
            mods: vec![Modulator {
                id: 1,
                shape: Shape::Arch,
                target: "bpm".into(),
                rate: 1.0,
                depth: 0.2,
                seed: 7,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut m = Mods::new();
        let mut path = Vec::new();
        for _ in 0..6000 {
            let mut e = s.clone();
            m.apply(&mut e, 0.01);
            path.push(e.bpm);
        }
        assert!(
            (path[0] - 90.0).abs() < 1.0,
            "starts at the base: {}",
            path[0]
        );
        assert!(path.iter().all(|b| (70.0..=115.0).contains(b)));
        // Turning points: count rises followed by falls versus repeated directions.
        let mut dirs = Vec::new();
        for w in path.windows(2) {
            let d = (w[1] - w[0]).signum();
            if d != 0.0 && dirs.last() != Some(&d) {
                dirs.push(d);
            }
        }
        assert!(dirs.len() > 20, "it keeps moving: {}", dirs.len());
    }

    #[test]
    fn drum_and_hall_targets_move() {
        let s = Settings {
            drums: vec![Drum {
                id: 3,
                ..Drum::default()
            }],
            mods: vec![
                Modulator {
                    id: 1,
                    target: "drum3.pitch".into(),
                    depth: 1.0,
                    phase: 0.25,
                    rate: 0.001,
                    ..Default::default()
                },
                Modulator {
                    id: 2,
                    target: "drumHallMix".into(),
                    depth: 1.0,
                    phase: 0.75,
                    rate: 0.001,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut e = s.clone();
        Mods::new().apply(&mut e, 0.01);
        assert!(
            e.drums[0].pitch > s.drums[0].pitch * 1.5,
            "pitch {}",
            e.drums[0].pitch
        );
        assert!(
            e.drum_hall_mix < s.drum_hall_mix,
            "hall {}",
            e.drum_hall_mix
        );
    }

    #[test]
    fn moves_targets_within_range() {
        let s = with_mods(vec![
            Modulator {
                id: 1,
                shape: Shape::Steps,
                target: "eq".into(),
                rate: 3.0,
                depth: 1.0,
                ..Default::default()
            },
            Modulator {
                id: 2,
                shape: Shape::Sine,
                target: "lowCut".into(),
                rate: 1.0,
                depth: 1.0,
                ..Default::default()
            },
            Modulator {
                id: 3,
                shape: Shape::Smooth,
                target: "volume".into(),
                rate: 2.0,
                depth: 1.0,
                ..Default::default()
            },
        ]);
        let (_, blocks) = run(&s, 500);
        for e in &blocks {
            assert!(e.eq.iter().all(|v| v.abs() <= s.eq_range));
            assert!((20.0..=1000.0).contains(&e.low_cut));
            assert!((0.0..=1.0).contains(&e.volume));
        }
        assert!(blocks
            .iter()
            .any(|e| e.eq[3] != 0.0 && e.volume != s.volume));
    }

    #[test]
    fn loop_repeats_and_walk_is_gentle() {
        let mut m = Mods::new();
        let s = Settings {
            volume: 0.5,
            ..with_mods(vec![Modulator {
                id: 1,
                shape: Shape::Steps,
                target: "volume".into(),
                rate: 10.0,
                depth: 1.0,
                loop_len: 4.0,
                mutate: 0.0,
                ..Default::default()
            }])
        };
        let vals: Vec<f32> = (0..1000)
            .map(|_| {
                m.apply(&mut s.clone(), 0.01);
                m.values[0]
            })
            .collect();
        // 10 steps/s, 100 blocks/s → 10 blocks per step; a 4-step loop repeats every 40 blocks.
        for k in 200..900 {
            assert!((vals[k] - vals[k + 40]).abs() < 1e-6, "no repeat at {k}");
        }

        let walk = 0.2f32;
        let s = with_mods(vec![Modulator {
            id: 1,
            shape: Shape::Steps,
            target: "volume".into(),
            rate: 10.0,
            depth: 1.0,
            walk,
            ..Default::default()
        }]);
        let mut m = Mods::new();
        let mut last = None::<f32>;
        for _ in 0..2000 {
            m.apply(&mut s.clone(), 0.01);
            let v = m.values[0];
            if let Some(l) = last {
                assert!((v - l).abs() <= walk * walk * 2.0 + 1e-4, "jump {l} -> {v}");
            }
            last = Some(v);
        }
    }

    #[test]
    fn perlin_is_smooth_and_mod_on_mod_works() {
        let s = with_mods(vec![
            Modulator {
                id: 1,
                shape: Shape::Perlin,
                target: "volume".into(),
                rate: 0.5,
                depth: 1.0,
                ..Default::default()
            },
            // Modulator 2 moves modulator 1's speed.
            Modulator {
                id: 2,
                shape: Shape::Square,
                target: "mod1.rate".into(),
                rate: 0.2,
                depth: 0.3,
                ..Default::default()
            },
        ]);
        let mut m = Mods::new();
        let (mut lo, mut hi, mut last) = (1.0f32, -1.0f32, None::<f32>);
        for _ in 0..3000 {
            m.apply(&mut s.clone(), 0.01);
            let v = m.values[0];
            lo = lo.min(v);
            hi = hi.max(v);
            if let Some(l) = last {
                assert!((v - l).abs() < 0.2, "perlin jumped {l} -> {v}");
            }
            last = Some(v);
        }
        assert!(hi - lo > 0.6, "perlin barely moves: {lo}..{hi}");
        assert!(m.off[0][0] != 0.0, "mod-on-mod offset not applied");
    }

    #[test]
    fn seed_makes_random_streams_reproducible() {
        let seeded = |seed| Modulator {
            id: 1,
            shape: Shape::Smooth,
            target: "volume".into(),
            rate: 4.0,
            seed,
            ..Default::default()
        };
        // A second, unseeded random modulator must not disturb the seeded one.
        let noisy = Modulator {
            id: 2,
            shape: Shape::Steps,
            target: "pan".into(),
            rate: 7.0,
            ..Default::default()
        };
        let volumes = |mods| {
            run(&with_mods(mods), 300)
                .1
                .into_iter()
                .map(|e| e.volume)
                .collect::<Vec<_>>()
        };
        let a = volumes(vec![seeded(7)]);
        assert_eq!(a, volumes(vec![seeded(7), noisy]));
        assert_ne!(a, volumes(vec![seeded(8)]));
    }

    #[test]
    fn targets_resonators_by_id() {
        let s = Settings {
            resonators: vec![
                Resonator {
                    id: 1,
                    ..Default::default()
                },
                Resonator {
                    id: 2,
                    ..Default::default()
                },
            ],
            ..with_mods(vec![
                Modulator {
                    id: 1,
                    shape: Shape::Square,
                    target: "res2.root".into(),
                    rate: 0.1,
                    depth: 1.0,
                    ..Default::default()
                },
                Modulator {
                    id: 2,
                    shape: Shape::Square,
                    target: "res1.bright".into(),
                    rate: 0.1,
                    depth: 1.0,
                    ..Default::default()
                },
            ])
        };
        let (_, blocks) = run(&s, 1);
        let [r1, r2] = &blocks[0].resonators[..] else {
            panic!()
        };
        assert_eq!(r1.root, s.resonators[0].root);
        // Full depth, square at its top: half the log travel up from 110 Hz.
        let expected = 110.0 * (880.0f32 / 27.5).sqrt();
        assert!((r2.root - expected).abs() < 1e-2, "root {}", r2.root);
        assert_eq!(r1.bright, 1.0);
    }
}
