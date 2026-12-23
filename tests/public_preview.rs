#![cfg(target_os = "linux")]
// A prebuilt host needs only the gateway for public quotes. Deliberately fail
// collection offline so we can verify recovery without contacting a market.
use anyhow::{Result, ensure};
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn developer_preview_does_not_require_a_wizard_or_cloud_credentials() -> Result<()> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .unwrap();
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let bin = root.join(".local/bin");
    fs::create_dir_all(&bin)?;
    for tool in ["openclaw", "aws", "cargo", "rustc", "sudo", "openshell"] {
        let file = bin.join(tool);
        fs::write(
            &file,
            r#"#!/bin/sh
case "$(basename "$0") $1" in
  'openshell --version') echo test ;;
  'openshell status') echo '{"status":"connected"}' ;;
  'openshell sandbox') echo "$2" >> "$HOME/attempts"; exit 1 ;;
  *) echo "$0" >> "$HOME/unexpected"; exit 1 ;;
esac
"#,
        )?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700))?;
    }
    for file in ["install.sh", "edgeforager", "Cargo.toml", "Cargo.lock"] {
        fs::copy(file, root.join(file))?;
    }
    for path in ["rust", "src/assets", "config/replay", "target/release"] {
        fs::create_dir_all(root.join(path))?;
    }
    for name in ["sources.json", "models.json"] {
        let path = format!("config/{name}");
        fs::copy(&path, root.join(&path))?;
    }
    fs::copy(
        env!("CARGO_BIN_EXE_edgeforager"),
        root.join("target/release/edgeforager"),
    )?;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let url = format!("http://127.0.0.1:{port}");
    let start = |args: &[&str]| {
        Command::new(root.join("install.sh"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root)
            .current_dir(root)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    assert!(start(&["--check", "--preview"])?.wait()?.success());
    assert!(start(&["--check", "--developer"])?.wait()?.success());
    for incompatible in ["--ergo", "--bedrock", "--replay"] {
        assert_eq!(
            start(&["--developer", incompatible])?.wait()?.code(),
            Some(2)
        );
    }
    for incompatible in ["--ergo", "--bedrock", "--replay", "--developer"] {
        assert_eq!(start(&["--gpu", incompatible])?.wait()?.code(), Some(2));
    }
    assert!(!start(&["--check", "--gpu=--verify"])?.wait()?.success());
    assert!(!root.join(".edgeforager").exists());
    assert!(!root.join("attempts").exists());
    assert!(!start(&["--preview=0"])?.wait()?.success());
    let _server = Server(start(&[&format!("--preview={port}")])?);
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()?;
    let wait_failed = || -> Result<Value> {
        let start = Instant::now();
        loop {
            if let Ok(response) = client.get(format!("{url}/mo.json")).send() {
                let activity = response.json::<Value>()?;
                if activity["preview"] == "failed" {
                    return Ok(activity);
                }
            }
            ensure!(
                start.elapsed() < Duration::from_secs(5),
                "Preview did not report collection failure"
            );
            std::thread::sleep(Duration::from_millis(40));
        }
    };
    assert_eq!(wait_failed()?["research"]["configured"], false);
    let html = client.get(&url).send()?.text()?;
    let token = html
        .split_once("name=\"session\" content=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let refresh = |key: &str, body: Value| {
        client
            .post(format!("{url}/api/refresh-quotes"))
            .header("Origin", &url)
            .header("X-EdgeForager", key)
            .json(&body)
            .send()
    };
    assert_eq!(refresh("wrong", json!({}))?.status(), 400);
    assert_eq!(
        refresh(token, json!({"model":"bedrock-ergo"}))?.status(),
        400
    );
    assert_eq!(refresh(token, json!({}))?.status(), 200);
    wait_failed()?;
    assert_eq!(
        fs::read_to_string(root.join("attempts"))?,
        "create\ncreate\n"
    );
    for path in [
        "unexpected",
        ".edgeforager/profile.json",
        ".local/bin/edgeforager",
        ".edgeforager/state/audit/broker_meta.jsonl",
    ] {
        assert!(!root.join(path).exists(), "Unexpected file {path}");
    }
    // A stale build must fail preflight when Cargo is unavailable.
    fs::File::open(root.join("target/release/edgeforager"))?
        .set_modified(std::time::SystemTime::UNIX_EPOCH)?;
    assert!(!start(&["--check", "--preview"])?.wait()?.success());
    Ok(())
}

#[test]
fn gpu_check_is_local_and_read_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let server = root.join("llama-server");
    let weights = root.join("my model.gguf");
    let data = root.join("trial");
    fs::write(&weights, b"GGUF")?;
    fs::write(
        &server,
        r#"#!/bin/sh
test "$*" = "--list-devices" || exit 2
echo "Available devices:"
echo "  $DEVICE: test"
"#,
    )?;
    fs::set_permissions(&server, fs::Permissions::from_mode(0o700))?;
    let check = |device: &str, model: &str| {
        Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root)
            .env("EDGEFORAGER_HOME", &data)
            .env("EDGEFORAGER_ROOT", std::env::current_dir()?)
            .env("EDGEFORAGER_LLAMA_SERVER", &server)
            .env("DEVICE", device)
            .args(["models", "gpu", "--", model])
            .output()
    };
    let path = weights.to_str().unwrap();
    let cpu = check("CPU", path)?;
    assert!(!cpu.status.success());
    assert!(String::from_utf8(cpu.stderr)?.contains("no GPU"));
    assert!(!check("CUDA0", "bedrock-ergo")?.status.success());
    let gpu = check("CUDA0", path)?;
    let diagnostics = String::from_utf8(gpu.stderr)?;
    assert!(diagnostics.contains("CUDA0: test"));
    // The device is simulated but the host's resource limits still apply on small CI runners.
    if gpu.status.success() {
        assert_eq!(gpu.stdout, b"local-gguf\n");
    } else {
        assert!(
            diagnostics.contains("Not enough available memory")
                || diagnostics.contains("Temperature reached the application limit")
                || diagnostics.contains("DGX Spark GPU temperature unavailable"),
            "{diagnostics}"
        );
    }
    assert!(!data.exists());
    assert_eq!(fs::read(&weights)?, b"GGUF");
    fs::create_dir(&data)?;
    let profile = data.join("profile.json");
    let saved = br#"{"active_chat_model":"bedrock-ergo"}"#;
    fs::write(&profile, saved)?;
    assert!(!check("CUDA0", path)?.status.success());
    assert_eq!(fs::read(profile)?, saved);
    assert!(!data.join("gpu-model.json").exists());
    Ok(())
}
