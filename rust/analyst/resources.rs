//! Resource admission and stop checks. Only the managed child is stopped.
use anyhow::{Result, ensure};
use serde_json::{Value as V, json};
use std::{
    fs,
    path::Path,
    process::{Child, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

fn memory() -> Option<(u64, u64)> {
    let mem = fs::read_to_string("/proc/meminfo").ok()?;
    let read = |name: &str| {
        let mut parts = mem
            .lines()
            .find(|line| line.starts_with(name))?
            .split_whitespace();
        let value = parts.nth(1)?.parse::<u64>().ok()?.checked_mul(1024)?;
        (parts.next()? == "kB").then_some(value)
    };
    let (mut total, mut avail) = (read("MemTotal:")?, read("MemAvailable:")?);
    if total == 0 || avail > total {
        return None;
    }
    let root = Path::new("/sys/fs/cgroup");
    if root.join("cgroup.controllers").is_file() {
        let cg = fs::read_to_string("/proc/self/cgroup").ok()?;
        let group = cg
            .lines()
            .find_map(|s| s.strip_prefix("0::/"))
            .unwrap_or("");
        let mut dir = root.join(group);
        if group.contains("..") || !dir.starts_with(root) {
            dir = root.to_owned();
        }
        loop {
            for key in ["memory.max", "memory.high"] {
                let path = dir.join(key);
                if !path.exists() {
                    continue;
                }
                let val = fs::read_to_string(path).ok()?;
                if val.trim() == "max" {
                    continue;
                }
                let limit = val.trim().parse::<u64>().ok()?;
                let current = fs::read_to_string(dir.join("memory.current"))
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()?;
                total = total.min(limit);
                avail = avail.min(limit.saturating_sub(current));
            }
            if dir == root || !dir.pop() {
                break;
            }
        }
    }
    Some((total, avail))
}
pub(crate) const TEMPERATURE_LIMIT: &str = "Temperature reached the application limit";

pub(super) fn reason(sample: &V, reserve: u64, start: bool) -> Option<&'static str> {
    if sample["supported"] != true {
        return None;
    }
    if sample["memory_available_bytes"].as_u64().unwrap_or(0)
        <= sample["memory_floor_bytes"]
            .as_u64()?
            .saturating_add(reserve)
    {
        return Some("Not enough available memory for this model and the system reserve");
    }
    if start && sample["dgx_spark"] == true && sample["gpu_temperature_c"].is_null() {
        return Some("DGX Spark GPU temperature unavailable");
    }
    let margin = if start { 5.0 } else { 0.0 };
    for (field, limit) in [("gpu_temperature_c", 80.), ("thermal_temperature_c", 85.)] {
        if sample[field].as_f64().is_some_and(|v| v >= limit - margin) {
            return Some(TEMPERATURE_LIMIT);
        }
    }
    None
}

pub fn resources() -> Result<V> {
    let mut dgx = ["/sys/class/dmi/id/product_name", "/proc/device-tree/model"]
        .iter()
        .any(|p| {
            fs::read_to_string(p)
                .unwrap_or_default()
                .to_ascii_lowercase()
                .replace('_', " ")
                .contains("dgx spark")
        });
    let mem = memory();
    let floor = (8 << 30).max(mem.map_or(0, |m| m.0.div_ceil(10)));
    let mut gpu = vec![];
    if let Ok(out) = super::clean("timeout")
        .args([
            "2",
            "nvidia-smi",
            "--query-gpu=name,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            dgx |= line.to_ascii_uppercase().contains("GB10");
            if let Some(temp) = line
                .rsplit_once(',')
                .and_then(|p| p.1.trim().parse::<f64>().ok())
                .filter(|v| (-20.0..=150.0).contains(v))
            {
                gpu.push(temp)
            } else {
                gpu.clear();
                break;
            }
        }
    }
    let zones = fs::read_dir("/sys/class/thermal")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|p| p.file_name().to_string_lossy().starts_with("thermal_zone"))
        .filter_map(|p| {
            fs::read_to_string(p.path().join("temp"))
                .ok()?
                .trim()
                .parse::<f64>()
                .ok()
        })
        .map(|d| d / 1000.)
        .filter(|d| (-20.0..=150.0).contains(d))
        .collect::<Vec<_>>();
    let warnings = if gpu.is_empty() && zones.is_empty() {
        vec!["No temperature sensors available."]
    } else {
        vec![]
    };
    let mut sample = json!({
        "supported":cfg!(target_os="linux"),"dgx_spark":dgx,
        "memory_total_bytes":mem.map(|m|m.0),"memory_available_bytes":mem.map(|m|m.1),
        "memory_floor_bytes":floor,"gpu_temperature_c":gpu.iter().copied().reduce(f64::max),
        "gpu_sensors":gpu.len(),"thermal_temperature_c":zones.iter().copied().reduce(f64::max),
        "thermal_sensors":zones.len(),"warnings":warnings,
        "limits":{"gpu_c":80,"thermal_c":85,"startup_margin_c":5,"interval_seconds":3}
    });
    let why = reason(&sample, 0, true);
    sample["reason"] = json!(why);
    sample["safe_to_start"] = json!(why.is_none());
    Ok(sample)
}
fn running_alarm(initial: &V) -> Option<&'static str> {
    // A transient sysfs read failure or nvidia-smi timeout must be confirmed
    // immediately. Never retry a measured temperature or memory violation.
    for _ in 0..2 {
        let Ok(sample) = resources() else {
            return Some("Resource monitoring failed");
        };
        if let Some(why) = reason(&sample, 0, false) {
            return Some(why);
        }
        let missing = initial["dgx_spark"] == true
            && ["gpu_sensors", "thermal_sensors"]
                .iter()
                .any(|k| sample[k].as_u64() < initial[k].as_u64());
        if !missing {
            return None;
        }
    }
    Some("DGX temperature sensor disappeared")
}
pub(super) struct Guard {
    child: Arc<Mutex<Option<Child>>>,
    trip: Arc<Mutex<Option<&'static str>>>,
    stop: mpsc::Sender<()>,
    thread: Option<thread::JoinHandle<()>>,
}
fn unload(child: &Mutex<Option<Child>>) {
    if let Some(mut p) = child.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = p.kill();
        let _ = p.wait();
    }
}
impl Guard {
    pub fn new(reserve: u64) -> Result<Self> {
        let initial = resources()?;
        if let Some(why) = reason(&initial, reserve, true) {
            anyhow::bail!(why);
        }
        let child = Arc::new(Mutex::new(None));
        let trip = Arc::new(Mutex::new(None));
        let (stop, rx) = mpsc::channel();
        let (model, alarm) = (child.clone(), trip.clone());
        let thread = thread::Builder::new()
            .name("model-guard".into())
            .spawn(move || {
                while matches!(
                    rx.recv_timeout(Duration::from_secs(3)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    let why = if crate::stopping() {
                        Some("Model session interrupted")
                    } else {
                        running_alarm(&initial)
                    };
                    if why.is_some() {
                        *alarm.lock().unwrap_or_else(|e| e.into_inner()) = why;
                        unload(&model);
                        break;
                    }
                }
            })?;
        Ok(Self {
            child,
            trip,
            stop,
            thread: Some(thread),
        })
    }
    pub fn attach(&self, p: Child) -> Result<()> {
        *self.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        self.check()
    }
    pub fn check(&self) -> Result<()> {
        ensure!(!crate::stopping(), "Model session interrupted");
        if let Some(why) = *self.trip.lock().unwrap_or_else(|e| e.into_inner()) {
            anyhow::bail!(why);
        }
        if let Some(p) = self
            .child
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            ensure!(p.try_wait()?.is_none(), "Managed llama-server stopped");
        }
        Ok(())
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        unload(&self.child);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[test]
fn admission_reserves_memory_and_cooling_margin() {
    let mut s = json!({"supported":true,"memory_available_bytes":100,"memory_floor_bytes":10,"gpu_temperature_c":75});
    assert!(reason(&s, 0, true).is_some());
    assert!(reason(&s, 0, false).is_none());
    s["gpu_temperature_c"] = json!(74);
    assert!(reason(&s, 90, true).is_some());
    assert!(reason(&s, 89, true).is_none());
}
