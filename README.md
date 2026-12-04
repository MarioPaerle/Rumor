<p align="center">
  <img src="brand/icon-1024.png" alt="Rumor" width="220">
</p>

<h1 align="center">Rumor</h1>

<p align="center"><em>Rumor</em> is Latin for a murmur, a low noise. This is a little Mac app that makes one.</p>

<p align="center"><a href="https://github.com/MarioPaerle/Rumor/releases/latest/download/Rumor.dmg"><b>Download Rumor for Mac</b></a> · Apple Silicon · <a href="https://github.com/MarioPaerle/Rumor/releases/latest">all releases</a></p>

---

White noise, pink noise, and everything that happens when you start leaning on them.

You press play and the room fills with a soft hiss. Turn the colour knob and it warms from white into pink. Pull a few EQ bands and it becomes rain, or a far-off sea. Add a resonance and the noise starts to *sing*: it settles on a note, a fifth, a chord, and suddenly you're sitting inside a drone. Let a few slow LFOs wander over it and it never quite repeats.

The window is just a white page with the sound drawn across it. Every knob changes the drawing too: pink turns the line into ribbons, white into a fine fur, reverb leaves trails, resonance pulls the strands into tune.

<p align="center">
  <img src="brand/screenshot.png" alt="Rumor, a pink-noise drone on a white page" width="820">
  <br><br>
  <img src="brand/screenshot-dark.png" alt="The same sound in the colour theme" width="820">
</p>

## What's inside

Under the wordmark, **mode: simple** keeps just the noise, the resonances and the space; **mode: pro** opens everything below.

- **White ↔ pink noise**, a 10-band EQ, low and high cuts, stereo width, pan.
- **Resonances**: up to four tuned resonators at once, each with its own chord and scale. This is where the drones come from. One kind is a **Shepard tone**: octaves that climb (or fall) forever, as fast or as slow as you like. A **harmony** can carry them through a progression of chords in time with the tempo, gliding from one to the next: dark, slow progressions in the vein of Dune and Blade Runner 2049, or one made up on the spot.
- **A resonant filter** and **four kinds of distortion** (soft, hard, fold, bitcrush).
- **Reverb**, a slow "breath" swell, fades and a sleep timer.
- **Drums**: big ensemble drums, simulated rather than sampled. A struck skin, a few players who never quite agree, a cathedral-sized hall. Strike them by hand or give them a rhythm: a steady pulse, a heartbeat, a gallop, a march, one made up on the spot, or a **Risset rhythm**, the beat that keeps rushing forward without ever getting faster. Every setting, pitch included, can be moved by an LFO.
- **Tempo**: LFOs can lock to the beat, from a sixteenth to four bars.
- **Modulation**: regular LFOs, random ones (with control over *how* random: distribution, step size, irregular timing, loops that slowly mutate) and Perlin noise. LFOs can move other LFOs.
- **Explore** rolls a new sound for you, sometimes with drums and a rhythm of their own. **Vary** sets the sound wandering: it glides slowly from one nearby point to the next, rhythms included, one step fading in as another fades out. **Drift** roams further, through very different sounds. **Back** takes you back. **Explore filters** tell them what to leave alone (keep your resonances, no drums, nothing fast…), and choose the **slow arcs**: axes such as the tempo and the pitch that Explore sets and then lets rise and fall, ten to twenty times slower than everything else, while Vary leaves them be.
- Presets you can save, copy and paste.
- Black, white and colour themes, with a palette you can play with (and modulate, of course).
- The Mac's play/pause and skip keys work: skip moves between presets.
- It reopens exactly as you left it.

## Download

Grab **[Rumor.dmg](https://github.com/MarioPaerle/Rumor/releases/latest/download/Rumor.dmg)**, open it and drag Rumor into Applications. It runs on Apple Silicon Macs (M1 and later).

Rumor isn't signed with an Apple developer certificate, so the first time macOS will say it can't check it. Click **Done**, then go to **System Settings → Privacy & Security**, scroll down and click **Open Anyway**. You only do this once. (Or, in Terminal: `xattr -dr com.apple.quarantine /Applications/Rumor.app`.)

## Energy

Almost all the energy Rumor uses while it plays goes into drawing the moving picture; the sound itself costs a few percent of one core. With the window minimised or hidden nothing is drawn, and when paused the audio switches off entirely, so the Mac can sleep.

With the window open, **Settings → Picture → Motion** chooses how often the picture is redrawn. Rough share of one Apple Silicon core while playing, window open:

| Motion | Frames a second | CPU |
|---|---|---|
| Fluid | 60 | ~65% |
| Normal (default) | 30 | ~43% |
| Calm | 12 | ~21% |
| Still | 1 | ~1% |

A picture that moves can't be free: if you want Rumor to cost nothing, choose Still, or minimise the window.

## Keys

`space` play · `←` `→` presets · `↑` `↓` volume · `R` explore · `V` vary · `⌘Z` back · `N` resonances · `M` modulation · `D` drums · `H` strike · `T` theme

## As a plugin

`plugin/` is Rumor for your DAW or Carla, as VST3 and CLAP: white and pink noise tuned into notes by resonances, with the app's equaliser, filter, distortion, breath and space, and four LFOs (periodic, random, Perlin, with the same control over their randomness) that you can build by hand or roll at random, and that can move one another; each LFO draws its live waveform and can lock to the tempo (the host's, or Rumor's own BPM), and strong volume movements from Randomize or Explore always do. One to four resonances ring on each note, spaced as unison, octave, fifth, major, minor, sus, 7th or cluster. **Explore** rolls a whole new sound; the **preset** library keeps the ones you like (as JSON in `~/Library/Audio/Presets/Rumor`, since some hosts, Carla 2.5 among them, can't keep a VST3's state). No drums, rhythms or harmony progressions. Play it from a keyboard **mono** (legato, with an optional slide) or **poly** (eight voices), shaped by an **attack, hold, decay, sustain, release** envelope, or leave it as a **drone**. Its window is the app's console without the waveform. With eight voices, four LFOs and every effect on it runs about fifty times faster than real time.

```bash
cd plugin
cargo xtask bundle rumor_plugin --release
```

The bundles land in `target/bundled/` (or your Cargo target directory); copy `Rumor.vst3` to `~/Library/Audio/Plug-Ins/VST3` and `Rumor.clap` to `~/Library/Audio/Plug-Ins/CLAP`.

## Building it

You need [Rust](https://rustup.rs) and Node.

```bash
npm install
npx tauri build
```

The app ends up in `src-tauri/target/release/bundle/macos/Rumor.app`. For a live dev window use `npx tauri dev`.

Rumor is written in Rust (the sound, with [cpal](https://github.com/RustAudio/cpal)) and plain HTML/JS (the picture), held together by [Tauri](https://tauri.app).
