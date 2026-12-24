//! Profile-wide research controls. Timers stay installed and can wake up, but
//! workers must pass the same gate before starting a model or requesting data.
pub(crate) mod hours;
use crate::{analyst, home, profile, save_json, state};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Enabled,
    Paused,
    Stopped,
}
use Mode::*;

fn mode() -> Result<Mode> {
    match File::open(state().join("research-mode.json")) {
        Ok(file) => Ok(serde_json::from_reader(file)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Enabled),
        Err(e) => Err(e.into()),
    }
}

// Identify a pause/resume even when it falls between health timer ticks.
pub(crate) fn epoch() -> i64 {
    modified("research-mode.json").max(hours::epoch())
}
fn modified(file: &str) -> i64 {
    std::fs::metadata(state().join(file))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i64)
}
pub(crate) fn enabled() -> Result<bool> {
    Ok(mode()? == Enabled && hours::open()?)
}

fn save(value: Mode) -> Result<()> {
    save_json(state().join("research-mode.json"), &json!(value))
}

fn lock(name: &str) -> Result<File> {
    Ok(File::options()
        .create(true)
        .append(true)
        .open(state().join(name))?)
}

fn occupied(name: &str) -> Result<bool> {
    match lock(name)?.try_lock() {
        Ok(()) => Ok(false),
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(e) => Err(e.into()),
    }
}

static WORKER: AtomicBool = AtomicBool::new(false);

// Once closed, let every thread in this scan observe cancellation, even
// if the owner edits the hours again while the worker is cleaning up.
static WINDOW_CLOSED: AtomicBool = AtomicBool::new(false);

#[derive(PartialEq)]
pub enum Work {
    Manual,
    Scheduled,
    Continuous,
}

// Keep the shared lock through cleanup so a quick restart cannot clear a stop
// before all workers have seen it. Each CLI process runs just one command.
pub fn enter(work: Work) -> Result<Option<File>> {
    let workers = lock("research-workers.lock")?;
    workers.lock_shared()?;
    let current = mode()?;
    if current != Enabled {
        let status = if current == Paused {
            "paused"
        } else {
            "stopped"
        };
        if work != Work::Manual {
            eprintln!("Research is {status}. Skipping this cycle.");
            return Ok(None);
        }
        bail!("Research is {status}. Use the dashboard to enable it.");
    }
    if work != Work::Continuous && !hours::open()? {
        if work == Work::Scheduled {
            eprintln!("Outside working hours. Skipping this cycle.");
            return Ok(None);
        }
        bail!("Outside working hours. Check Settings → Working hours.");
    }
    WORKER.store(true, Ordering::Relaxed);
    Ok(Some(workers))
}

pub fn cancelled() -> bool {
    if !WORKER.load(Ordering::Relaxed) {
        return false;
    }
    if matches!(mode(), Ok(Stopped) | Err(_)) || WINDOW_CLOSED.load(Ordering::Relaxed) {
        return true;
    }
    if !hours::open().unwrap_or(false) {
        WINDOW_CLOSED.store(true, Ordering::Relaxed);
        return true;
    }
    false
}

// Called by the watcher only after all threads and the model have exited.
pub fn closed_for_hours() -> bool {
    WINDOW_CLOSED.swap(false, Ordering::Relaxed)
}

pub fn wait_for_hours() -> Result<bool> {
    while !crate::STOP.load(Ordering::Relaxed) {
        match mode()? {
            Stopped => return Ok(false),
            Enabled if hours::open()? => return Ok(true),
            _ => (),
        }
        thread::sleep(Duration::from_secs(1));
    }
    Ok(false)
}

pub fn paused() -> Result<bool> {
    Ok(mode()? == Paused)
}

// The bundled user units target the default profile only. Never start them
// from a dashboard using a separate EDGEFORAGER_HOME.
fn scheduled() -> bool {
    env::home_dir().is_some_and(|dir| home() == dir.join(".edgeforager"))
        && Command::new("timeout")
            .args([
                "2",
                "systemctl",
                "--user",
                "is-active",
                "--quiet",
                "edgeforager-scan.timer",
            ])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

pub fn status() -> Result<Value> {
    Ok(json!({
        "mode": mode()?,
        "hours": hours::status()?,
        "watching": occupied("watch.lock")?,
        "validating": occupied("validation.lock")?,
        "workers": occupied("research-workers.lock")?,
        "scheduled": scheduled(),
        "configured": home().join("profile.json").is_file(),
    }))
}

fn start_watch(timer: bool) -> Result<()> {
    if timer {
        let result = Command::new("timeout")
            .args([
                "3",
                "systemctl",
                "--user",
                "--no-block",
                "start",
                "edgeforager-scan.service",
            ])
            .status()?;
        ensure!(result.success(), "Could not start the scheduled scan.");
    } else {
        // Use the normal watcher, with its exclusive lock and saved local
        // settings. Never construct arguments from a browser request.
        let mut child = Command::new("/proc/self/exe")
            .arg("watch")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Could not start the watcher")?;
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(25));
            if child.try_wait()?.is_some() {
                bail!("Watcher exited. Check your local model and available resources.");
            }
            if occupied("watch.lock")? {
                thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        bail!("Watcher did not start. Check your profile, local model and resources.");
    }
    Ok(())
}

pub fn change(data: &Value) -> Result<()> {
    if data["action"] == "hours" {
        return hours::set(
            data.get("window").context("Missing working hours.")?,
            Some(
                data.get("previous")
                    .context("Missing previous working hours.")?,
            ),
        );
    }
    let writer = lock("research-mode.lock")?;
    writer.lock()?;
    let old = mode()?;
    ensure!(
        data["previous"] == json!(old),
        "Research status changed. Try again."
    );
    match (old, data["action"].as_str()) {
        (Enabled, Some("pause")) => save(Paused),
        (Enabled | Paused, Some("stop")) => save(Stopped),
        (Paused, Some("resume")) | (Stopped, Some("restart")) | (Enabled, Some("start")) => {
            let watching = occupied("watch.lock")?;
            let timer = scheduled();
            let busy = occupied("research-workers.lock")?;
            if old == Stopped {
                ensure!(!busy && !watching, "Research is still stopping.");
            }
            if old == Enabled {
                ensure!(!watching && !timer && !busy, "Research is already active.");
            }
            if watching || (old == Paused && busy) || (timer && !hours::open()?) {
                return save(Enabled);
            }
            if !crate::mandates::prices_only()? {
                let p = profile()?;
                let model = p["active_chat_model"]
                    .as_str()
                    .context("Missing chat model")?;
                let spec = &analyst::models()?[model];
                // Re-enable explicit CLI runs without opting into hosted inference.
                if spec["backend"] == "bedrock" && old != Enabled {
                    return save(Enabled);
                }
                analyst::validate_route(model, None)?;
                ensure!(
                    spec["backend"] != "llama-server" || spec["installed"] == true,
                    "Install the selected local model before starting research."
                );
            }
            save(Enabled)?;
            if let Err(e) = start_watch(timer) {
                save(old)?;
                return Err(e);
            }
            Ok(())
        }
        _ => bail!("Invalid research action for the current state."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_serializes_as_expected_lowercase_strings() -> Result<()> {
        for (mode, expected) in [
            (Enabled, r#""enabled""#),
            (Paused, r#""paused""#),
            (Stopped, r#""stopped""#),
        ] {
            let encoded = serde_json::to_string(&mode)?;
            assert_eq!(encoded, expected);
            let decoded: Mode = serde_json::from_str(&encoded)?;
            assert!(decoded == mode);
        }
        assert!(serde_json::from_str::<Mode>(r#""running""#).is_err());
        Ok(())
    }

    #[test]
    fn closed_for_hours_resets_window_flag_after_reading() {
        WINDOW_CLOSED.store(true, Ordering::Relaxed);
        assert!(closed_for_hours());
        assert!(!closed_for_hours());
    }
}
