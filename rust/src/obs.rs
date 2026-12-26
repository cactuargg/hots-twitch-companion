//! Native OBS Image sources. The rendering thread never waits for Twitch.
//! A small second process owns mask.png. EOF or a missed heartbeat puts the
//! cover back even when the main window is killed while a game is running.
use crate::{journal::Preferences, obs_frames::*, App, Query};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{atomic::Ordering::SeqCst, mpsc, Arc},
    thread,
    time::{Duration, UNIX_EPOCH},
};

fn write_png(path: &Path, bytes: &[u8]) -> Result<()> {
    // OBS compares timestamps in seconds. Two commands inside the same
    // second must still change that value, including hide followed by show.
    let previous = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    let mut f = tempfile::NamedTempFile::new_in(path.parent().context("Missing OBS folder")?)?;
    f.write_all(bytes)?;
    f.flush()?;
    let timestamp = f
        .as_file()
        .metadata()?
        .modified()?
        .duration_since(UNIX_EPOCH)?
        .as_secs();
    if let Some(old) = previous.filter(|&old| old >= timestamp) {
        f.as_file()
            .set_modified(UNIX_EPOCH + Duration::from_secs(old.saturating_add(1)))?;
    }
    f.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn mask(dir: &Path, visible: bool) -> Result<()> {
    let source = dir.join(if visible { "cover.png" } else { "clear.png" });
    let bytes = fs::read(source)?;
    ensure!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "Invalid OBS frame");
    write_png(&dir.join("mask.png"), &bytes)
}

fn watch(dir: &Path, rx: mpsc::Receiver<u8>, limit: Duration) -> Result<()> {
    let mut last = None;
    let mut armed = true;
    loop {
        let (draw, force, end) = match rx.recv_timeout(limit) {
            Ok(b'D') => {
                armed = false;
                (false, false, false)
            }
            Ok(b'H') => {
                armed = true;
                (false, false, false)
            }
            Ok(b'V') => {
                armed = true;
                (true, false, false)
            }
            Ok(b'R') => {
                armed = true;
                (true, true, false)
            }
            Ok(_) => (true, true, true),
            Err(mpsc::RecvTimeoutError::Disconnected) => (armed, false, true),
            Err(mpsc::RecvTimeoutError::Timeout) => (armed, false, false),
        };
        if force || last != Some(draw) || !dir.join("mask.png").is_file() {
            let mut attempt = mask(dir, draw);
            for _ in 0..5 {
                if attempt.is_ok() {
                    break;
                }
                thread::sleep(Duration::from_millis(60));
                attempt = mask(dir, draw);
            }
            attempt?;
            last = Some(draw);
        }
        if end {
            return Ok(());
        }
    }
}

pub fn guard() -> Result<()> {
    let dir = std::env::current_dir()?;
    ensure!(
        dir.ends_with("obs") && dir.join("cover.png").is_file() && dir.join("clear.png").is_file(),
        "Missing OBS frames"
    );
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for byte in std::io::stdin().lock().bytes() {
            let Ok(command) = byte else { break };
            if tx.send(command).is_err() {
                break;
            }
        }
    });
    watch(&dir, rx, Duration::from_secs(4))
}

struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

fn start(dir: &Path) -> Result<Guard> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--obs-guard")
        .current_dir(dir)
        .stdin(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    Ok(Guard(cmd.spawn()?))
}

fn signal(child: &mut Guard, byte: u8) -> Result<()> {
    ensure!(child.0.try_wait()?.is_none(), "OBS mask guard stopped");
    child
        .0
        .stdin
        .as_mut()
        .context("Missing mask guard")?
        .write_all(&[byte])?;
    Ok(())
}

#[derive(Default)]
struct Frames {
    score: Option<(bool, Value)>,
    lobby: Option<(bool, Value)>,
    cover: Option<(bool, String)>,
}

// Do not invalidate the cached PNG for each millisecond remaining. The renderer
// still needs to distinguish an active estimate from an expired one.
fn score_projection(mut score: Value) -> Value {
    if let Some(chance) = score["chance"].as_object_mut() {
        if let Some(value) = chance.get_mut("visibleForMS") {
            if value.as_i64().is_some_and(|remaining| remaining > 0) {
                *value = Value::from(1);
            }
        }
    }
    score
}

impl Frames {
    fn update(&mut self, app: &App, dir: &Path, guard: &mut Guard) -> Result<()> {
        let cfg = app.config();
        let ru = cfg.lang == "ru";
        let (score, lobby, p, visible) = {
            let h = app.history.lock().unwrap();
            let q = Query::from([("source".into(), "score".into())]);
            let vis = h.display(&cfg, &Query::from([("source".into(), "mask".into())]))
                ["maskVisible"]
                == true;
            (
                h.display(&cfg, &q),
                h.widget(&cfg, false),
                h.journal.preferences.clone(),
                vis,
            )
        };
        let key = (ru, crate::hots::content_sha(p.mask_image.as_bytes()));
        let changed = self.cover.as_ref() != Some(&key) || !dir.join("cover.png").exists();
        if changed {
            write_png(&dir.join("cover.png"), &render_mask(&p, true, ru)?)?;
            self.cover = Some(key);
        }
        signal(
            guard,
            if !p.mask_enabled {
                b'D'
            } else if !visible {
                b'H'
            } else if changed {
                b'R'
            } else {
                b'V'
            },
        )?;
        let current = (ru, score_projection(score));
        if self.score.as_ref() != Some(&current) || !dir.join("score.png").exists() {
            write_png(&dir.join("score.png"), &render_score(&current.1, ru)?)?;
            self.score = Some(current);
        }
        let current = (ru, lobby);
        if self.lobby.as_ref() != Some(&current) || !dir.join("lobby.png").exists() {
            write_png(&dir.join("lobby.png"), &render_lobby(&current.1, ru)?)?;
            self.lobby = Some(current);
        }
        Ok(())
    }
}

fn initialize(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let basic = Preferences::default();
    write_png(&dir.join("cover.png"), &render_mask(&basic, true, true)?)?;
    write_png(&dir.join("clear.png"), &render_mask(&basic, false, true)?)?;
    mask(dir, true)
}

pub fn spawn(app: Arc<App>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let dir = app.dir.join("obs");
        while !app.quit.load(SeqCst) {
            let run = || -> Result<()> {
                initialize(&dir)?;
                let mut guard = start(&dir)?;
                let mut frames = Frames::default();
                while !app.quit.load(SeqCst) {
                    frames.update(&app, &dir, &mut guard)?;
                    app.history.lock().unwrap().problem.clear();
                    thread::sleep(Duration::from_millis(500));
                }
                Ok(())
            };
            if let Err(e) = run() {
                let _ = mask(&dir, true);
                app.history.lock().unwrap().problem = format!("OBS: {e}");
                thread::sleep(Duration::from_secs(1));
            }
        }
        let off = serde_json::json!({"enabled":false,"preferences":{"enabled":false}});
        if let Ok(bytes) = render_score(&off, true) {
            let _ = write_png(&dir.join("score.png"), &bytes);
        }
        if let Ok(bytes) = render_lobby(&off, true) {
            let _ = write_png(&dir.join("lobby.png"), &bytes);
        }
    })
}

pub fn smoke(app: &App) -> Result<()> {
    let dir = app.dir.join("obs");
    initialize(&dir)?;
    let mut guard = start(&dir)?;
    let mut frames = Frames::default();
    frames.update(app, &dir, &mut guard)?;
    let cover = fs::read(dir.join("cover.png"))?;
    let clear = fs::read(dir.join("clear.png"))?;
    ensure!(cover != clear, "Cover must not be transparent");
    signal(&mut guard, b'H')?;
    for _ in 0..50 {
        if fs::read(dir.join("mask.png"))? == clear {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    ensure!(
        fs::read(dir.join("mask.png"))? == clear,
        "Guard did not receive hide command"
    );
    drop(guard);
    ensure!(
        fs::read(dir.join("mask.png"))? == cover,
        "Mask guard failed on disconnect"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn estimate_remains_visible_until_expiration_without_rewriting_the_png() {
        let frame = |ms: i64| {
            score_projection(serde_json::json!({"chance":{"percent":57,"visibleForMS":ms}}))
        };
        assert_eq!(frame(4500), frame(100));
        assert_eq!(frame(100)["chance"]["visibleForMS"], 1);
        assert_ne!(frame(100), frame(0));
        assert_eq!(frame(0)["chance"]["visibleForMS"], 0);
    }

    #[test]
    fn guard_restores_cover_even_if_the_parent_only_hangs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_owned();
        let png = b"\x89PNG\r\n\x1a\n";
        fs::write(path.join("cover.png"), [&png[..], b"cover"].concat()).unwrap();
        fs::write(path.join("clear.png"), [&png[..], b"clear"].concat()).unwrap();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || watch(&path, rx, Duration::from_millis(300)));
        tx.send(b'H').unwrap();
        let get = || fs::read(dir.path().join("mask.png")).unwrap_or_default();
        for _ in 0..40 {
            if get().ends_with(b"clear") {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(get().ends_with(b"clear"));
        for _ in 0..80 {
            if get().ends_with(b"cover") {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        assert!(get().ends_with(b"cover"));
        drop(tx);
        worker.join().unwrap().unwrap();
    }
}
