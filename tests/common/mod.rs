#![cfg(target_os = "linux")]
#![allow(dead_code)]

//! Shared test harness utilities for Linux integration tests.
//! Keeps process cleanup, crypto initialization, stub executables, and local
//! dashboard HTTP helpers consistent and readable across test suites.

use anyhow::Result;
use reqwest::blocking::{Client, Response};
use serde_json::Value;
use std::{
    fs,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Once,
    thread,
    time::{Duration, Instant},
};

/// Installs the process-wide rustls crypto provider once across all tests in a binary.
pub fn init_crypto() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

/// Ensures a spawned child process is terminated and reaped when dropped.
pub struct ChildGuard(pub Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Polls `ready` until it returns `true` or `timeout` elapses.
#[track_caller]
pub fn wait_until(timeout: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "Timed out after {timeout:?} waiting for condition"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

/// Writes an executable shell script (`0o700`) at `path`.
pub fn write_executable(path: &Path, script: &str) -> Result<()> {
    fs::write(path, script)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// Extracts the CSRF session token embedded in the dashboard HTML `<meta name="session">`.
pub fn extract_session_token(html: &str) -> String {
    html.split_once("name=\"session\" content=\"")
        .expect("missing session meta tag in dashboard HTML")
        .1
        .split('"')
        .next()
        .expect("unterminated session meta tag")
        .to_owned()
}

/// Returns an available loopback TCP port on `127.0.0.1`.
pub fn free_port() -> Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// Handle to a running local dashboard server with pre-configured HTTP client and CSRF token.
pub struct DashboardHarness {
    pub url: String,
    pub token: String,
    pub html: String,
    pub client: Client,
    _server: ChildGuard,
}

impl DashboardHarness {
    /// Spawns `edgeforager dashboard` against `home` with isolated environment variables.
    pub fn spawn(home: &Path, path_env: &Path) -> Result<Self> {
        init_crypto();
        let port = free_port()?;
        let url = format!("http://127.0.0.1:{port}");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_edgeforager"));
        cmd.env("HOME", home)
            .env("EDGEFORAGER_HOME", home)
            .env("TZ", "UTC")
            .env("PATH", path_env)
            .args(["dashboard", "--port", &port.to_string()])
            .stdout(Stdio::null());
        Self::from_command(cmd, url)
    }

    /// Spawns a dashboard using a custom `Command` (e.g. when `EDGEFORAGER_HOME` is unset).
    pub fn from_command(mut cmd: Command, url: String) -> Result<Self> {
        init_crypto();
        let server = ChildGuard(cmd.spawn()?);
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()?;
        let start = Instant::now();
        let html = loop {
            match client.get(&url).send() {
                Ok(r) => break r.error_for_status()?.text()?,
                Err(_) if start.elapsed() < Duration::from_secs(5) => {
                    thread::sleep(Duration::from_millis(30));
                }
                Err(e) => return Err(e.into()),
            }
        };
        let token = extract_session_token(&html);
        Ok(Self {
            url,
            token,
            html,
            client,
            _server: server,
        })
    }

    pub fn get_json(&self, path: &str) -> Result<Value> {
        Ok(self
            .client
            .get(format!("{}{path}", self.url))
            .send()?
            .error_for_status()?
            .json()?)
    }

    pub fn get_raw(&self, path: &str) -> reqwest::Result<Response> {
        self.client.get(format!("{}{path}", self.url)).send()
    }

    pub fn post_json(&self, path: &str, body: &Value) -> reqwest::Result<Response> {
        self.post_with_headers(path, &self.url, &self.token, body)
    }

    pub fn post_with_headers(
        &self,
        path: &str,
        origin: &str,
        token: &str,
        body: &Value,
    ) -> reqwest::Result<Response> {
        self.client
            .post(format!("{}{path}", self.url))
            .header("Origin", origin)
            .header("X-EdgeForager", token)
            .json(body)
            .send()
    }
}

/// Builds an isolated `edgeforager` CLI command pointed at `home`.
pub fn cli_command(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_edgeforager"));
    cmd.env("HOME", home)
        .env("EDGEFORAGER_HOME", home)
        .env("TZ", "UTC")
        .env("PATH", "");
    cmd
}

/// Helper for tests that need a fake `openclaw` sender writing to `$HOME/outbox`.
pub fn install_openclaw_stub(bin_dir: &Path) -> Result<PathBuf> {
    let path = bin_dir.join("openclaw");
    write_executable(
        &path,
        r#"#!/bin/sh
[ "$1 $2" = "message send" ] || exit 2
printf '%s\n' "$*" >> "$HOME/outbox"
printf '%s\n' '{"channel":"telegram","action":"send","messageId":1}'
"#,
    )?;
    Ok(path)
}
