#![cfg(target_os = "linux")]

//! Exercise dashboard controls with real watcher processes, no model or network.
use anyhow::Result;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[track_caller]
fn wait_for(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(6);
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "Timed out waiting for worker state"
        );
        thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn research_lifecycle() -> Result<()> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .unwrap();
    let dir = tempfile::tempdir()?;
    let home = dir.path().join(".edgeforager");
    fs::create_dir(&home)?;
    let cli = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_edgeforager"));
        command
            .env_remove("EDGEFORAGER_HOME")
            .env("HOME", dir.path())
            .env("TZ", "UTC")
            .env("PATH", dir.path());
        command
    };
    // Stub the user timer and collector. Block a collection until released so
    // Stop and Restart can also be checked while a worker is unwinding.
    let timeout = dir.path().join("timeout");
    fs::write(
        &timeout,
        r#"#!/bin/sh
case "$*" in
  "2 nvidia-smi "*) echo "Test GPU, 40"; exit 0 ;;
  "2 systemctl --user is-active --quiet edgeforager-scan.timer") test -f "$HOME/timer"; exit $? ;;
  "3 systemctl --user --no-block start edgeforager-scan.service")
    test -f "$HOME/fail" && exit 1
    echo scan >> "$HOME/starts"; exit 0 ;;
  *"openshell sandbox create"*)
    echo attempt >> "$HOME/attempts"
    while test -f "$HOME/hold"; do /bin/sleep 0.05; done ;;
esac
exit 1
"#,
    )?;
    fs::set_permissions(timeout, fs::Permissions::from_mode(0o700))?;
    fs::write(
        home.join("models.local.json"),
        json!({"test":{
            "role":"chat","backend":"external-openai","display_name":"Offline","alias":"test",
            "base_url":"http://127.0.0.1:1","context_window":32768
        }})
        .to_string(),
    )?;
    assert!(
        cli()
            .args([
                "setup",
                "--non-interactive",
                "--model",
                "test",
                "--markets",
                "stocks",
                "--interval",
                "60"
            ])
            .output()?
            .status
            .success()
    );
    let profile = fs::read(home.join("profile.json"))?;
    let collection = fs::read(home.join("collection.json"))?;
    let card = home.join("state/cards/old.json");
    fs::write(&card, "{}")?;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let url = format!("http://127.0.0.1:{port}");
    let _server = Process(
        cli()
            .args(["dashboard", "--port", &port.to_string()])
            .stdout(Stdio::null())
            .spawn()?,
    );
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()?;
    wait_for(|| client.get(&url).send().is_ok());
    let html = client.get(&url).send()?.text()?;
    let token = html
        .split_once("name=\"session\" content=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let post = |action: &str, previous: &str, secret: &str| {
        client
            .post(format!("{url}/api/research"))
            .header("Origin", &url)
            .header("X-EdgeForager", secret)
            .json(&json!({"action":action,"previous":previous}))
            .send()
    };
    let change = |action, previous| -> Result<Value> {
        let response = post(action, previous, token)?;
        let status = response.status();
        let body = response.json::<Value>()?;
        anyhow::ensure!(status.is_success(), "{action} failed ({status}): {body}");
        Ok(body)
    };
    let status = || {
        client
            .get(format!("{url}/mo.json"))
            .send()
            .unwrap()
            .json::<Value>()
            .unwrap()["research"]
            .clone()
    };
    let hours = |previous: &Value, window: &Value| {
        client
            .post(format!("{url}/api/research"))
            .header("Origin", &url)
            .header("X-EdgeForager", token)
            .json(&json!({"action":"hours", "previous":previous, "window":window}))
            .send()
    };
    // Leave several hours on both sides of the test, including across midnight.
    let now = chrono::Utc::now();
    let time = |offset| {
        (now + chrono::Duration::hours(offset))
            .format("%H:%M")
            .to_string()
    };
    let closed = json!({"start":time(6),"end":time(-6)});
    let open = json!({"start":time(-6),"end":time(6)});
    let off = Value::Null;
    assert_eq!(status()["hours"]["window"], off);
    assert_eq!(status()["hours"]["open"], true);
    assert_eq!(
        hours(&off, &json!({"start":"08:00","end":"08:00"}))?.status(),
        400
    );
    hours(&off, &closed)?.error_for_status()?;
    assert_eq!(hours(&off, &open)?.status(), 400);
    assert_eq!(status()["hours"]["open"], false);
    for args in [
        &["config", "hours", "--start", "08:00"][..],
        &["config", "hours", "--end", "20:00"],
        &[
            "config", "hours", "--start", "08:00", "--end", "20:00", "--off",
        ],
    ] {
        assert!(!cli().args(args).output()?.status.success());
    }
    assert_eq!(status()["hours"]["window"], closed);
    for args in [
        &["watch", "--until-idle"][..],
        &["watch", "--cycles", "1"],
        &["swarm", "--once"],
        &["metal-reference"],
    ] {
        let result = cli().args(args).output()?;
        assert!(result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("Outside working hours"));
    }
    for args in [&["run", "--live"][..], &["research", "--question", "test"]] {
        let result = cli().args(args).output()?;
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("Outside working hours"));
    }
    let hold = dir.path().join("hold");
    let attempts = || {
        fs::read_to_string(dir.path().join("attempts"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    assert_eq!(post("pause", "enabled", "")?.status(), 400);
    assert_eq!(post("unknown", "enabled", token)?.status(), 400);
    assert_eq!(status()["mode"], "enabled");
    fs::write(&hold, "")?;
    // Exercise the real watcher even on runners below the local model's
    // memory floor. The mock collector always fails before any inference.
    // The synthetic region has no provider and PATH contains no AWS CLI.
    let resources: Value = serde_json::from_slice(&cli().arg("resources").output()?.stdout)?;
    let local = resources["safe_to_start"] == true;
    let _watcher = if local {
        assert_eq!(change("start", "enabled")?["research"]["watching"], true);
        None
    } else {
        assert!(
            cli()
                .args(["models", "use", "bedrock-oss-20b"])
                .output()?
                .status
                .success()
        );
        Some(Process(
            cli()
                .args(["watch", "--bedrock-region", "zz-offline-1"])
                .stdout(Stdio::null())
                .spawn()?,
        ))
    };
    wait_for(|| status()["watching"] == true);
    assert_eq!(attempts(), 0);
    hours(&closed, &open)?.error_for_status()?;
    wait_for(|| attempts() == 1);
    let activity = || client.get(format!("{url}/mo.json")).send()?.json::<Value>();
    assert_eq!(activity()?["collecting"], true);
    assert_eq!(activity()?["scans"], 0);
    let validation = fs::File::create(home.join("state/validation.lock"))?;
    validation.lock()?;
    assert_eq!(status()["validating"], true);
    drop(validation);
    assert_eq!(status()["validating"], false);
    assert_eq!(post("start", "enabled", token)?.status(), 400);
    assert_eq!(change("pause", "enabled")?["research"]["mode"], "paused");
    assert_eq!(post("stop", "enabled", token)?.status(), 400);
    fs::remove_file(&hold)?;
    wait_for(|| home.join("state/audit/watch_soak.json").exists());
    assert_eq!(status()["watching"], true);
    assert_eq!(activity()?["collecting"], false);
    for args in [&["watch", "--cycles", "1"][..], &["swarm", "--once"]] {
        assert!(cli().args(args).output()?.status.success());
    }
    assert!(!home.join("state/audit/auto_swarm.json").exists());
    assert!(!cli().args(["run", "--live"]).output()?.status.success());
    assert_eq!(attempts(), 1);
    fs::write(&hold, "")?;
    change("resume", "paused")?;
    wait_for(|| attempts() == 2);
    // Close while a real collection is blocked. The watcher must unwind,
    // release its work and start a new cycle when the window opens again.
    hours(&open, &closed)?.error_for_status()?;
    fs::remove_file(&hold)?;
    wait_for(|| {
        fs::read_to_string(home.join("state/audit/watch_soak.json"))
            .is_ok_and(|s| s.contains("stopped_utc"))
    });
    assert_eq!(status()["watching"], true);
    assert_eq!(status()["mode"], "enabled");
    assert_eq!(attempts(), 2);
    fs::write(&hold, "")?;
    change("pause", "enabled")?;
    assert!(
        cli()
            .args(["config", "hours", "--off"])
            .output()?
            .status
            .success()
    );
    assert_eq!(status()["hours"]["window"], off);
    assert_eq!(status()["mode"], "paused");
    change("resume", "paused")?;
    wait_for(|| attempts() == 3);
    assert_eq!(change("stop", "enabled")?["research"]["mode"], "stopped");
    assert_eq!(post("restart", "stopped", token)?.status(), 400);
    fs::remove_file(&hold)?;
    wait_for(|| status()["workers"] == false);
    assert_eq!(status()["mode"], "stopped");
    if local {
        change("restart", "stopped")?;
        wait_for(|| attempts() == 4);
        change("stop", "enabled")?;
        wait_for(|| status()["workers"] == false);
    } else {
        assert!(
            cli()
                .args(["models", "use", "test"])
                .output()?
                .status
                .success()
        );
    }
    fs::write(dir.path().join("timer"), "")?;
    assert_eq!(status()["scheduled"], true);
    fs::write(dir.path().join("fail"), "")?;
    assert_eq!(post("restart", "stopped", token)?.status(), 400);
    assert_eq!(status()["mode"], "stopped");
    fs::remove_file(dir.path().join("fail"))?;
    change("restart", "stopped")?;
    assert_eq!(fs::read_to_string(dir.path().join("starts"))?, "scan\n");
    assert_eq!(attempts(), if local { 4 } else { 3 });
    assert_eq!(fs::read(home.join("profile.json"))?, profile);
    assert_eq!(fs::read(home.join("collection.json"))?, collection);
    assert_eq!(fs::read_to_string(card)?, "{}");
    // An out-of-hours restart may re-enable the timer, but cannot force a scan.
    change("stop", "enabled")?;
    assert!(
        cli()
            .args(["config", "hours", "--start", &time(6), "--end", &time(-6)])
            .output()?
            .status
            .success()
    );
    assert_eq!(status()["mode"], "stopped");
    assert_eq!(
        change("restart", "stopped")?["research"]["hours"]["open"],
        false
    );
    assert_eq!(fs::read_to_string(dir.path().join("starts"))?, "scan\n");
    assert!(
        cli()
            .args(["config", "hours", "--off"])
            .output()?
            .status
            .success()
    );
    // A hosted profile can lift the hold without authorizing a paid call.
    change("stop", "enabled")?;
    assert!(
        cli()
            .args(["models", "use", "bedrock-oss-20b"])
            .output()?
            .status
            .success()
    );
    assert_eq!(change("restart", "stopped")?["research"]["mode"], "enabled");
    assert_eq!(fs::read_to_string(dir.path().join("starts"))?, "scan\n");
    Ok(())
}
