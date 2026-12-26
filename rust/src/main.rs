#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![recursion_limit = "256"]

mod config;
mod engine;
mod history;
mod hots;
mod journal;
mod migration;
mod native;
mod obs;
mod obs_frames;
mod prediction;
mod stats;
mod twitch;

use anyhow::{anyhow, bail, ensure, Context, Result};
use config::Config;
use engine::Engine;
use history::{History, Recent};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        Arc, Mutex, RwLock,
    },
    thread,
    time::Duration,
};

type Query = HashMap<String, String>;

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn secret() -> String {
    hex::encode(rand::random::<[u8; 32]>())
}

fn load_json<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .with_context(|| format!("Failed to read {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

fn save_json(path: &Path, value: &impl Serialize) -> Result<()> {
    save_bytes(path, &serde_json::to_vec(value)?)
}

fn save_bytes(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().context("Missing profile directory")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn profile_lock(dir: &Path) -> Result<File> {
    fs::create_dir_all(dir)?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    options
        .open(dir.join(".instance.lock"))
        .context("Close the other Companion window first")
}

fn apply_reset(dir: &Path) -> Result<()> {
    let marker = dir.join(".reset-profile");
    if !marker.try_exists()? {
        return Ok(());
    }
    for file in [
        "config.json",
        "state.json",
        "sessions.json",
        "replay-statistics.json",
        "tokens.dpapi",
    ] {
        let path = dir.join(file);
        if path.try_exists()? {
            fs::remove_file(path)?;
        }
    }
    fs::remove_file(marker)?;
    Ok(())
}

// The status snapshot stays readable while a blocking OAuth or Helix request
// is in flight. OBS never takes the prediction lock.
struct App {
    dir: PathBuf,
    engine: Mutex<Engine>,
    snapshot: RwLock<(Config, Value)>,
    history: Mutex<History>,
    recent: Mutex<Recent>,
    writes: Mutex<()>,
    quit: AtomicBool,
    stop: AtomicBool,
    stop_generation: AtomicU64,
    smoke: bool,
    _profile: File,
    _legacy: Option<File>,
}

impl App {
    fn open(dir: PathBuf, legacy: Option<File>, smoke: bool) -> Result<Arc<Self>> {
        let lock = profile_lock(&dir)?;
        apply_reset(&dir)?;
        let engine = Engine::open(&dir)?;
        let history = History::open(&dir)?;
        Ok(Arc::new(Self {
            dir,
            snapshot: RwLock::new((engine.cfg.clone(), engine.status())),
            engine: Mutex::new(engine),
            history: Mutex::new(history),
            recent: Mutex::new(Recent::default()),
            writes: Mutex::new(()),
            quit: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            stop_generation: AtomicU64::new(0),
            smoke,
            _profile: lock,
            _legacy: legacy,
        }))
    }

    fn config(&self) -> Config {
        self.snapshot.read().unwrap().0.clone()
    }

    fn busy(&self) -> bool {
        let s = &self.snapshot.read().unwrap().1;
        s["running"] == true
            || s["active"] == true
            || s["creationUnconfirmed"] == true
            || s["authPending"] == true
            || self
                .history
                .try_lock()
                .map(|h| {
                    h.importing()
                        || h.journal.preferences.enabled
                        || h.journal.preferences.mask_enabled
                        || h.journal.preferences.lobby_widget_enabled
                })
                .unwrap_or(true)
    }

    fn close(&self) {
        self.stop.store(true, SeqCst);
        self.quit.store(true, SeqCst);
    }

    fn publish(&self, e: &Engine) {
        *self.snapshot.write().unwrap() = (e.cfg.clone(), e.status());
    }

    fn background(self: &Arc<Self>) -> Vec<thread::JoinHandle<()>> {
        if self.smoke {
            return vec![];
        }
        let app = self.clone();
        let monitor = thread::spawn(move || {
            while !app.quit.load(SeqCst) {
                {
                    let mut e = app.engine.lock().unwrap();
                    if app.quit.load(SeqCst) {
                        break;
                    }
                    if app.stop.load(SeqCst) && e.monitor.started.is_some() {
                        let _ = e.post("automation/stop", &json!({}));
                    } else {
                        e.background(|| app.stop.load(SeqCst));
                    }
                    app.publish(&e);
                }
                thread::sleep(Duration::from_millis(500));
            }
        });
        let app = self.clone();
        let journal = thread::spawn(move || {
            while !app.quit.load(SeqCst) {
                let cfg = app.config();
                let importing = {
                    let mut h = app.history.lock().unwrap();
                    h.tick(&cfg);
                    h.importing()
                };
                thread::sleep(Duration::from_millis(if importing { 15 } else { 300 }));
            }
        });
        vec![monitor, journal]
    }

    fn get(&self, route: &str, q: &Query) -> Result<Value> {
        let (cfg, mut status) = self.snapshot.read().unwrap().clone();
        status["stopping"] = json!(self.stop.load(SeqCst) && status["running"] == true);
        match route {
            "bootstrap" => {
                let mut v = json!({"status":status,"config":cfg});
                if q.get("includeReplays").map(String::as_str) != Some("0") {
                    v["replays"] = json!(self.recent.lock().unwrap().list(&cfg, false));
                }
                Ok(v)
            }
            "status" => Ok(status),
            "replays" => Ok(
                json!({"replays":self.recent.lock().unwrap().list(&cfg,q.get("refresh").is_some_and(|s|s=="1"))}),
            ),
            "sessions" => Ok(self.history.lock().unwrap().dashboard(&cfg, q)),
            "statistics" => self.history.lock().unwrap().stats.query(q),
            "lobby-widget" => Ok(self.history.lock().unwrap().widget(&cfg, true)),
            _ => bail!("Unknown dashboard route"),
        }
    }

    fn post(&self, route: &str, q: &Query, body: &Value) -> Result<Value> {
        ensure!(body.is_object(), "Expected a JSON object");
        let generation = self.stop_generation.load(SeqCst);
        if matches!(route, "automation/stop" | "quit") {
            self.stop_generation.fetch_add(1, SeqCst);
            self.stop.store(true, SeqCst);
            // A blocked manual settlement is allowed to finish, but the
            // monitor sees the stop signal before starting any new work.
            if route == "automation/stop" {
                if let Ok(mut engine) = self.engine.try_lock() {
                    engine.post(route, body)?;
                    self.publish(&engine);
                }
                return Ok(json!({"ok":true}));
            }
        }
        let _write = self.writes.lock().unwrap();
        ensure!(!self.quit.load(SeqCst), "Companion is closing");
        let ok = json!({"ok":true});
        match route {
            "updates/startup-ready" => Ok(ok),
            "quit" => {
                self.close();
                Ok(ok)
            }
            "replay/check" => history::inspect(&self.config()),
            "replayroot/check" => history::roots(body),
            _ if route.starts_with("sessions/") => {
                let cfg = self.config();
                let mut history = self.history.lock().unwrap();
                history.action(route, body, &cfg)?;
                Ok(history.dashboard(&cfg, q))
            }
            _ => {
                if self.smoke
                    && matches!(
                        route,
                        "auth" | "updates/check" | "updates/download" | "updates/install"
                    )
                {
                    bail!("External calls disabled during smoke tests");
                }
                let mut engine = self.engine.lock().unwrap();
                if route == "automation/start" && engine.monitor.started.is_none() {
                    self.stop.store(false, SeqCst);
                    if self.stop_generation.load(SeqCst) != generation || self.quit.load(SeqCst) {
                        self.stop.store(true, SeqCst);
                        bail!("Monitoring start canceled");
                    }
                }
                let result = engine.post(route, body);
                if route == "automation/start" && result.is_ok() && self.stop.load(SeqCst) {
                    engine.post("automation/stop", &json!({}))?;
                    self.publish(&engine);
                    bail!("Monitoring start canceled");
                }
                if let Err(e) = &result {
                    engine.log("error", "request", &e.to_string());
                }
                self.publish(&engine);
                if route == "profile/reset" && result.is_ok() {
                    self.close();
                }
                result
            }
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--obs-guard" {
        return obs::guard();
    }
    let smoke = args.len() == 2 && args[0] == "--smoke";
    let import = args.len() == 1 && args[0] == "--import-go";
    ensure!(
        smoke || import || args.is_empty(),
        "Usage: companion.exe [--import-go | --smoke EMPTY_DIRECTORY]"
    );
    let (dir, legacy) = if smoke {
        let path = PathBuf::from(&args[1]);
        ensure!(
            path.is_dir() && fs::read_dir(&path)?.next().is_none(),
            "Expected an empty test directory"
        );
        (path, None)
    } else {
        let home = dirs::data_local_dir().context("Missing local profile directory")?;
        let original = home.join("HotSTwitchCompanion");
        let old_lock = profile_lock(&original)?;
        let old: Value = load_json(&original.join("state.json"))?;
        ensure!(
            (old["active"].is_null() || old["active"]["dryRun"] == true)
                && old["unconfirmedCreation"].is_null(),
            "Resolve the pending prediction in the previous version before using the Rust preview"
        );
        let preview = home.join("HotSTwitchCompanion-Rust");
        if import {
            migration::copy_profile(&original, &preview)?;
        }
        (preview, Some(old_lock))
    };
    let app = App::open(dir, legacy, smoke)?;
    if smoke {
        return native::smoke(&app);
    }
    let workers = app.background();
    let output = obs::spawn(app.clone());
    let result = native::run(app.clone());
    app.close();
    for worker in workers.into_iter().chain([output]) {
        worker
            .join()
            .map_err(|_| anyhow!("A background worker stopped unexpectedly"))?;
    }
    result
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e:#}");
        #[cfg(windows)]
        if !std::env::args_os().any(|a| a == "--smoke" || a == "--obs-guard") {
            use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
            let text: Vec<_> = format!("{e:#}\0").encode_utf16().collect();
            let title: Vec<_> = "HotS Twitch Companion\0".encode_utf16().collect();
            // SAFETY: both UTF-16 buffers outlive this synchronous call.
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    text.as_ptr(),
                    title.as_ptr(),
                    MB_ICONERROR,
                );
            }
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrupted_state_is_never_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("state.json");
        save_bytes(&path, b"{").unwrap();
        assert!(Engine::open(tmp.path()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"{");
    }

    #[test]
    fn profile_cannot_start_without_confirmation_or_authorization() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), None, true).unwrap();
        let q = Query::new();
        assert!(app.post("automation/start", &q, &json!({})).is_err());
        assert!(app
            .post("automation/start", &q, &json!({"confirmedRealMode":true}))
            .is_err());
        assert_eq!(app.get("status", &q).unwrap()["running"], false);
        assert!(app.post("profile/reset", &q, &json!({})).is_err());
    }

    #[test]
    fn stopping_never_waits_for_a_manual_request() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), None, true).unwrap();
        let _request = app.writes.lock().unwrap();
        let mut engine = app.engine.lock().unwrap();
        engine.monitor.started = Some(now());
        app.publish(&engine);
        app.post("automation/stop", &Query::new(), &json!({}))
            .unwrap();
        assert!(app.stop.load(SeqCst));
        assert_eq!(app.get("status", &Query::new()).unwrap()["stopping"], true);
    }
}
