#![cfg(target_os = "linux")]

//! Exercise real notification commands with an isolated owner and a local
//! OpenClaw stub. No real profile, bot or network is available to this test.
use anyhow::Result;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn independent_health_and_daily_sends_are_idempotent() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let home = dir.join(".edgeforager");
    let audit = home.join("state/audit");
    fs::create_dir_all(&audit)?;
    fs::create_dir(dir.join(".openclaw"))?;
    fs::write(
        dir.join(".openclaw/openclaw.json"),
        json!({"commands":{"ownerAllowFrom":["1234567"]},
        "channels":{"telegram":{"dmPolicy":"allowlist","allowFrom":["1234567"]}}})
        .to_string(),
    )?;
    let mut profile = json!({"notifications":{"mode":"openclaw-channel","channel":"telegram","target":"1234567",
        "account":"default","scheduled_only":false,"min_score":70},"research_mandate":"private question"});
    let save = |v: &Value| fs::write(home.join("profile.json"), v.to_string());
    save(&profile)?;
    let stub = dir.join("openclaw");
    fs::write(
        &stub,
        r#"#!/bin/sh
[ "$1 $2" = "message send" ] || exit 2
printf '%s\n' "$*" >> "$HOME/outbox"
printf '%s\n' '{"channel":"telegram","action":"send","messageId":1}'
"#,
    )?;
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700))?;
    let run = |kind: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("TZ", "UTC")
            .env("HOME", dir)
            .env("PATH", dir)
            .args(["alerts", kind, "--notify"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    let outbox = dir.join("outbox");
    run("health");
    assert!(!outbox.exists());
    let path = audit.join("health-delivery.json");
    let load = || serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
    let mut v = load();
    let revision = v["checks"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    v["checks"][&revision]["last_ok"] = json!(1);
    fs::write(&path, v.to_string())?;
    run("health");
    run("health");
    let mut v = load();
    assert_eq!(v["last_delivery"]["status"], "sent");
    v["checks"][&revision]["opened"] = json!(1);
    fs::write(&path, v.to_string())?;
    fs::create_dir(audit.join("runs"))?;
    use sha2::{Digest, Sha256};
    let file = audit
        .join("runs")
        .join(format!("{}.json", hex::encode(Sha256::digest("default"))));
    fs::write(
        file,
        json!({"revision":revision,"status":"Completed","time":chrono::Utc::now().to_rfc3339()})
            .to_string(),
    )?;
    run("health");
    run("health");
    fs::write(home.join("state/research-mode.json"), r#""paused""#)?;
    run("health");
    run("daily");
    assert!(!audit.join("daily-delivery.json").exists());
    fs::write(home.join("state/research-mode.json"), r#""enabled""#)?;
    let hours = home.join("state/research-hours.json");
    let now = chrono::Utc::now();
    let later = |h| {
        (now + chrono::Duration::hours(h))
            .format("%H:%M")
            .to_string()
    };
    fs::write(&hours, json!({"start":later(3),"end":later(5)}).to_string())?;
    run("health");
    assert_eq!(load(), json!({}));
    run("daily");
    assert!(!audit.join("daily-delivery.json").exists());
    fs::remove_file(hours)?;
    profile["notifications"]["delivery"] = json!("muted");
    save(&profile)?;
    run("daily");
    assert!(!audit.join("daily-delivery.json").exists());
    profile["notifications"]["delivery"] = json!("instant");
    save(&profile)?;
    run("daily");
    run("daily");
    let messages = fs::read_to_string(outbox)?;
    for text in ["Attention", "Recovered", "Daily findings"] {
        assert_eq!(messages.matches(text).count(), 1, "{messages}");
    }
    assert!(!messages.contains("private question"));
    assert!(!home.join("state/alerts.sqlite3").exists());
    assert_eq!(
        fs::read_to_string(home.join("profile.json"))?,
        profile.to_string()
    );
    Ok(())
}
