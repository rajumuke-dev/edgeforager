#![cfg(target_os = "linux")]

//! Exercise health and daily notification commands with an isolated owner and
//! a local OpenClaw stub. No real profile, bot or network is reachable.

mod common;

use anyhow::Result;
use common::install_openclaw_stub;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, process::Command};

struct MonitorEnv {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
    audit: PathBuf,
    outbox: PathBuf,
    profile: Value,
}

impl MonitorEnv {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().to_path_buf();
        let home = dir.join(".edgeforager");
        let audit = home.join("state/audit");
        fs::create_dir_all(&audit)?;
        fs::create_dir(dir.join(".openclaw"))?;
        fs::write(
            dir.join(".openclaw/openclaw.json"),
            json!({
                "commands": {"ownerAllowFrom": ["1234567"]},
                "channels": {"telegram": {"dmPolicy": "allowlist", "allowFrom": ["1234567"]}}
            })
            .to_string(),
        )?;
        install_openclaw_stub(&dir)?;
        let profile = json!({
            "notifications": {
                "mode": "openclaw-channel",
                "channel": "telegram",
                "target": "1234567",
                "account": "default",
                "scheduled_only": false,
                "min_score": 70
            },
            "research_mandate": "private question"
        });
        let env = Self {
            _tmp: tmp,
            outbox: dir.join("outbox"),
            dir,
            home,
            audit,
            profile,
        };
        env.save_profile()?;
        Ok(env)
    }

    fn save_profile(&self) -> Result<()> {
        fs::write(self.home.join("profile.json"), self.profile.to_string())?;
        Ok(())
    }

    fn run_alerts(&self, kind: &str) {
        let out = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("TZ", "UTC")
            .env("HOME", &self.dir)
            .env("PATH", &self.dir)
            .args(["alerts", kind, "--notify"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    fn health_state(&self) -> Value {
        serde_json::from_slice(&fs::read(self.audit.join("health-delivery.json")).unwrap()).unwrap()
    }

    fn write_health_state(&self, value: &Value) -> Result<()> {
        fs::write(self.audit.join("health-delivery.json"), value.to_string())?;
        Ok(())
    }
}

#[test]
fn health_alerts_fire_once_on_failure_and_once_on_recovery() -> Result<()> {
    let env = MonitorEnv::new()?;

    // Initial check initializes tracking without sending an alert.
    env.run_alerts("health");
    assert!(!env.outbox.exists());

    let mut state = env.health_state();
    let revision = state["checks"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    state["checks"][&revision]["last_ok"] = json!(1);
    env.write_health_state(&state)?;

    // Repeated health checks while unhealthy send exactly one "Attention" alert.
    env.run_alerts("health");
    env.run_alerts("health");
    let mut state = env.health_state();
    assert_eq!(state["last_delivery"]["status"], "sent");

    // Recording a fresh completed run triggers exactly one "Recovered" alert.
    state["checks"][&revision]["opened"] = json!(1);
    env.write_health_state(&state)?;
    fs::create_dir(env.audit.join("runs"))?;
    let run_file = env
        .audit
        .join("runs")
        .join(format!("{}.json", hex::encode(Sha256::digest("default"))));
    fs::write(
        run_file,
        json!({
            "revision": revision,
            "status": "Completed",
            "time": chrono::Utc::now().to_rfc3339()
        })
        .to_string(),
    )?;
    env.run_alerts("health");
    env.run_alerts("health");

    let messages = fs::read_to_string(&env.outbox)?;
    assert_eq!(messages.matches("Attention").count(), 1, "{messages}");
    assert_eq!(messages.matches("Recovered").count(), 1, "{messages}");
    assert!(!messages.contains("private question"));
    assert!(!env.home.join("state/alerts.sqlite3").exists());
    Ok(())
}

#[test]
fn paused_mode_and_outside_working_hours_suppress_health_and_daily_alerts() -> Result<()> {
    let env = MonitorEnv::new()?;

    // Paused research suppresses both health and daily notifications.
    fs::write(env.home.join("state/research-mode.json"), r#""paused""#)?;
    env.run_alerts("health");
    env.run_alerts("daily");
    assert!(!env.audit.join("daily-delivery.json").exists());
    assert!(!env.outbox.exists());

    // Outside working hours resets health tracking and skips daily delivery.
    fs::write(env.home.join("state/research-mode.json"), r#""enabled""#)?;
    let now = chrono::Utc::now();
    let later = |h| {
        (now + chrono::Duration::hours(h))
            .format("%H:%M")
            .to_string()
    };
    fs::write(
        env.home.join("state/research-hours.json"),
        json!({"start": later(3), "end": later(5)}).to_string(),
    )?;
    env.run_alerts("health");
    assert_eq!(env.health_state(), json!({}));
    env.run_alerts("daily");
    assert!(!env.audit.join("daily-delivery.json").exists());
    assert!(!env.outbox.exists());
    Ok(())
}

#[test]
fn daily_findings_respect_mute_setting_and_are_idempotent() -> Result<()> {
    let mut env = MonitorEnv::new()?;

    env.profile["notifications"]["delivery"] = json!("muted");
    env.save_profile()?;
    env.run_alerts("daily");
    assert!(!env.audit.join("daily-delivery.json").exists());
    assert!(!env.outbox.exists());

    env.profile["notifications"]["delivery"] = json!("instant");
    env.save_profile()?;
    env.run_alerts("daily");
    env.run_alerts("daily");

    let messages = fs::read_to_string(&env.outbox)?;
    assert_eq!(messages.matches("Daily findings").count(), 1, "{messages}");
    assert!(!messages.contains("private question"));
    assert!(!env.home.join("state/alerts.sqlite3").exists());
    assert_eq!(
        fs::read_to_string(env.home.join("profile.json"))?,
        env.profile.to_string()
    );
    Ok(())
}
