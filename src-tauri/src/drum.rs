//! Simulated drums: a struck circular membrane (modal synthesis) with a felt
//! mallet, skin slap, shell knock and drive, played by a small ensemble, and a
//! feedback-delay-network hall for them. Nothing is sampled.

use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Drum {
    pub id: u32,
    pub on: bool,
    /// Fundamental of the membrane, Hz.
    pub pitch: f32,
    /// How far the pitch rises at the strike (tension modulation), 0..1.
    pub bend: f32,
    /// How quickly the bent pitch settles, seconds.
    pub bend_time: f32,
    /// Ring of the fundamental (T60), seconds.
    pub decay: f32,
    /// Noise 0 (a thud whose pitch you can barely place) .. pitch 1 (a clear note).
    pub tone: f32,
    /// How much faster the upper modes die than the fundamental, 0..1.
    pub damping: f32,
    /// Mallet hardness: soft felt 0 .. hard stick 1.
    pub hardness: f32,
    /// Where the head is struck: centre 0 .. rim 1.
    pub strike: f32,
    /// Skin noise at the strike, 0..1.
    pub slap: f32,
    /// Shell and air: the low thump under the head and the wooden knock, 0..1.
    pub body: f32,
    /// Low shelf under ~80 Hz, 0 (flat) .. 1 (+15 dB).
    pub bass: f32,
    pub drive: f32,
    pub level: f32,
    pub pan: f32,
    /// Players hitting together, 1..8.
    pub ensemble: f32,
    /// How loosely the players agree in time, pitch and strength, 0..1.
    pub loose: f32,
    /// Stereo spread of the players, 0..1.
    pub spread: f32,
    /// Send to the drum hall, 0..1.
    pub send: f32,
    /// Hit every N beats, 0 = only when struck by hand (the `pulse` pattern).
    pub every: f32,
    /// hand | pulse | risset | the name of a step pattern (heartbeat, random, custom…).
    pub pattern: String,
    /// Step pattern: the strength of each step, 0 = rest.
    pub steps: Vec<f32>,
    /// Length of one step, in beats (0.25 = a sixteenth).
    pub step_beats: f32,
    /// Risset rhythm: bars for the tempo to double (or halve).
    pub risset_bars: f32,
    /// Risset rhythm: 1 = ever faster, −1 = ever slower.
    pub risset_dir: f32,
}

impl Default for Drum {
    fn default() -> Self {
        Drum {
            id: 1,
            on: true,
            pitch: 40.0,
            bend: 0.2,
            bend_time: 0.05,
            decay: 3.6,
            tone: 0.3,
            damping: 0.35,
            hardness: 0.4,
            strike: 0.5,
            slap: 0.45,
            body: 0.5,
            bass: 0.5,
            drive: 0.45,
            level: 0.8,
            pan: 0.0,
            ensemble: 6.0,
            loose: 0.35,
            spread: 0.75,
            send: 0.75,
            every: 0.0,
            pattern: "pulse".into(),
            steps: Vec::new(),
            step_beats: 0.25,
            risset_bars: 16.0,
            risset_dir: 1.0,
        }
    }
}

/// Settings of the drum hall.
pub struct HallParams {
    pub mix: f32,
    pub size: f32,
    pub decay: f32,
    pub damp: f32,
    pub predelay: f32,
}

impl Default for HallParams {
    /// A cathedral-sized room: big drums need somewhere to roll.
    fn default() -> Self {
        HallParams {
            mix: 0.75,
            size: 0.95,
            decay: 7.5,
            damp: 0.4,
            predelay: 45.0,
        }
    }
}

// ---------------------------------------------------------------- membrane modes

/// Circular membrane modes (m, j_mn): Bessel order and zero. Frequencies go as j_mn.
const MODES: [(u32, f64); 22] = [
    (0, 2.404_826),
    (1, 3.831_706),
    (2, 5.135_622),
    (0, 5.520_078),
    (3, 6.380_162),
    (1, 7.015_587),
    (4, 7.588_342),
    (2, 8.417_244),
    (0, 8.653_728),
    (5, 8.771_484),
    (3, 9.761_023),
    (6, 9.936_110),
    (1, 10.173_468),
    (4, 11.064_709),
    (7, 11.086_370),
    (2, 11.619_841),
    (0, 11.791_534),
    (8, 12.225_092),
    (5, 12.338_604),
    (3, 13.015_201),
    (1, 13.323_692),
    (6, 13.589_290),
];
const N_MODES: usize = MODES.len();
/// Resonators per stroke: the membrane modes, their split twins and the cloud.
const MAX_PARTIALS: usize = 64;
/// Inharmonic partials above the tabulated modes: the papery, woody top of a big head.
const CLOUD: usize = 24;

/// Bessel function of the first kind, by its power series (fine for x < 20).
fn bessel_j(m: u32, x: f64) -> f64 {
    let half = x * 0.5;
    let mut term = half.powi(m as i32) / (1..=m).map(f64::from).product::<f64>();
    let mut sum = term;
    let q = -half * half;
    for k in 1..60 {
        term *= q / (k as f64 * (k + m) as f64);
        sum += term;
        if term.abs() < 1e-14 * sum.abs().max(1e-30) {
            break;
        }
    }
    sum
}

/// How strongly each mode is struck at `strike` (0 centre .. 1 rim), as heard.
/// The mallet's own filtering comes from the shape of the stroke itself.
fn mode_amplitudes(strike: f32) -> [f32; N_MODES] {
    // Never exactly at the centre (only m = 0 would ring) or on the rim (silence).
    let r = 0.04 + 0.86 * strike.clamp(0.0, 1.0) as f64;
    let mut a = [0.0f32; N_MODES];
    for (k, &(m, j)) in MODES.iter().enumerate() {
        // Projection of a point force on the mode, over the mode's norm.
        let shape = bessel_j(m, j * r) / bessel_j(m + 1, j).abs();
        // Modes with nodal diameters radiate poorly: they push and pull at once.
        let radiation = match m {
            0 => 1.0,
            1 => 0.55,
            2 => 0.32,
            _ => 0.2,
        };
        a[k] = (shape.abs() * radiation) as f32;
    }
    let sum: f32 = a.iter().sum();
    if sum > 0.0 {
        for v in a.iter_mut() {
            *v /= sum;
        }
    }
    a
}

// ---------------------------------------------------------------- one struck drum

const SHELL: [(f32, f32); 3] = [(7.9, 0.09), (11.3, 0.06), (15.7, 0.04)];
/// Mode frequencies are re-derived from the pitch bend every this many samples.
const RETUNE: u32 = 16;
const LN_1000: f32 = 6.907_755;

/// One mode: a two-pole resonator driven by the mallet's stroke and the skin's
/// noise. Its impulse response is `amp · rⁿ · sin((n+1)ω)`.
#[derive(Clone, Copy, Default)]
struct Mode {
    ratio: f32,
    amp: f32,
    /// Pole radius: sets the ring time.
    r: f32,
    a1: f32,
    pulse_gain: f32,
    noise_gain: f32,
    y1: f32,
    y2: f32,
}

impl Mode {
    fn start(&mut self, ratio: f32, amp: f32, t60: f32, sr: f32) {
        *self = Mode {
            ratio,
            amp,
            r: (-LN_1000 / (t60.max(0.005) * sr)).exp(),
            ..Mode::default()
        };
    }

    fn tune(&mut self, hz: f32, sr: f32) {
        let w = 2.0 * PI * hz.min(sr * 0.45) / sr;
        self.a1 = 2.0 * self.r * w.cos();
        self.pulse_gain = self.amp * w.sin();
        // Noise in a resonator builds up with its ring time: keep its level at `amp`.
        self.noise_gain = self.pulse_gain * (2.0 * (1.0 - self.r * self.r)).sqrt();
    }

    #[inline]
    fn next(&mut self, pulse: f32, noise: f32) -> f32 {
        let y = self.a1 * self.y1 - self.r * self.r * self.y2
            + self.pulse_gain * pulse
            + self.noise_gain * noise;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    /// Envelope bound `age` samples after the stroke.
    fn envelope(&self, age: u32) -> f32 {
        self.amp * self.r.powi(age as i32)
    }
}

/// One player's stroke: the membrane, the air thump, the shell and the slap.
struct Voice {
    drum: u32,
    active: bool,
    /// Samples to wait before the stroke lands (ensemble looseness).
    wait: u32,
    age: u32,
    f0: f32,
    bend: f32,
    bend_fall: f32,
    bend_env: f32,
    /// Mallet contact in samples: the stroke is a raised cosine this long.
    contact: u32,
    modes: [Mode; MAX_PARTIALS],
    partials: usize,
    sub: Mode,
    shell: [Mode; SHELL.len()],
    /// Skin noise that keeps feeding the modes after the stroke.
    rumble: f32,
    rumble_fall: f32,
    slap_amp: f32,
    slap_fall: f32,
    slap_bp: [f32; 2],
    /// The woosh of a big skin: wide mid noise, different in each ear.
    skin_amp: f32,
    skin_fall: f32,
    skin_bp: [[f32; 2]; 2],
    skin_f: f32,
    slap_f: f32,
    slap_q: f32,
    noise: u64,
    gain_l: f32,
    gain_r: f32,
    tick: u32,
}

impl Voice {
    fn idle() -> Self {
        Voice {
            drum: 0,
            active: false,
            wait: 0,
            age: 0,
            f0: 50.0,
            bend: 0.0,
            bend_fall: 0.0,
            bend_env: 0.0,
            contact: 1,
            modes: [Mode::default(); MAX_PARTIALS],
            partials: 0,
            sub: Mode::default(),
            shell: [Mode::default(); SHELL.len()],
            rumble: 0.0,
            rumble_fall: 0.0,
            slap_amp: 0.0,
            slap_fall: 0.0,
            slap_bp: [0.0; 2],
            skin_amp: 0.0,
            skin_fall: 0.0,
            skin_bp: [[0.0; 2]; 2],
            skin_f: 0.1,
            slap_f: 0.1,
            slap_q: 1.0,
            noise: 1,
            gain_l: 0.0,
            gain_r: 0.0,
            tick: 0,
        }
    }

    /// Loudest the voice can still get: used to retire and to steal voices.
    fn loudness(&self) -> f32 {
        let age = self.age.saturating_sub(self.contact);
        let m: f32 = self.modes[..self.partials]
            .iter()
            .map(|o| o.envelope(age))
            .sum();
        m + self.sub.envelope(age) + self.rumble + self.slap_amp + self.skin_amp
    }

    fn retune(&mut self, sr: f32) {
        let f = self.f0 * (1.0 + self.bend * self.bend_env);
        for o in self.modes[..self.partials].iter_mut() {
            o.tune(f * o.ratio, sr);
        }
        self.sub.tune(f * self.sub.ratio, sr);
        for o in self.shell.iter_mut() {
            o.tune(self.f0 * o.ratio, sr);
        }
    }

    #[inline]
    fn white(&mut self) -> f32 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 7;
        self.noise ^= self.noise << 17;
        ((self.noise >> 40) as f32 / (1u32 << 23) as f32) - 1.0
    }

    #[inline]
    fn next(&mut self, sr: f32) -> (f32, f32) {
        if self.wait > 0 {
            self.wait -= 1;
            return (0.0, 0.0);
        }
        if self.tick == 0 {
            self.retune(sr);
            self.tick = RETUNE;
        }
        self.tick -= 1;
        self.bend_env *= self.bend_fall;
        // The stroke: a raised-cosine force with unit area over the contact;
        // the noises swell in over the same time.
        let (pulse, onset) = if self.age < self.contact {
            let n = self.contact as f32;
            let k = (self.age as f32 + 0.5) / n;
            ((1.0 - (2.0 * PI * k).cos()) / n, 0.5 - 0.5 * (PI * k).cos())
        } else {
            (0.0, 1.0)
        };
        let noise = if self.rumble > 1e-6 {
            let n = self.white() * self.rumble * onset;
            self.rumble *= self.rumble_fall;
            n
        } else {
            0.0
        };
        let mut x = 0.0;
        for o in self.modes[..self.partials].iter_mut() {
            x += o.next(pulse, noise);
        }
        x += self.sub.next(pulse, noise * 0.5);
        for o in self.shell.iter_mut() {
            x += o.next(pulse, 0.0);
        }
        // Skin slap: a burst of noise through a resonant band-pass (Chamberlin SVF).
        if self.slap_amp > 1e-6 {
            let n = self.white();
            let [low, band] = &mut self.slap_bp;
            *low += self.slap_f * *band;
            let high = n - *low - self.slap_q * *band;
            *band += self.slap_f * high;
            x += *band * self.slap_amp * onset;
            self.slap_amp *= self.slap_fall;
        }
        let (mut l, mut r) = (x * self.gain_l, x * self.gain_r);
        if self.skin_amp > 1e-6 {
            let amp = self.skin_amp * onset;
            let f = self.skin_f;
            for (c, out) in [&mut l, &mut r].into_iter().enumerate() {
                let n = self.white();
                let [low, band] = &mut self.skin_bp[c];
                *low += f * *band;
                let high = n - *low - 1.1 * *band;
                *band += f * high;
                *out += *band * amp;
            }
            self.skin_amp *= self.skin_fall;
        }
        self.age += 1;
        if self.age & 255 == 0 && self.loudness() < 2e-5 {
            self.active = false;
        }
        (l, r)
    }
}

/// A random stream for the ensemble's small disagreements.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u32 << 24) as f32) * 2.0 - 1.0
    }
}

/// RBJ low shelf, transposed direct form II.
#[derive(Clone, Copy, Default)]
struct Shelf {
    b: [f32; 3],
    a: [f32; 2],
    z: [[f32; 2]; 2],
}

impl Shelf {
    const HZ: f32 = 80.0;
    const MAX_DB: f32 = 15.0;

    fn set(&mut self, sr: f32, amount: f32) {
        let a = 10f32.powf(amount.clamp(0.0, 1.0) * Self::MAX_DB / 40.0);
        let w = 2.0 * PI * Self::HZ / sr;
        let (cw, sw) = (w.cos(), w.sin());
        // Shelf slope 0.8: a broad, round lift rather than a bump.
        let alpha = sw / 2.0 * ((a + 1.0 / a) * (1.0 / 0.8 - 1.0) + 2.0).sqrt();
        let k = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cw + k;
        self.b = [
            a * ((a + 1.0) - (a - 1.0) * cw + k) / a0,
            2.0 * a * ((a - 1.0) - (a + 1.0) * cw) / a0,
            a * ((a + 1.0) - (a - 1.0) * cw - k) / a0,
        ];
        self.a = [
            -2.0 * ((a - 1.0) + (a + 1.0) * cw) / a0,
            ((a + 1.0) + (a - 1.0) * cw - k) / a0,
        ];
    }

    #[inline]
    fn process(&mut self, c: usize, x: f32) -> f32 {
        let z = &mut self.z[c];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

const MAX_VOICES: usize = 32;
const MAX_DRUMS: usize = 4;

/// Gentle saturation that keeps a drum's peak where it was at low drive.
#[inline]
fn saturate(x: f32, drive: f32) -> f32 {
    if drive <= 0.001 {
        return x;
    }
    let g = 1.0 + drive * drive * 9.0;
    (x * g).tanh() / g.tanh()
}

pub struct Drums {
    sr: f32,
    voices: Vec<Voice>,
    dice: Dice,
    hall: Hall,
    /// Per drum slot: id, drive, level, send.
    bus: [(u32, f32, f32, f32); MAX_DRUMS],
    shelves: [Shelf; MAX_DRUMS],
    bass: [f32; MAX_DRUMS],
    /// Recent loudness, for the picture.
    pub env: f32,
}

impl Drums {
    pub fn new(sr: f32) -> Self {
        Drums {
            sr,
            voices: (0..MAX_VOICES).map(|_| Voice::idle()).collect(),
            dice: Dice(0x2545_F491_4F6C_DD1D),
            hall: Hall::new(sr),
            bus: [(u32::MAX, 0.0, 0.0, 0.0); MAX_DRUMS],
            shelves: [Shelf::default(); MAX_DRUMS],
            bass: [f32::NAN; MAX_DRUMS],
            env: 0.0,
        }
    }

    /// True while anything still sounds (voices or the hall's tail).
    pub fn busy(&self) -> bool {
        self.voices.iter().any(|v| v.active) || self.hall.ringing()
    }

    /// Track the drums' current settings (levels, drive, sends follow live).
    pub fn set(&mut self, drums: &[Drum]) {
        for (i, d) in drums.iter().take(MAX_DRUMS).enumerate() {
            if d.bass != self.bass[i] {
                self.bass[i] = d.bass;
                self.shelves[i].set(self.sr, d.bass);
            }
        }
        for (slot, d) in self
            .bus
            .iter_mut()
            .zip(drums.iter().chain(std::iter::repeat(&Drum {
                id: u32::MAX,
                ..Drum::default()
            })))
        {
            *slot = (
                d.id,
                d.drive.clamp(0.0, 1.0),
                if d.on { d.level.clamp(0.0, 1.0) } else { 0.0 },
                d.send.clamp(0.0, 1.0),
            );
        }
    }

    /// Strike `d` with `velocity` (0..1): one voice per player.
    pub fn hit(&mut self, d: &Drum, velocity: f32) {
        if !d.on {
            return;
        }
        let players = d.ensemble.round().clamp(1.0, 8.0) as usize;
        let loose = d.loose.clamp(0.0, 1.0);
        let spread = d.spread.clamp(0.0, 1.0);
        // Louder ensembles are not louder per player.
        let share = velocity.clamp(0.0, 1.0) / (players as f32).sqrt();
        for p in 0..players {
            let first = p == 0;
            // Even tight players are a few ms apart, so their low notes don't add up in step.
            let late = if first {
                0.0
            } else {
                0.003 + (self.dice.next() * 0.5 + 0.5) * (0.004 + loose * 0.045)
            };
            let detune = if first {
                0.0
            } else {
                self.dice.next() * loose * 0.035
            };
            let strength = share * (1.0 + self.dice.next() * loose * 0.35);
            let place = (d.strike + self.dice.next() * loose * 0.15).clamp(0.0, 1.0);
            let pos = if players == 1 {
                0.0
            } else {
                (p as f32 / (players - 1) as f32 * 2.0 - 1.0) * spread
            };
            let pan = (d.pan + pos).clamp(-1.0, 1.0);
            let seed = self.dice.0 ^ (p as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let slot = self.free_voice();
            self.voices[slot] = self.stroke(d, place, strength, detune, late, pan, seed);
        }
    }

    fn free_voice(&self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        let mut quietest = 0;
        for (i, v) in self.voices.iter().enumerate() {
            if v.loudness() < self.voices[quietest].loudness() {
                quietest = i;
            }
        }
        quietest
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke(
        &self,
        d: &Drum,
        strike: f32,
        strength: f32,
        detune: f32,
        late: f32,
        pan: f32,
        seed: u64,
    ) -> Voice {
        let sr = self.sr;
        let f0 = d.pitch.clamp(20.0, 400.0) * (1.0 + detune);
        let hard = d.hardness.clamp(0.0, 1.0);
        let tone = d.tone.clamp(0.0, 1.0);
        // Contact time: ~14 ms of soft felt down to ~0.5 ms of hard stick.
        let contact = 0.014 * (0.5f32 / 14.0).powf(hard);
        let amps = mode_amplitudes(strike);
        // Noisy drums ring shorter: their energy goes into the rumble instead.
        let decay = d.decay.clamp(0.1, 12.0) * (0.3 + 0.7 * tone);
        let damping = d.damping.clamp(0.0, 1.0);
        let body = d.body.clamp(0.0, 1.0);
        let mut v = Voice::idle();
        v.noise = seed | 1;
        v.drum = d.id;
        v.active = true;
        v.wait = (late * sr) as u32;
        v.f0 = f0;
        v.bend = d.bend.clamp(0.0, 1.0) * 0.8 * strength.sqrt().min(1.0);
        v.bend_env = 1.0;
        v.bend_fall = (-1.0 / (d.bend_time.clamp(0.005, 1.0) * sr)).exp();
        v.contact = ((contact * sr) as u32).max(1);
        let ring = |ratio: f32| decay / (1.0 + damping * 3.0 * (ratio - 1.0));
        let mut n = 0;
        for (k, amp) in amps.iter().enumerate() {
            // A real head is never quite even: each stroke shifts the overtones a
            // little, and modes with nodal diameters split into two beating twins.
            let uneven = if k == 0 { 1.0 } else { 1.0 + v.white() * 0.02 };
            let ratio = (MODES[k].1 / MODES[0].1) as f32 * uneven;
            if MODES[k].0 == 0 {
                v.modes[n].start(ratio, amp * strength, ring(ratio), sr);
                n += 1;
            } else {
                let split = 0.004 + 0.008 * (v.white() + 1.0);
                for twin in [1.0 - split, 1.0 + split] {
                    v.modes[n].start(ratio * twin, amp * strength * 0.6, ring(ratio), sr);
                    n += 1;
                }
            }
        }
        let top = (MODES[N_MODES - 1].1 / MODES[0].1) as f32;
        let cloud = (0.25 + 0.5 * strike) * (0.5 + 0.5 * hard) * strength;
        let mut weights = [0.0f32; CLOUD];
        for (i, w) in weights.iter_mut().enumerate() {
            let ratio = top * (6.0f32).powf((i as f32 + 0.5 + v.white() * 0.45) / CLOUD as f32);
            *w = 1.0 / ratio.powf(0.8);
            v.modes[n + i].start(ratio, 0.0, ring(ratio) * 0.6, sr);
        }
        let total: f32 = weights.iter().sum();
        for (i, w) in weights.iter().enumerate() {
            v.modes[n + i].amp = cloud * w / total;
        }
        v.partials = n + CLOUD;
        // Air under the head: a thump below the fundamental that dies quickly.
        v.sub.start(0.62, body * 0.5 * strength, decay * 0.2, sr);
        for (o, &(ratio, t60)) in v.shell.iter_mut().zip(SHELL.iter()) {
            o.start(
                ratio,
                body * 0.05 * strength * (0.3 + hard),
                t60 * (0.6 + body),
                sr,
            );
        }
        let noisy = 1.0 - tone;
        v.rumble = noisy * 1.6 * strength;
        v.rumble_fall = (-LN_1000 / ((0.05 + 0.5 * noisy * noisy) * sr)).exp();
        v.skin_amp = noisy * 0.9 * strength;
        v.skin_f = 2.0 * (PI * (f0 * 5.0).clamp(150.0, 600.0) / sr).sin();
        v.skin_fall = (-LN_1000 / ((0.15 + 0.35 * (1.0 - hard)) * sr)).exp();
        let slap_hz = (500.0 + 3500.0 * hard).min(sr * 0.2);
        v.slap_f = 2.0 * (PI * slap_hz / sr).sin();
        v.slap_q = 1.2 - 0.6 * hard;
        v.slap_amp = d.slap.clamp(0.0, 1.0) * strength * (0.9 + hard);
        v.slap_fall = (-LN_1000 / ((0.03 + 0.05 * (1.0 - hard)) * sr)).exp();
        let th = (pan + 1.0) * PI * 0.25;
        v.gain_l = th.cos() * std::f32::consts::SQRT_2;
        v.gain_r = th.sin() * std::f32::consts::SQRT_2;
        v
    }

    /// Next stereo sample of every drum and the hall.
    #[inline]
    pub fn next(&mut self, hall: &HallParams) -> (f32, f32) {
        let mut dry = [(0.0f32, 0.0f32); MAX_DRUMS];
        let sr = self.sr;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let slot = self.bus.iter().position(|b| b.0 == v.drum);
            let (l, r) = v.next(sr);
            if let Some(i) = slot {
                dry[i].0 += l;
                dry[i].1 += r;
            }
        }
        let (mut l, mut r, mut sl, mut sr_) = (0.0, 0.0, 0.0, 0.0);
        for (i, (dl, dr)) in dry.iter().enumerate() {
            let (_, drive, level, send) = self.bus[i];
            let shelf = &mut self.shelves[i];
            let yl = saturate(shelf.process(0, *dl), drive) * level;
            let yr = saturate(shelf.process(1, *dr), drive) * level;
            l += yl;
            r += yr;
            sl += yl * send;
            sr_ += yr * send;
        }
        let (wl, wr) = self.hall.process(sl, sr_, hall);
        let mix = hall.mix.clamp(0.0, 1.0);
        let out = (l + wl * mix, r + wr * mix);
        let e = out.0.abs().max(out.1.abs());
        self.env = if e > self.env { e } else { self.env * 0.9997 };
        out
    }
}

// ---------------------------------------------------------------- Risset rhythm

/// Layers of a Risset rhythm: pulses an octave of tempo apart.
const RISSET_LAYERS: usize = 4;

/// The endless accelerando (or ritardando): every layer speeds up by a factor of two
/// over `risset_bars`; the fastest fades out as a new slowest fades in, half its speed,
/// on every other of its beats. The ear hears one beat that never stops rushing.
pub struct Risset {
    pub id: u32,
    /// Where the tempo is inside its doubling, 0..1.
    phi: f64,
    /// Beats counted by each layer.
    count: [f64; RISSET_LAYERS],
}

impl Risset {
    pub fn new(id: u32) -> Self {
        Risset {
            id,
            phi: 0.0,
            count: [0.0; RISSET_LAYERS],
        }
    }

    /// Advance by one sample; strikes `d` (through `strike`) when a layer reaches a beat.
    #[inline]
    pub fn advance(&mut self, d: &Drum, bps: f64, sr: f64, mut strike: impl FnMut(&Drum, f32)) {
        let dir = if d.risset_dir < 0.0 { -1.0 } else { 1.0 };
        let bars = d.risset_bars.clamp(0.5, 64.0) as f64;
        // Layer 0 plays whole bars; each layer above, twice as often.
        let base = bps / 4.0 * self.phi.exp2();
        // Layers meet on shared beats: those make one stronger stroke, not two.
        let mut v = 0.0f32;
        for (i, c) in self.count.iter_mut().enumerate() {
            let before = *c;
            *c += base * (1u32 << i) as f64 / sr;
            if c.floor() > before.floor() {
                // A bell over the layers: the edges are silent, so layers come and go unheard.
                let x = (i as f64 + self.phi) / RISSET_LAYERS as f64;
                v += (std::f64::consts::PI * x).sin().powi(2) as f32;
            }
        }
        if v > 0.03 {
            strike(d, v.min(1.0));
        }
        self.phi += dir * bps / (4.0 * bars) / sr;
        if self.phi >= 1.0 {
            // Every layer now runs at the speed of the one above it: shift them down.
            self.phi -= 1.0;
            self.count.rotate_right(1);
            self.count[0] = self.count[1] / 2.0;
        } else if self.phi < 0.0 {
            self.phi += 1.0;
            self.count.rotate_left(1);
            self.count[RISSET_LAYERS - 1] = self.count[RISSET_LAYERS - 2] * 2.0;
        }
    }
}

// ---------------------------------------------------------------- the hall

/// Eight delay lines in ms at the smallest size, mutually prime in samples.
const HALL_LINES: [f32; 8] = [31.7, 37.3, 41.9, 47.1, 53.3, 59.9, 67.3, 73.7];
const DIFFUSERS: [f32; 4] = [4.77, 3.59, 12.7, 9.31];
const HALL_MAX_SCALE: f32 = 2.6;

struct Line {
    buf: Vec<f32>,
    pos: usize,
    lp: f32,
    lfo: f32,
    lfo_inc: f32,
}

impl Line {
    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let n = self.buf.len();
        let d = delay.clamp(1.0, (n - 2) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.buf[(self.pos + n - i) % n];
        let b = self.buf[(self.pos + n - i - 1) % n];
        a + (b - a) * f
    }
    #[inline]
    fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
    }
}

struct Diffuser {
    buf: Vec<f32>,
    pos: usize,
}

impl Diffuser {
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let g = 0.62;
        let d = self.buf[self.pos];
        let w = x + g * d;
        self.buf[self.pos] = w;
        self.pos = (self.pos + 1) % self.buf.len();
        d - g * w
    }
}

/// A modulated 8-line FDN with a Householder matrix: dense, smooth and long,
/// with high frequencies dying faster, for big drums in a big room.
struct Hall {
    sr: f32,
    lines: Vec<Line>,
    diff: Vec<Diffuser>,
    pre: Vec<f32>,
    pre_pos: usize,
    /// Smoothed size and the sizes' gains, recomputed when size or decay move.
    scale: f32,
    key: (f32, f32, f32),
    gain: [f32; 8],
    damp: f32,
    energy: f32,
    hp: [f32; 2],
    hp_k: f32,
}

impl Hall {
    fn new(sr: f32) -> Self {
        let k = sr / 1000.0;
        Hall {
            sr,
            lines: HALL_LINES
                .iter()
                .enumerate()
                .map(|(i, ms)| Line {
                    buf: vec![0.0; (ms * HALL_MAX_SCALE * k) as usize + 64],
                    pos: 0,
                    lp: 0.0,
                    lfo: i as f32 * 0.79,
                    lfo_inc: 2.0 * PI * (0.07 + 0.053 * i as f32) / sr,
                })
                .collect(),
            diff: DIFFUSERS
                .iter()
                .map(|ms| Diffuser {
                    buf: vec![0.0; (ms * k) as usize + 1],
                    pos: 0,
                })
                .collect(),
            pre: vec![0.0; (sr * 0.2) as usize + 1],
            pre_pos: 0,
            scale: 1.0,
            key: (f32::NAN, f32::NAN, f32::NAN),
            gain: [0.0; 8],
            damp: 0.0,
            energy: 0.0,
            hp: [0.0; 2],
            hp_k: 1.0 - (-2.0 * PI * 90.0 / sr).exp(),
        }
    }

    fn ringing(&self) -> bool {
        self.energy > 1e-7
    }

    fn retune(&mut self, p: &HallParams) {
        let key = (p.size, p.decay, p.damp);
        if key == self.key {
            return;
        }
        self.key = key;
        self.scale = 0.6 + (HALL_MAX_SCALE - 0.6) * p.size.clamp(0.0, 1.0);
        let t60 = p.decay.clamp(0.3, 15.0);
        for (g, ms) in self.gain.iter_mut().zip(HALL_LINES) {
            let len = ms * self.scale * 0.001;
            *g = 10f32.powf(-3.0 * len / t60);
        }
        self.damp = 0.05 + 0.75 * p.damp.clamp(0.0, 1.0);
    }

    #[inline]
    fn process(&mut self, l: f32, r: f32, p: &HallParams) -> (f32, f32) {
        if self.energy < 1e-9 && l == 0.0 && r == 0.0 {
            return (0.0, 0.0);
        }
        self.retune(p);
        let n = self.pre.len();
        self.pre[self.pre_pos] = (l + r) * 0.5;
        let d = ((p.predelay.clamp(0.0, 190.0) * 0.001 * self.sr) as usize).min(n - 1);
        let mut x = self.pre[(self.pre_pos + n - d) % n];
        self.pre_pos = (self.pre_pos + 1) % n;
        for a in self.diff.iter_mut() {
            x = a.process(x);
        }
        let side = (l - r) * 0.5;
        let ms_per_sample = self.sr * 0.001 * self.scale;
        let mut outs = [0.0f32; 8];
        for (i, line) in self.lines.iter_mut().enumerate() {
            line.lfo += line.lfo_inc;
            if line.lfo > 2.0 * PI {
                line.lfo -= 2.0 * PI;
            }
            let delay = HALL_LINES[i] * ms_per_sample + 6.0 * line.lfo.sin() + 8.0;
            let y = line.read(delay);
            line.lp += (y - line.lp) * (1.0 - self.damp);
            outs[i] = line.lp * self.gain[i];
        }
        let sum: f32 = outs.iter().sum::<f32>() * 0.25;
        let mut energy = 0.0;
        for (i, line) in self.lines.iter_mut().enumerate() {
            let input = if i % 2 == 0 {
                x
            } else {
                x * 0.8 + side * if i % 4 == 1 { 1.0 } else { -1.0 }
            };
            // Tiny offset keeps the tail out of denormals.
            line.write(outs[i] - sum + input * 0.35 + 1e-20);
            energy += outs[i] * outs[i];
        }
        self.energy = energy;
        let wl = outs[0] + outs[2] - outs[4] + outs[6] + 0.5 * (outs[1] - outs[5]);
        let wr = outs[1] + outs[3] - outs[5] + outs[7] + 0.5 * (outs[2] - outs[6]);
        // A gentle high-pass keeps the room from turning to mud under the drums.
        self.hp[0] += (wl - self.hp[0]) * self.hp_k;
        self.hp[1] += (wr - self.hp[1]) * self.hp_k;
        ((wl - self.hp[0]) * 0.5, (wr - self.hp[1]) * 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn render(drums: &mut Drums, hall: &HallParams, seconds: f32) -> Vec<(f32, f32)> {
        (0..(seconds * SR) as usize)
            .map(|_| drums.next(hall))
            .collect()
    }

    fn quiet_hall() -> HallParams {
        HallParams {
            mix: 0.0,
            size: 0.5,
            decay: 3.0,
            damp: 0.5,
            predelay: 20.0,
        }
    }

    #[test]
    fn bass_shelf_lifts_lows_and_leaves_highs() {
        let gain = |hz: f32| {
            let mut s = Shelf::default();
            s.set(SR, 1.0);
            let n = (SR * 0.5) as usize;
            let (mut ein, mut eout) = (0.0, 0.0);
            for i in 0..n {
                let x = (2.0 * PI * hz * i as f32 / SR).sin();
                let y = s.process(0, x);
                if i > n / 2 {
                    ein += x * x;
                    eout += y * y;
                }
            }
            10.0 * (eout / ein).log10()
        };
        assert!((gain(30.0) - 15.0).abs() < 1.5, "30 Hz {}", gain(30.0));
        assert!(gain(2000.0).abs() < 0.5, "2 kHz {}", gain(2000.0));
    }

    /// Strokes per bar of a Risset drum over `bars` bars at 120 BPM.
    fn risset_bars(dir: f32, bars: usize) -> Vec<usize> {
        let d = Drum {
            pattern: "risset".into(),
            risset_bars: 2.0,
            risset_dir: dir,
            ..Drum::default()
        };
        let mut r = Risset::new(1);
        let sr = 8000.0;
        let per_bar = (sr * 2.0) as usize; // 4 beats at 2 beats a second
        let mut counts = vec![0; bars];
        let mut strokes = Vec::new();
        for n in 0..per_bar * bars {
            r.advance(&d, 2.0, sr, |_, v| {
                assert!(v > 0.0 && v <= 1.0);
                strokes.push(n);
                counts[n / per_bar] += 1;
            });
        }
        // No two strokes closer than a 32nd at the fastest layer's top speed.
        assert!(
            strokes.windows(2).all(|w| w[1] - w[0] > 400),
            "strokes too close"
        );
        counts
    }

    #[test]
    fn risset_rhythm_rushes_forever_without_getting_denser() {
        // The tempo doubles every 2 bars, yet each bar holds about as many strokes:
        // the fastest layer leaves as the slowest arrives.
        for dir in [1.0, -1.0] {
            let counts = risset_bars(dir, 24);
            let (lo, hi) = (
                counts[4..].iter().min().unwrap(),
                counts[4..].iter().max().unwrap(),
            );
            assert!(*lo >= 6 && *hi <= 26, "{dir}: {counts:?}");
        }
    }

    #[test]
    fn bessel_matches_known_values() {
        assert!((bessel_j(0, 2.404_826)).abs() < 1e-5);
        assert!((bessel_j(1, 3.831_706)).abs() < 1e-5);
        assert!((bessel_j(0, 1.0) - 0.765_197_7).abs() < 1e-6);
        assert!((bessel_j(2, 5.0) - 0.046_565_1).abs() < 1e-6);
    }

    #[test]
    fn centre_strike_rings_only_round_modes_most() {
        let a = mode_amplitudes(0.0);
        let round: f32 = MODES
            .iter()
            .zip(a)
            .filter(|(m, _)| m.0 == 0)
            .map(|(_, v)| v)
            .sum();
        assert!(round > 0.8, "round modes {round}");
    }

    #[test]
    fn a_hit_rings_then_dies_without_clicks_or_blowups() {
        let mut drums = Drums::new(SR);
        let d = Drum {
            ensemble: 1.0,
            ..Drum::default()
        };
        drums.set(std::slice::from_ref(&d));
        drums.hit(&d, 1.0);
        let out = render(&mut drums, &quiet_hall(), 8.0);
        let peak = out
            .iter()
            .map(|s| s.0.abs().max(s.1.abs()))
            .fold(0.0, f32::max);
        assert!(peak > 0.2 && peak < 2.0, "peak {peak}");
        // First sample is silent: the stroke builds over the mallet contact.
        assert!(out[0].0.abs() < 1e-3);
        let late = out[(7.5 * SR) as usize].0.abs();
        assert!(late < 1e-3, "still ringing {late}");
        assert!(!drums.voices.iter().any(|v| v.active), "voices retire");
    }

    #[test]
    fn pitch_follows_the_setting() {
        // Zero crossings of the late tail give the fundamental (bend has settled).
        let mut drums = Drums::new(SR);
        let d = Drum {
            ensemble: 1.0,
            slap: 0.0,
            body: 0.0,
            damping: 1.0,
            pitch: 80.0,
            strike: 0.0,
            tone: 1.0,
            decay: 3.0,
            ..Drum::default()
        };
        drums.set(std::slice::from_ref(&d));
        drums.hit(&d, 1.0);
        let out = render(&mut drums, &quiet_hall(), 1.5);
        let tail = &out[(1.0 * SR) as usize..];
        let crossings = tail
            .windows(2)
            .filter(|w| w[0].0 <= 0.0 && w[1].0 > 0.0)
            .count();
        let hz = crossings as f32 / 0.5;
        assert!((hz - 80.0).abs() < 4.0, "measured {hz} Hz");
    }

    #[test]
    fn ensemble_and_hall_stay_bounded_and_the_tail_ends() {
        let mut drums = Drums::new(SR);
        let d = Drum {
            ensemble: 8.0,
            loose: 1.0,
            drive: 1.0,
            send: 1.0,
            ..Drum::default()
        };
        drums.set(std::slice::from_ref(&d));
        let hall = HallParams {
            mix: 1.0,
            size: 1.0,
            decay: 6.0,
            damp: 0.3,
            predelay: 60.0,
        };
        for _ in 0..6 {
            drums.hit(&d, 1.0);
            let out = render(&mut drums, &hall, 0.25);
            assert!(out.iter().all(|s| s.0.is_finite() && s.0.abs() < 4.0));
        }
        render(&mut drums, &hall, 25.0);
        assert!(!drums.busy(), "hall tail ends");
    }
}
