//! The single settings object shared by the UI, the audio thread and presets.

use crate::drum::{Drum, HallParams};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub playing: bool,
    /// 0..1, mapped to a perceptual curve in the engine.
    pub volume: f32,
    /// 0 = white, 1 = pink.
    pub color: f32,
    /// Band gains in dB.
    pub eq: [f32; 10],
    pub eq_q: f32,
    /// Fader travel in dB (UI only, but saved in presets).
    pub eq_range: f32,
    pub low_cut: f32,
    pub high_cut: f32,
    /// −1 left .. 1 right.
    pub pan: f32,
    /// Stereo decorrelation 0 (mono) .. 1 (fully independent channels).
    pub width: f32,
    pub reverb_mix: f32,
    pub reverb_size: f32,
    pub reverb_damp: f32,
    pub reverb_width: f32,
    pub reverb_predelay: f32,
    /// Slow amplitude "breathing" (ocean-like swell).
    pub breath_depth: f32,
    pub breath_rate: f32,
    /// Fade time for play/pause, seconds.
    pub fade: f32,
    /// Sleep timer in minutes, 0 = off (handled by the UI).
    pub sleep: f32,
    // ----- visual (the engine ignores these)
    pub v_strands: f32,
    pub v_grain: f32,
    pub v_speed: f32,
    pub v_trail: f32,
    pub v_weight: f32,
    pub v_height: f32,
    pub v_twist: f32,
    /// Parallel resonators (each: four tuned combs per channel).
    pub resonators: Vec<Resonator>,
    // ----- resonant filter
    pub filter_mode: FilterMode,
    pub filter_freq: f32,
    pub filter_res: f32,
    // ----- distortion
    pub dist_mode: DistMode,
    pub dist_drive: f32,
    pub dist_tone: f32,
    pub dist_mix: f32,
    /// LFOs and random LFOs that move the controls.
    pub mods: Vec<Modulator>,
    /// light | dark | colour | colour-dark (kept across presets).
    pub theme: String,
    /// Explore groups the listener has switched off (kept across presets).
    pub explore_off: Vec<String>,
    /// How often the picture is redrawn: fluid | normal | calm | still (kept across presets).
    pub motion: String,
    /// Axes Explore gives a slow arc and Vary leaves alone: bpm | pitch | colour | filter | reverb (kept across presets).
    pub arcs: Vec<String>,
    /// Every resonance and drum, moved together, in semitones.
    pub transpose: f32,
    /// simple | pro: simple has no drums, patterns or harmony (kept across presets).
    pub mode: String,
    /// off | the name of a progression | random | custom.
    pub harmony: String,
    /// The chords the resonances move through, in time with the tempo.
    pub progression: Vec<HarmonyStep>,
    /// How long each chord lasts, in beats.
    pub chord_beats: f32,
    /// Seconds the resonances take to glide from one chord to the next (the longest).
    pub portamento: f32,
    /// How much each change's glide varies: 0 always the same, 1 anywhere down to almost a jump.
    pub glide_spread: f32,
    // ----- palette of the colour themes (visual only, modulatable, kept across presets)
    pub pal_hue: f32,
    pub pal_span: f32,
    pub pal_sat: f32,
    pub pal_light: f32,
    pub pal_drift: f32,
    pub pal_spread: f32,
    // ----- tempo and drums
    /// Beats per minute: the clock of the drums and of tempo-synced LFOs.
    pub bpm: f32,
    pub drums: Vec<Drum>,
    pub drum_hall_mix: f32,
    pub drum_hall_size: f32,
    pub drum_hall_decay: f32,
    pub drum_hall_damp: f32,
    pub drum_hall_predelay: f32,
}

impl Settings {
    pub fn hall(&self) -> HallParams {
        HallParams {
            mix: self.drum_hall_mix,
            size: self.drum_hall_size,
            decay: self.drum_hall_decay,
            damp: self.drum_hall_damp,
            predelay: self.drum_hall_predelay,
        }
    }
}

/// One chord of a progression: how far from the resonances' own root, and its quality.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct HarmonyStep {
    /// Semitones above the root.
    pub shift: f32,
    pub chord: Chord,
}

impl Default for HarmonyStep {
    fn default() -> Self {
        HarmonyStep {
            shift: 0.0,
            chord: Chord::Minor,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Resonator {
    pub id: u32,
    pub on: bool,
    pub mix: f32,
    /// Root, Hz.
    pub root: f32,
    pub feedback: f32,
    pub bright: f32,
    pub detune: f32,
    pub chord: Chord,
    pub scale: Scale,
    /// Shepard tone: −1 falls fast .. 0 still .. 1 rises fast.
    pub rise: f32,
}

impl Default for Resonator {
    fn default() -> Self {
        Resonator {
            id: 1,
            on: true,
            mix: 0.7,
            root: 110.0,
            feedback: 0.7,
            bright: 0.5,
            detune: 0.15,
            chord: Chord::Fifth,
            scale: Scale::Free,
            rise: 0.55,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Chord {
    Unison,
    Octave,
    Fifth,
    Major,
    Minor,
    Sus,
    Seventh,
    Cluster,
    /// Octaves gliding without end: the Shepard tone.
    Shepard,
}

impl Chord {
    /// Four voices, in semitones above the root.
    pub fn intervals(self) -> [f32; 4] {
        match self {
            Chord::Unison => [0.0, 0.0, 0.0, 0.0],
            Chord::Octave => [0.0, 12.0, -12.0, 24.0],
            Chord::Fifth => [0.0, 7.0, 12.0, 19.0],
            Chord::Major => [0.0, 4.0, 7.0, 12.0],
            Chord::Minor => [0.0, 3.0, 7.0, 12.0],
            Chord::Sus => [0.0, 5.0, 7.0, 12.0],
            Chord::Seventh => [0.0, 4.0, 7.0, 10.0],
            Chord::Cluster => [0.0, 1.0, 2.0, 3.0],
            Chord::Shepard => [0.0, 12.0, 24.0, 36.0],
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    Free,
    Chromatic,
    Pentatonic,
    Major,
    Minor,
}

impl Scale {
    /// Snap a frequency to the scale (A = 440 Hz, scales rooted on A).
    pub fn quantize(self, f: f32) -> f32 {
        let steps: &[f32] = match self {
            Scale::Free => return f,
            Scale::Chromatic => &[0., 1., 2., 3., 4., 5., 6., 7., 8., 9., 10., 11.],
            Scale::Pentatonic => &[0., 3., 5., 7., 10.],
            Scale::Major => &[0., 2., 4., 5., 7., 9., 11.],
            Scale::Minor => &[0., 2., 3., 5., 7., 8., 10.],
        };
        let semis = 12.0 * (f.max(1.0) / 440.0).log2();
        let oct = (semis / 12.0).floor();
        let within = semis - oct * 12.0;
        let mut best = steps[0];
        let mut bd = f32::MAX;
        for &st in steps.iter().chain(std::iter::once(&12.0)) {
            let d = (within - st).abs();
            if d < bd {
                bd = d;
                best = st;
            }
        }
        440.0 * 2f32.powf((oct * 12.0 + best) / 12.0)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum FilterMode {
    Off,
    Lp,
    Bp,
    Hp,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum DistMode {
    Off,
    Soft,
    Hard,
    Fold,
    Crush,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Sine,
    Triangle,
    Square,
    Saw,
    /// Smooth random (interpolated).
    Smooth,
    /// Sample & hold.
    Steps,
    /// Fractal Perlin noise in time: organic, continuous wandering.
    Perlin,
    /// Random ramps that would rather rise then fall: slow arcs over the base.
    Arch,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Modulator {
    pub id: u32,
    pub on: bool,
    pub shape: Shape,
    /// A setting key (camelCase), `eq0`..`eq9`, `eq` for every band,
    /// `res{id}.{param}` for a resonator or `mod{id}.{param}` for another modulator.
    pub target: String,
    /// Hz.
    pub rate: f32,
    /// 0..1 of the target's travel.
    pub depth: f32,
    /// 0..1 phase offset.
    pub phase: f32,
    // ----- character of the random shapes
    /// uniform | center | edges
    pub dist: String,
    /// Largest jump between values, 1 = free, small = slow random walk.
    pub walk: f32,
    /// Irregularity of step durations.
    pub jitter: f32,
    /// Probability that a step changes value at all.
    pub chance: f32,
    /// Fraction of each step spent gliding (Smooth only).
    pub glide: f32,
    /// Repeat the sequence every N steps (0 = never).
    pub loop_len: f32,
    /// Probability a looped step is rewritten.
    pub mutate: f32,
    /// both | up | down
    pub polarity: String,
    /// Changing it reshuffles the sequence.
    pub seed: u32,
    /// Perlin: number of octaves (detail).
    pub octaves: f32,
    /// Perlin: weight of the finer octaves.
    pub rough: f32,
    /// A slow arc set by Explore over one of the chosen axes; Vary leaves it alone.
    pub arc: bool,
    /// Beats per cycle, locked to the tempo; 0 = free, following `rate`.
    pub sync: f32,
}

impl Default for Modulator {
    fn default() -> Self {
        Modulator {
            id: 0,
            on: true,
            shape: Shape::Sine,
            target: "pan".into(),
            rate: 0.1,
            depth: 0.4,
            phase: 0.0,
            dist: "uniform".into(),
            walk: 1.0,
            jitter: 0.0,
            chance: 1.0,
            glide: 1.0,
            loop_len: 0.0,
            mutate: 0.25,
            polarity: "both".into(),
            seed: 0,
            octaves: 3.0,
            rough: 0.5,
            arc: false,
            sync: 0.0,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        let hall = HallParams::default();
        Settings {
            playing: false,
            volume: 0.55,
            color: 1.0,
            eq: [0.0; 10],
            eq_q: 1.1,
            eq_range: 12.0,
            low_cut: 20.0,
            high_cut: 20000.0,
            pan: 0.0,
            width: 0.85,
            reverb_mix: 0.0,
            reverb_size: 0.6,
            reverb_damp: 0.5,
            reverb_width: 1.0,
            reverb_predelay: 20.0,
            breath_depth: 0.0,
            breath_rate: 0.08,
            fade: 1.5,
            sleep: 0.0,
            v_strands: 0.55,
            v_grain: 0.5,
            v_speed: 0.5,
            v_trail: 0.35,
            v_weight: 0.5,
            v_height: 0.6,
            v_twist: 0.5,
            filter_mode: FilterMode::Off,
            filter_freq: 1200.0,
            filter_res: 0.3,
            dist_mode: DistMode::Off,
            dist_drive: 0.3,
            dist_tone: 8000.0,
            dist_mix: 1.0,
            resonators: Vec::new(),
            mods: Vec::new(),
            theme: "light".into(),
            explore_off: Vec::new(),
            motion: "normal".into(),
            arcs: vec!["bpm".into(), "pitch".into()],
            transpose: 0.0,
            mode: "pro".into(),
            harmony: "off".into(),
            progression: Vec::new(),
            chord_beats: 16.0,
            portamento: 1.5,
            glide_spread: 0.6,
            pal_hue: 350.0,
            pal_span: 280.0,
            pal_sat: 0.88,
            pal_light: 0.46,
            pal_drift: 0.25,
            pal_spread: 0.33,
            bpm: 90.0,
            drums: Vec::new(),
            drum_hall_mix: hall.mix,
            drum_hall_size: hall.size,
            drum_hall_decay: hall.decay,
            drum_hall_damp: hall.damp,
            drum_hall_predelay: hall.predelay,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub settings: Settings,
}

fn preset(name: &str, f: impl FnOnce(&mut Settings)) -> Preset {
    let mut s = Settings::default();
    f(&mut s);
    Preset {
        name: name.into(),
        settings: s,
    }
}

fn steps(chords: &[(f32, Chord)]) -> Vec<HarmonyStep> {
    chords
        .iter()
        .map(|&(shift, chord)| HarmonyStep { shift, chord })
        .collect()
}

pub fn builtin_presets() -> Vec<Preset> {
    vec![
        preset("White", |s| {
            s.color = 0.0;
            s.v_grain = 0.75;
        }),
        preset("Pink", |s| {
            s.color = 1.0;
        }),
        preset("Rain", |s| {
            s.color = 0.45;
            s.eq = [-6.0, -4.0, -2.0, 0.0, 1.0, 2.0, 3.0, 2.0, 0.0, -3.0];
            s.reverb_mix = 0.22;
            s.reverb_size = 0.45;
            s.v_grain = 0.7;
            s.v_speed = 0.65;
        }),
        preset("Sea", |s| {
            s.color = 1.0;
            s.eq = [3.0, 4.0, 3.0, 1.0, 0.0, -1.0, -2.0, -3.0, -5.0, -7.0];
            s.breath_depth = 0.7;
            s.breath_rate = 0.09;
            s.reverb_mix = 0.25;
            s.v_twist = 0.8;
            s.v_speed = 0.35;
        }),
        preset("Nave", |s| {
            s.color = 0.85;
            s.eq = [2.0, 3.0, 2.0, 0.0, -1.0, -2.0, -3.0, -4.0, -6.0, -8.0];
            s.reverb_mix = 0.6;
            s.reverb_size = 0.92;
            s.reverb_damp = 0.6;
            s.reverb_predelay = 60.0;
            s.v_trail = 0.8;
            s.v_speed = 0.3;
        }),
        preset("Drift", |s| {
            s.color = 0.9;
            s.reverb_mix = 0.3;
            s.v_twist = 0.7;
            s.mods = vec![
                Modulator {
                    id: 1,
                    shape: Shape::Smooth,
                    target: "eq".into(),
                    rate: 0.18,
                    depth: 0.45,
                    ..Default::default()
                },
                Modulator {
                    id: 2,
                    shape: Shape::Sine,
                    target: "pan".into(),
                    rate: 0.04,
                    depth: 0.6,
                    ..Default::default()
                },
                Modulator {
                    id: 3,
                    shape: Shape::Smooth,
                    target: "color".into(),
                    rate: 0.07,
                    depth: 0.5,
                    ..Default::default()
                },
            ];
        }),
        preset("Drone", |s| {
            s.color = 1.0;
            s.resonators = vec![Resonator {
                mix: 0.85,
                root: 55.0,
                feedback: 0.82,
                bright: 0.35,
                detune: 0.25,
                chord: Chord::Fifth,
                ..Default::default()
            }];
            s.filter_mode = FilterMode::Lp;
            s.filter_freq = 900.0;
            s.filter_res = 0.45;
            s.dist_mode = DistMode::Soft;
            s.dist_drive = 0.35;
            s.dist_mix = 0.6;
            s.reverb_mix = 0.45;
            s.reverb_size = 0.85;
            s.mods = vec![
                Modulator {
                    id: 1,
                    shape: Shape::Smooth,
                    target: "filterFreq".into(),
                    rate: 0.07,
                    depth: 0.35,
                    ..Default::default()
                },
                Modulator {
                    id: 2,
                    shape: Shape::Smooth,
                    target: "res1.bright".into(),
                    rate: 0.11,
                    depth: 0.4,
                    ..Default::default()
                },
            ];
        }),
        preset("Bells", |s| {
            s.color = 0.7;
            s.resonators = vec![Resonator {
                mix: 0.9,
                root: 220.0,
                feedback: 0.93,
                bright: 0.7,
                chord: Chord::Sus,
                scale: Scale::Pentatonic,
                ..Default::default()
            }];
            s.dist_mode = DistMode::Fold;
            s.dist_drive = 0.25;
            s.dist_mix = 0.35;
            s.reverb_mix = 0.6;
            s.reverb_size = 0.9;
            s.mods = vec![
                Modulator {
                    id: 1,
                    shape: Shape::Steps,
                    target: "res1.root".into(),
                    rate: 0.25,
                    depth: 0.3,
                    ..Default::default()
                },
                Modulator {
                    id: 2,
                    shape: Shape::Smooth,
                    target: "distDrive".into(),
                    rate: 0.09,
                    depth: 0.5,
                    ..Default::default()
                },
            ];
        }),
        // Low brass-like drones in a vast space, moving i - bVI - i - bII.
        preset("Desert", |s| {
            s.color = 0.95;
            s.eq = [3.0, 4.0, 3.0, 1.0, -1.0, -2.0, -3.0, -5.0, -8.0, -10.0];
            s.resonators = vec![
                Resonator {
                    id: 1,
                    mix: 0.85,
                    root: 49.0,
                    feedback: 0.9,
                    bright: 0.45,
                    detune: 0.25,
                    chord: Chord::Minor,
                    ..Default::default()
                },
                Resonator {
                    id: 2,
                    mix: 0.45,
                    root: 98.0,
                    feedback: 0.85,
                    bright: 0.3,
                    detune: 0.4,
                    chord: Chord::Fifth,
                    ..Default::default()
                },
            ];
            s.filter_mode = FilterMode::Lp;
            s.filter_freq = 900.0;
            s.filter_res = 0.35;
            s.dist_mode = DistMode::Soft;
            s.dist_drive = 0.55;
            s.dist_mix = 0.6;
            s.dist_tone = 4000.0;
            s.reverb_mix = 0.6;
            s.reverb_size = 0.95;
            s.reverb_damp = 0.55;
            s.bpm = 66.0;
            s.harmony = "dune".into();
            s.progression = steps(&[
                (0.0, Chord::Minor),
                (8.0, Chord::Major),
                (0.0, Chord::Minor),
                (1.0, Chord::Major),
            ]);
            s.chord_beats = 16.0;
            s.portamento = 2.5;
            s.mods = vec![Modulator {
                id: 1,
                shape: Shape::Perlin,
                target: "filterFreq".into(),
                rate: 0.04,
                depth: 0.25,
                ..Default::default()
            }];
        }),
        // Wide, sliding synth chords in rain, i - bVI - bIII - bVII.
        preset("Neon rain", |s| {
            s.color = 0.55;
            s.eq = [1.0, 2.0, 1.0, 0.0, 0.0, 1.0, 2.0, 1.0, -1.0, -4.0];
            s.width = 1.0;
            s.resonators = vec![Resonator {
                id: 1,
                mix: 0.8,
                root: 65.4,
                feedback: 0.92,
                bright: 0.55,
                detune: 0.55,
                chord: Chord::Minor,
                ..Default::default()
            }];
            s.filter_mode = FilterMode::Lp;
            s.filter_freq = 2200.0;
            s.filter_res = 0.2;
            s.reverb_mix = 0.7;
            s.reverb_size = 0.98;
            s.reverb_predelay = 60.0;
            s.breath_depth = 0.25;
            s.breath_rate = 0.06;
            s.bpm = 72.0;
            s.harmony = "2049".into();
            s.progression = steps(&[
                (0.0, Chord::Minor),
                (8.0, Chord::Major),
                (3.0, Chord::Major),
                (10.0, Chord::Major),
            ]);
            s.chord_beats = 16.0;
            s.portamento = 4.0;
        }),
        preset("Sleep", |s| {
            s.color = 1.0;
            s.volume = 0.4;
            s.eq = [4.0, 5.0, 4.0, 2.0, 0.0, -2.0, -4.0, -6.0, -9.0, -12.0];
            s.high_cut = 6000.0;
            s.breath_depth = 0.3;
            s.breath_rate = 0.05;
            s.fade = 6.0;
            s.v_speed = 0.2;
            s.v_grain = 0.25;
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_resonator_targets_exist() {
        for p in builtin_presets() {
            for m in p
                .settings
                .mods
                .iter()
                .filter(|m| m.target.starts_with("res"))
            {
                let id: u32 = m.target[3..]
                    .split('.')
                    .next()
                    .and_then(|id| id.parse().ok())
                    .expect("resonator id");
                assert!(
                    p.settings.resonators.iter().any(|r| r.id == id),
                    "{}: no resonator for {}",
                    p.name,
                    m.target
                );
            }
        }
    }

    #[test]
    fn json_shape_is_camel_case_and_round_trips() {
        let s = builtin_presets()
            .into_iter()
            .find(|p| p.name == "Bells")
            .unwrap()
            .settings;
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["filterMode"], "off");
        assert_eq!(json["distMode"], "fold");
        assert_eq!(json["resonators"][0]["scale"], "pentatonic");
        assert_eq!(json["mods"][0]["target"], "res1.root");
        assert_eq!(json["mods"][0]["loopLen"], 0.0);
        assert!(json.get("palHue").is_some() && json.get("resMix").is_none());
        let back: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(back.resonators[0].chord, Chord::Sus);
    }
}
