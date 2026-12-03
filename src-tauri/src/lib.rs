mod audio;
mod drum;
mod dsp;
mod modulation;
mod settings;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use settings::{builtin_presets, Preset, Settings};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

struct App {
    settings: Arc<audio::Shared>,
    meter: Arc<audio::Meter>,
    presets: Mutex<Vec<Preset>>,
    current: Mutex<Option<String>>,
    dirty: AtomicBool,
    dir: PathBuf,
    media: Mutex<Option<Media>>,
}

/// souvlaki's macOS handle talks to MPNowPlayingInfoCenter, which is safe
/// to touch from the main thread; we only ever do that.
struct Media(MediaControls);
unsafe impl Send for Media {}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    settings: Settings,
    presets: Vec<String>,
    current: Option<String>,
}

/// What is restored on launch: the settings and the preset they came from.
#[derive(Serialize, Deserialize)]
struct Session {
    settings: Settings,
    current: Option<String>,
}

#[derive(Serialize)]
struct MeterOut {
    level: f32,
    breath: f32,
    env: f32,
    drum: f32,
    mods: Vec<f32>,
    live: Option<Settings>,
}

impl App {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            settings: self.settings.read().clone(),
            presets: self.presets.lock().iter().map(|p| p.name.clone()).collect(),
            current: self.current.lock().clone(),
        }
    }

    fn save_presets(&self) {
        let p = self.presets.lock();
        if let Ok(json) = serde_json::to_string_pretty(&*p) {
            let _ = std::fs::write(self.dir.join("presets.json"), json);
        }
    }

    fn save_session(&self) {
        let session = Session {
            settings: self.settings.read().clone(),
            current: self.current.lock().clone(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&session) {
            let _ = std::fs::write(self.dir.join("session.json"), json);
        }
    }

    /// Apply a preset, keeping transport, volume, look and explore filters where the listener left them.
    fn apply_preset(&self, name: &str) {
        let found = self.presets.lock().iter().find(|p| p.name == name).cloned();
        let Some(p) = found else { return };
        self.settings.edit(|s| {
            let (playing, volume, theme) = (s.playing, s.volume, std::mem::take(&mut s.theme));
            let explore_off = std::mem::take(&mut s.explore_off);
            let motion = std::mem::take(&mut s.motion);
            let arcs = std::mem::take(&mut s.arcs);
            let mode = std::mem::take(&mut s.mode);
            let pal = (
                s.pal_hue,
                s.pal_span,
                s.pal_sat,
                s.pal_light,
                s.pal_drift,
                s.pal_spread,
            );
            *s = p.settings;
            s.playing = playing;
            s.volume = volume;
            s.theme = theme;
            s.explore_off = explore_off;
            s.motion = motion;
            s.arcs = arcs;
            s.mode = mode;
            (
                s.pal_hue,
                s.pal_span,
                s.pal_sat,
                s.pal_light,
                s.pal_drift,
                s.pal_spread,
            ) = pal;
        });
        *self.current.lock() = Some(p.name);
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Move to the next (`dir` > 0) or previous preset, wrapping around.
    fn step_preset(&self, dir: i32) {
        let names: Vec<String> = self.presets.lock().iter().map(|p| p.name.clone()).collect();
        if names.is_empty() {
            return;
        }
        let cur = self.current.lock().clone();
        let i = cur.and_then(|c| names.iter().position(|n| *n == c));
        let n = names.len() as i32;
        let next = match i {
            Some(i) => ((i as i32 + dir).rem_euclid(n)) as usize,
            None => {
                if dir >= 0 {
                    0
                } else {
                    (n - 1) as usize
                }
            }
        };
        self.apply_preset(&names[next]);
    }
}

fn now_playing(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let st = handle.state::<App>();
        let (playing, title) = {
            let s = st.settings.read();
            let title = st.current.lock().clone().unwrap_or_else(|| {
                if s.color < 0.5 {
                    "White noise".into()
                } else {
                    "Pink noise".into()
                }
            });
            (s.playing, title)
        };
        let mut media = st.media.lock();
        if let Some(m) = media.as_mut() {
            let _ = m.0.set_metadata(MediaMetadata {
                title: Some(&title),
                artist: Some("Rumor"),
                album: Some("Rumori"),
                ..Default::default()
            });
            let _ = m.0.set_playback(if playing {
                MediaPlayback::Playing { progress: None }
            } else {
                MediaPlayback::Paused { progress: None }
            });
        }
    });
}

fn broadcast(app: &AppHandle) {
    let snap = app.state::<App>().snapshot();
    let _ = app.emit("state", snap);
    now_playing(app);
}

// ------------------------------------------------------------------ commands

#[tauri::command]
fn get_state(app: State<App>) -> Snapshot {
    app.snapshot()
}

#[tauri::command]
fn set_settings(handle: AppHandle, app: State<App>, settings: Settings) {
    let changed_transport = app.settings.edit(|s| {
        let changed = s.playing != settings.playing || (s.color < 0.5) != (settings.color < 0.5);
        *s = settings;
        changed
    });
    app.dirty.store(true, Ordering::Relaxed);
    if changed_transport {
        now_playing(&handle);
    }
}

#[tauri::command]
fn get_meter(app: State<App>) -> MeterOut {
    app.settings.catch_up();
    let (level, breath, env) = app.meter.read();
    MeterOut {
        level,
        breath,
        env,
        drum: app.meter.drum(),
        mods: app.meter.mods(),
        live: app.meter.live(),
    }
}

#[tauri::command]
fn hit_drum(app: State<App>, id: u32) {
    app.settings.hit(id);
}

#[tauri::command]
fn mark_custom(app: State<App>) {
    *app.current.lock() = None;
}

#[tauri::command]
fn load_preset(handle: AppHandle, app: State<App>, name: String) -> Snapshot {
    app.apply_preset(&name);
    now_playing(&handle);
    app.snapshot()
}

#[tauri::command]
fn step_preset(handle: AppHandle, app: State<App>, dir: i32) -> Snapshot {
    app.step_preset(dir);
    now_playing(&handle);
    app.snapshot()
}

#[tauri::command]
fn save_preset(app: State<App>, name: String) -> Snapshot {
    let name = name.trim().to_string();
    if !name.is_empty() {
        let mut s = app.settings.read().clone();
        s.playing = false;
        {
            let mut p = app.presets.lock();
            if let Some(existing) = p.iter_mut().find(|x| x.name == name) {
                existing.settings = s;
            } else {
                p.push(Preset {
                    name: name.clone(),
                    settings: s,
                });
            }
        }
        *app.current.lock() = Some(name);
        app.save_presets();
    }
    app.snapshot()
}

#[tauri::command]
fn delete_preset(app: State<App>, name: String) -> Snapshot {
    app.presets.lock().retain(|p| p.name != name);
    {
        let mut c = app.current.lock();
        if c.as_deref() == Some(name.as_str()) {
            *c = None;
        }
    }
    app.save_presets();
    app.snapshot()
}

#[tauri::command]
fn reset_presets(app: State<App>) -> Snapshot {
    *app.presets.lock() = builtin_presets();
    app.save_presets();
    app.snapshot()
}

#[tauri::command]
fn export_preset(app: State<App>) -> String {
    let s = app.settings.read().clone();
    let name = app
        .current
        .lock()
        .clone()
        .unwrap_or_else(|| "Untitled".into());
    serde_json::to_string_pretty(&Preset { name, settings: s }).unwrap_or_default()
}

#[tauri::command]
fn import_preset(app: State<App>, json: String) -> Result<Snapshot, String> {
    let p: Preset = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    {
        let mut list = app.presets.lock();
        list.retain(|x| x.name != p.name);
        list.push(p.clone());
    }
    app.save_presets();
    app.apply_preset(&p.name);
    Ok(app.snapshot())
}

// ------------------------------------------------------------------ setup

fn load_json<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn on_media(app: &AppHandle, ev: MediaControlEvent) {
    let st = app.state::<App>();
    let preset_changed = matches!(ev, MediaControlEvent::Next | MediaControlEvent::Previous);
    match ev {
        MediaControlEvent::Play => st.settings.edit(|s| s.playing = true),
        MediaControlEvent::Pause | MediaControlEvent::Stop => {
            st.settings.edit(|s| s.playing = false)
        }
        MediaControlEvent::Toggle => st.settings.edit(|s| s.playing = !s.playing),
        MediaControlEvent::Next => st.step_preset(1),
        MediaControlEvent::Previous => st.step_preset(-1),
        _ => return,
    }
    st.dirty.store(true, Ordering::Relaxed);
    if preset_changed {
        broadcast(app);
    } else {
        let _ = app.emit("transport", st.settings.read().playing);
        now_playing(app);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("rumor"));
            let _ = std::fs::create_dir_all(&dir);

            let mut presets: Vec<Preset> =
                load_json(&dir.join("presets.json")).unwrap_or_else(builtin_presets);
            // Factory presets added in later versions join the list once;
            // ones the listener deleted stay deleted.
            let seen_path = dir.join("builtins_seen.json");
            let mut seen: Vec<String> = load_json(&seen_path)
                .unwrap_or_else(|| presets.iter().map(|p| p.name.clone()).collect());
            for b in builtin_presets() {
                if !seen.contains(&b.name) {
                    seen.push(b.name.clone());
                    if !presets.iter().any(|p| p.name == b.name) {
                        presets.push(b);
                    }
                }
            }
            if let Ok(j) = serde_json::to_string(&seen) {
                let _ = std::fs::write(&seen_path, j);
            }
            // Reopen exactly as it was left, sound included (it fades back in).
            let (settings, current) = match load_json::<Session>(&dir.join("session.json")) {
                Some(s) => (s.settings, s.current),
                None => (Settings::default(), Some("Pink".to_string())),
            };
            // Paint the window in the theme's paper before the page loads, so dark themes don't flash white.
            if settings.theme.ends_with("dark") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_background_color(Some(tauri::window::Color(0, 0, 0, 255)));
                }
            }
            let shared = Arc::new(audio::Shared::new(settings));
            let meter = Arc::new(audio::Meter::default());
            audio::start(shared.clone(), meter.clone());

            app.manage(App {
                settings: shared,
                meter,
                presets: Mutex::new(presets),
                current: Mutex::new(current),
                dirty: AtomicBool::new(false),
                dir,
                media: Mutex::new(None),
            });
            app.state::<App>().save_presets();

            // System media keys / Now Playing.
            let handle = app.handle().clone();
            match MediaControls::new(PlatformConfig {
                dbus_name: "rumor",
                display_name: "Rumor",
                hwnd: None,
            }) {
                Ok(mut controls) => {
                    let h = handle.clone();
                    let _ = controls.attach(move |ev| on_media(&h, ev));
                    *app.state::<App>().media.lock() = Some(Media(controls));
                    now_playing(&handle);
                }
                Err(e) => eprintln!("rumor: media controls unavailable: {e:?}"),
            }

            // Persist the session lazily.
            let h = handle.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(2));
                let st = h.state::<App>();
                if st.dirty.swap(false, Ordering::Relaxed) {
                    st.save_session();
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                window.app_handle().state::<App>().save_session();
            }
        })
        .invoke_handler(tauri::generate_handler![
            hit_drum,
            get_state,
            set_settings,
            get_meter,
            mark_custom,
            load_preset,
            step_preset,
            save_preset,
            delete_preset,
            reset_presets,
            export_preset,
            import_preset
        ])
        .build(tauri::generate_context!())
        .expect("error while building Rumor")
        .run(|app, event| {
            if let tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. } = event {
                if let Some(st) = app.try_state::<App>() {
                    st.save_session();
                }
            }
        });
}
