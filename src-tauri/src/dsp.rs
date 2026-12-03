//! Signal processing: noise, biquads, Freeverb, tuned combs, SVF, shapers and a loudness follower.
//! Everything here runs on the audio thread: no allocation after construction.

use std::f32::consts::PI;

pub const EQ_FREQS: [f32; 10] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

// ---------------------------------------------------------------- noise

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }
    /// xorshift64*.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in [-1, 1), from the top 24 bits.
    #[inline]
    pub fn next(&mut self) -> f32 {
        let v = (self.next_u64() >> 40) as u32;
        (v as f32 / (1u32 << 23) as f32) - 1.0
    }
}

/// Paul Kellet's refined pink filter (−3 dB/oct, accurate to ±0.05 dB above 9 Hz).
#[derive(Default)]
pub struct Pink {
    b: [f32; 7],
}

impl Pink {
    #[inline]
    pub fn process(&mut self, w: f32) -> f32 {
        let b = &mut self.b;
        b[0] = 0.99886 * b[0] + w * 0.0555179;
        b[1] = 0.99332 * b[1] + w * 0.0750759;
        b[2] = 0.96900 * b[2] + w * 0.153852;
        b[3] = 0.86650 * b[3] + w * 0.3104856;
        b[4] = 0.55000 * b[4] + w * 0.5329522;
        b[5] = -0.7616 * b[5] - w * 0.0168980;
        let out = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
        b[6] = w * 0.115926;
        out
    }
}

/// One channel of the white/pink source, with loudness-matched outputs.
pub struct Source {
    rng: Rng,
    pink: Pink,
    white_gain: f32,
    pink_gain: f32,
}

impl Source {
    pub fn new(seed: u64) -> Self {
        let mut s = Source {
            rng: Rng::new(seed),
            pink: Pink::default(),
            white_gain: 1.0,
            pink_gain: 1.0,
        };
        // Measure RMS of both colours once, so the colour fader is loudness-neutral.
        let n = 200_000;
        let (mut ew, mut ep) = (0.0f64, 0.0f64);
        for i in 0..n {
            let w = s.rng.next();
            let p = s.pink.process(w);
            if i > 20_000 {
                ew += (w * w) as f64;
                ep += (p * p) as f64;
            }
        }
        let m = (n - 20_000) as f64;
        let target = 0.18f64;
        s.white_gain = (target / (ew / m).sqrt()) as f32;
        s.pink_gain = (target / (ep / m).sqrt()) as f32;
        s
    }

    /// colour: 0 = white, 1 = pink. Equal-power crossfade of two correlated
    /// signals is not exact, but with matched RMS a linear blend stays within ~1 dB.
    #[inline]
    pub fn next(&mut self, colour: f32) -> f32 {
        let w = self.rng.next();
        let p = self.pink.process(w);
        let wg = (1.0 - colour) * self.white_gain;
        let pg = colour * self.pink_gain;
        w * wg + p * pg
    }
}

// ---------------------------------------------------------------- biquad

#[derive(Clone, Copy, Default)]
pub struct Coefs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Coefs {
    pub fn identity() -> Self {
        Coefs {
            b0: 1.0,
            ..Default::default()
        }
    }

    fn norm(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Coefs {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    /// RBJ peaking EQ.
    pub fn peaking(sr: f32, f: f32, q: f32, db: f32) -> Self {
        if db.abs() < 0.01 {
            return Self::identity();
        }
        let f = f.min(sr * 0.45);
        let a = 10f32.powf(db / 40.0);
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        Self::norm(
            1.0 + alpha * a,
            -2.0 * c,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * c,
            1.0 - alpha / a,
        )
    }

    pub fn lowpass(sr: f32, f: f32) -> Self {
        let f = f.min(sr * 0.47);
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        Self::norm(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    pub fn highpass(sr: f32, f: f32) -> Self {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        Self::norm(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }
}

#[derive(Clone, Copy, Default)]
pub struct Biquad {
    pub c: Coefs,
    z1: f32,
    z2: f32,
}

impl Biquad {
    /// Identity coefficients and an empty state: processing would return the input unchanged.
    pub fn is_bypass(&self) -> bool {
        let c = &self.c;
        c.b0 == 1.0
            && c.b1 == 0.0
            && c.b2 == 0.0
            && c.a1 == 0.0
            && c.a2 == 0.0
            && self.z1 == 0.0
            && self.z2 == 0.0
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        // Transposed direct form II.
        let c = &self.c;
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

// ---------------------------------------------------------------- Freeverb

struct Comb {
    buf: Vec<f32>,
    idx: usize,
    store: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Comb {
            buf: vec![0.0; len.max(1)],
            idx: 0,
            store: 0.0,
        }
    }
    #[inline]
    fn process(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.idx];
        self.store = out * (1.0 - damp) + self.store * damp;
        self.buf[self.idx] = x + self.store * feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Allpass {
            buf: vec![0.0; len.max(1)],
            idx: 0,
        }
    }
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let b = self.buf[self.idx];
        let out = b - x;
        self.buf[self.idx] = x + b * 0.5;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;

pub struct Reverb {
    combs_l: Vec<Comb>,
    combs_r: Vec<Comb>,
    aps_l: Vec<Allpass>,
    aps_r: Vec<Allpass>,
    pre: Vec<f32>,
    pre_idx: usize,
    sr: f32,
}

impl Reverb {
    pub fn new(sr: f32) -> Self {
        let k = sr / 44100.0;
        let sc = |n: usize| ((n as f32) * k) as usize;
        Reverb {
            combs_l: COMB_TUNING.iter().map(|&n| Comb::new(sc(n))).collect(),
            combs_r: COMB_TUNING
                .iter()
                .map(|&n| Comb::new(sc(n + STEREO_SPREAD)))
                .collect(),
            aps_l: ALLPASS_TUNING
                .iter()
                .map(|&n| Allpass::new(sc(n)))
                .collect(),
            aps_r: ALLPASS_TUNING
                .iter()
                .map(|&n| Allpass::new(sc(n + STEREO_SPREAD)))
                .collect(),
            pre: vec![0.0; (sr * 0.25) as usize + 1],
            pre_idx: 0,
            sr,
        }
    }

    /// size, damp, width in 0..1, predelay in ms. Returns the wet stereo pair.
    #[inline]
    pub fn process(
        &mut self,
        l: f32,
        r: f32,
        size: f32,
        damp: f32,
        width: f32,
        predelay_ms: f32,
    ) -> (f32, f32) {
        // Pre-delay on the (mono) input.
        let len = self.pre.len();
        let d = ((predelay_ms * 0.001 * self.sr) as usize).min(len - 1);
        self.pre[self.pre_idx] = (l + r) * 0.5;
        let mut read = self.pre_idx + len - d;
        if read >= len {
            read -= len;
        }
        let input = self.pre[read] * 0.03; // Freeverb fixed gain
        self.pre_idx += 1;
        if self.pre_idx == len {
            self.pre_idx = 0;
        }

        let feedback = 0.7 + size * 0.28;
        let damp = damp * 0.4;
        let mut ol = 0.0;
        let mut or = 0.0;
        for c in self.combs_l.iter_mut() {
            ol += c.process(input, feedback, damp);
        }
        for c in self.combs_r.iter_mut() {
            or += c.process(input, feedback, damp);
        }
        for a in self.aps_l.iter_mut() {
            ol = a.process(ol);
        }
        for a in self.aps_r.iter_mut() {
            or = a.process(or);
        }
        let wet1 = width * 0.5 + 0.5;
        let wet2 = (1.0 - width) * 0.5;
        (ol * wet1 + or * wet2, or * wet1 + ol * wet2)
    }
}

// ---------------------------------------------------------------- loudness follower

/// Keeps a processed signal at the loudness of a reference (slow RMS ratio).
pub struct Agc {
    ein: f32,
    eout: f32,
    k: f32,
    gain: f32,
}

impl Agc {
    pub fn new(sr: f32, tau: f32) -> Self {
        Agc {
            ein: 1e-6,
            eout: 1e-6,
            k: 1.0 - smooth_coef(sr, tau),
            gain: 1.0,
        }
    }
    /// Feed reference and processed energies (sum of squares of one frame).
    #[inline]
    pub fn track(&mut self, e_ref: f32, e_out: f32) -> f32 {
        self.ein += (e_ref - self.ein) * self.k;
        self.eout += (e_out - self.eout) * self.k;
        let target = ((self.ein + 1e-9) / (self.eout + 1e-9))
            .sqrt()
            .clamp(0.02, 40.0);
        self.gain += (target - self.gain) * self.k * 4.0;
        self.gain
    }
}

// ---------------------------------------------------------------- resonator

/// A tuned feedback comb (Karplus-style, with a damping lowpass in the loop).
pub struct CombVoice {
    /// The ring starts `start` samples into the allocation.
    buf: Vec<f32>,
    start: usize,
    w: usize,
    lp: f32,
    delay: f32,
    /// Delay the voice glides toward, in samples, and the glide per sample.
    target: f32,
    glide: f32,
    /// False once the glide has settled: the delay can no longer move.
    gliding: bool,
}

impl CombVoice {
    /// Voices write in lockstep; giving each a different `stagger` keeps their
    /// write positions out of the same cache sets.
    pub fn new(sr: f32, stagger: usize) -> Self {
        CombVoice {
            buf: vec![0.0; (sr / 12.0) as usize + 8 + stagger],
            start: stagger,
            w: 0,
            lp: 0.0,
            delay: sr / 110.0,
            target: sr / 110.0,
            glide: 0.0,
            gliding: true,
        }
    }

    /// Set the delay to glide toward, for the coming block.
    pub fn retarget(&mut self, target: f32, glide: f32) {
        let len = self.buf.len() - self.start;
        self.target = target.clamp(2.0, (len - 4) as f32);
        self.glide = glide;
        self.gliding = self.delay + (self.target - self.delay) * glide != self.delay;
    }

    pub fn clear(&mut self) {
        self.buf.iter_mut().for_each(|v| *v = 0.0);
        self.lp = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32, g: f32, bright: f32) -> f32 {
        let ring = &mut self.buf[self.start..];
        let len = ring.len();
        if self.gliding {
            self.delay += (self.target - self.delay) * self.glide;
        }
        let rp = self.w as f32 + len as f32 - self.delay;
        let i = rp.floor();
        let fr = rp - i;
        // rp < 2·len, so one subtraction wraps it.
        let mut i0 = i as usize;
        if i0 >= len {
            i0 -= len;
        }
        let i1 = if i0 + 1 == len { 0 } else { i0 + 1 };
        let out = ring[i0] * (1.0 - fr) + ring[i1] * fr;
        self.lp += (out - self.lp) * bright;
        ring[self.w] = x + self.lp * g;
        self.w += 1;
        if self.w == len {
            self.w = 0;
        }
        out
    }
}

// ---------------------------------------------------------------- state-variable filter

/// Andrew Simper's trapezoidal SVF: stable under fast modulation.
#[derive(Default, Clone, Copy)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    pub k: f32,
}

impl Svf {
    pub fn set(&mut self, sr: f32, f: f32, res: f32) {
        let g = (PI * f.clamp(20.0, sr * 0.45) / sr).tan();
        self.k = 2.0 - 1.96 * res.clamp(0.0, 1.0);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    /// Returns (low, band, high).
    #[inline]
    pub fn process(&mut self, v0: f32) -> (f32, f32, f32) {
        let v3 = v0 - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, v0 - self.k * v1 - v2)
    }
}

// ---------------------------------------------------------------- distortion

/// Waveshapers. `pre` is the input gain; `x` should be around unit level.
#[inline]
pub fn shape_soft(x: f32, pre: f32) -> f32 {
    (x * pre).tanh()
}
#[inline]
pub fn shape_hard(x: f32, pre: f32) -> f32 {
    (x * pre).clamp(-1.0, 1.0)
}
#[inline]
pub fn shape_fold(x: f32, pre: f32) -> f32 {
    (x * pre * 1.5).sin()
}

/// Bit depth reduction plus sample-and-hold decimation.
#[derive(Default)]
pub struct Crusher {
    held: f32,
    count: f32,
}

impl Crusher {
    #[inline]
    pub fn process(&mut self, x: f32, drive: f32) -> f32 {
        let hold = 1.0 + drive * drive * 40.0;
        self.count += 1.0;
        if self.count >= hold {
            self.count -= hold;
            let levels = 2f32.powf(12.0 - drive * 10.0);
            self.held = (x * levels).round() / levels;
        }
        self.held
    }
}

// ---------------------------------------------------------------- helpers

/// One-pole smoother coefficient for a time constant in seconds.
pub fn smooth_coef(sr: f32, tau: f32) -> f32 {
    if tau <= 0.0 {
        return 0.0;
    }
    (-1.0 / (tau * sr)).exp()
}

/// Gentle, transparent-below-threshold soft clip.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    let t = 0.8;
    let a = x.abs();
    if a <= t {
        x
    } else {
        let over = (a - t) / (1.0 - t);
        x.signum() * (t + (1.0 - t) * (over / (1.0 + over)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_loudness_matched() {
        let mut s = Source::new(7);
        for c in [0.0f32, 1.0] {
            let mut e = 0.0f64;
            for _ in 0..100_000 {
                let v = s.next(c);
                e += (v * v) as f64;
            }
            let rms = (e / 100_000.0).sqrt();
            assert!((rms - 0.18).abs() < 0.02, "colour {c}: rms {rms}");
        }
    }

    #[test]
    fn rng_range() {
        let mut r = Rng::new(3);
        for _ in 0..100_000 {
            let v = r.next();
            assert!((-1.0..1.0).contains(&v));
        }
    }
}
