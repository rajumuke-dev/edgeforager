//! Per-user loopback dashboard. The browser has read-only access. The CLI
//! controls the process through a private session file, never a PID or HTTP POST.
use super::{autostart, watch};
use crate::{digest, home, read_json, save_json};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use tiny_http::{Header, Method, Response, Server};

#[derive(clap::Subcommand)]
pub(super) enum Action {
    /// Run the guided setup wizard (same as live --setup)
    Setup {
        /// Skip the prediction-market watch on first setup
        #[arg(long)]
        no_starter: bool,
        /// Public ticker to verify with, e.g. NVDA, GC=F or BTC-USD
        #[arg(long)]
        symbol: Option<String>,
    },
    /// Start the dashboard using the saved setup
    Start,
    /// Print the running dashboard's private link
    Status,
    /// Manage the desktop prediction-market mandate
    #[command(subcommand)]
    Starter(watch::Change),
    /// Stop the background dashboard and quote refresh
    Stop,
    /// Manage automatic dashboard startup at desktop sign-in
    Autostart {
        #[arg(value_enum, default_value = "status")]
        setting: autostart::Setting,
    },
    #[command(hide = true)]
    Serve,
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Session {
    port: u16,
    key: String,
    // Existing profiles already store the port and key. Stop keeps both.
    #[serde(default)]
    stopped: bool,
}

fn dashboard_lock(profile: &Path) -> Result<fs::File> {
    Ok(fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(profile.join("live-dashboard.lock"))?)
}

fn saved_session(profile: &Path) -> Result<Option<Session>> {
    let path = profile.join("live-session.json");
    if !path.try_exists()? {
        return Ok(None);
    }
    let saved: Session = serde_json::from_value(read_json(path)?)?;
    ensure!(
        saved.port != 0
            && saved.key.len() == 32
            && saved.key.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid saved dashboard link in live-session.json"
    );
    Ok(Some(saved))
}

// Verify the expected listener without sending its private link to a reused port.
fn running(profile: &Path) -> Option<String> {
    let Session { port, key, stopped } = saved_session(profile).ok()??;
    if stopped {
        return None;
    }
    let timeout = Duration::from_millis(500);
    let mut stream =
        TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    write!(
        stream,
        "GET /health HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut response = String::new();
    stream.take(4096).read_to_string(&mut response).ok()?;
    response
        .ends_with(&digest(&key))
        .then(|| format!("http://127.0.0.1:{port}/{key}/"))
}

pub(super) fn read_report(profile: &Path) -> Result<Value> {
    let report = read_json(profile.join("live.json")).context("Run setup first.")?;
    let quote = &report["quote"];
    ensure!(
        ["analysis", "symbol", "model"]
            .iter()
            .all(|key| report[key].as_str().is_some_and(|s| !s.trim().is_empty()))
            && quote["symbol"] == report["symbol"]
            && ["price", "previous_close", "change_pct"]
                .iter()
                .all(|key| quote[key].is_number()),
        "Invalid live report. Run setup again."
    );
    Ok(report)
}

pub(super) fn save_and_start(profile: &Path, report: &Value) -> Result<String> {
    let path = profile.join("live.json");
    // On reconfiguration, first verify that the existing bookmark can be
    // served. The running dashboard reads the new report on the next request.
    if read_report(profile).is_ok() {
        let url = start(profile).context("Could not apply setup. Previous settings kept.")?;
        save_json(path, report)?;
        return Ok(url);
    }
    save_json(path, report)?;
    start(profile)
}

fn start(profile: &Path) -> Result<String> {
    if let Some(url) = running(profile) {
        return Ok(url);
    }
    let saved = saved_session(profile)?;
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation},
            System::Console::{
                GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
            },
        };
        // A detached Windows process can inherit extra copies of the caller's
        // pipes even with null stdio. The caller then waits forever for EOF.
        for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: only clear inheritance on our own standard handles.
            // Missing handles have no flag to clear. We never close them.
            unsafe {
                SetHandleInformation(GetStdHandle(stream), HANDLE_FLAG_INHERIT, 0);
            }
        }
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .args(["live", "serve"])
        .current_dir(profile)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    for _ in 0..100 {
        thread::sleep(Duration::from_millis(50));
        if let Some(url) = running(profile) {
            return Ok(url);
        }
        if child.try_wait()?.is_some() {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    if let Some(saved) = saved {
        anyhow::bail!(
            "Could not start the dashboard on its saved port {}. Check whether another application is using it, then retry live start. Your bookmark is unchanged.",
            saved.port
        );
    }
    anyhow::bail!(
        "The dashboard did not start. Check your local network permissions and retry live start."
    )
}

pub(super) fn run(action: Action) -> Result<()> {
    match action {
        Action::Setup { .. } => unreachable!("handled by Live::run"),
        Action::Starter(change) => return watch::change(&home(), change),
        Action::Serve => return serve(&std::env::current_dir()?),
        Action::Autostart { setting } => {
            println!("Start at sign-in · {}", autostart::configure(setting)?)
        }
        Action::Start => {
            let profile = home();
            read_report(&profile)?;
            println!("{}", start(&profile)?);
        }
        Action::Status => println!(
            "{}",
            running(&home()).context("Dashboard is stopped. Use live start.")?
        ),
        Action::Stop => {
            let profile = home();
            if let Some(mut saved) = saved_session(&profile)? {
                saved.stopped = true;
                save_json(
                    profile.join("live-session.json"),
                    &serde_json::to_value(saved)?,
                )?;
                // Don't return until an immediate restart can bind the same port.
                let lock = dashboard_lock(&profile)?;
                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                while lock.try_lock().is_err() {
                    ensure!(
                        std::time::Instant::now() < deadline,
                        "Dashboard is still stopping."
                    );
                    thread::sleep(Duration::from_millis(30));
                }
            }
            println!("Dashboard stopped.");
        }
    }
    Ok(())
}

fn serve(profile: &Path) -> Result<()> {
    // Sign-in launches the server directly. Keep launchd's process alive and
    // reuse a dashboard that was already started manually for this profile.
    #[cfg(windows)]
    unsafe {
        // SAFETY: the server runs without a console and uses no terminal I/O.
        windows_sys::Win32::System::Console::FreeConsole();
    }
    read_report(profile)?;
    if running(profile).is_some() {
        return Ok(());
    }
    // Serialize first launch and keep the lock until the listener is dropped.
    let lock = dashboard_lock(profile)?;
    lock.try_lock().context("Dashboard already starting")?;
    let file = profile.join("live-session.json");
    let saved = saved_session(profile)?;
    // Only the first launch asks the OS for a free port. Never silently
    // replace a bookmark when another program is using the saved port.
    let requested = saved.as_ref().map_or(0, |s| s.port);
    let server = Server::http(("127.0.0.1", requested)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let port = server.server_addr().to_ip().unwrap().port();
    let own = Session {
        port,
        key: saved
            .map(|s| s.key)
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string()),
        stopped: false,
    };
    let path = format!("/{}/", own.key);
    let proof = digest(&own.key);
    let latest = Arc::new(Mutex::new(Value::Null));
    let updates = latest.clone();
    let saved = profile.to_owned();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(300));
            if let Ok(data) = read_report(&saved)
                && let Some(symbol) = data["symbol"].as_str()
                && let Ok(quote) = super::quote(symbol)
            {
                *updates.lock().unwrap() = quote;
            }
        }
    });
    save_json(file, &serde_json::to_value(&own)?)?;
    let moves = watch::start(profile);
    while saved_session(profile)?.as_ref() == Some(&own) {
        let Some(request) = server.recv_timeout(Duration::from_millis(500))? else {
            continue;
        };
        let valid = request.method() == &Method::Get
            && request
                .headers()
                .iter()
                .any(|h| h.field.equiv("Host") && h.value.as_str() == format!("127.0.0.1:{port}"));
        let response = if valid && request.url() == "/health" {
            Response::from_string(proof.clone())
        } else if valid && request.url() == path {
            match read_report(profile) {
                Ok(report) => Response::from_string(page(
                    &report,
                    &latest.lock().unwrap(),
                    watch::section(profile, &moves.lock().unwrap()),
                ))
                .with_header(
                    Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap(),
                ),
                Err(_) => Response::from_string("Dashboard data unavailable. Run setup again.")
                    .with_status_code(503),
            }
        } else {
            Response::from_string("Not found").with_status_code(404)
        };
        let _ = request.respond(response
            .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
            .with_header(Header::from_bytes("Referrer-Policy", "no-referrer").unwrap())
            .with_header(Header::from_bytes("Content-Security-Policy",
                "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'").unwrap()));
    }
    Ok(())
}

fn page(report: &Value, latest: &Value, movements: String) -> String {
    let initial = &report["quote"];
    let quote = if latest["symbol"] == initial["symbol"]
        && latest["retrieved_unix"].as_i64() > initial["retrieved_unix"].as_i64()
    {
        latest
    } else {
        initial
    };
    let escape = |v: &Value| {
        v.as_str()
            .unwrap_or("—")
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let time = |v: &Value| {
        v.as_i64()
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map(|dt| dt.format("%d %b %Y · %H:%M UTC").to_string())
            .unwrap_or_default()
    };
    let change = quote["change_pct"].as_f64().unwrap_or_default();
    format!(
        include_str!("../web/live.html"),
        movements = movements,
        logo = include_str!("../../src/assets/favicon.svg"),
        symbol = escape(&report["symbol"]),
        model = escape(&report["model"]),
        price = quote["price"],
        previous = quote["previous_close"],
        direction = if change < 0.0 { "down" } else { "up" },
        change = change,
        observed = time(&quote["observed_unix"]),
        retrieved = time(&quote["retrieved_unix"]),
        analyzed = time(&initial["retrieved_unix"]),
        original = initial["price"],
        analysis = escape(&report["analysis"])
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn failed_reconfiguration_preserves_the_previous_report() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = dir.path();
        let original = json!({
            "model":"local/first", "symbol":"CRWV", "analysis":"first result",
            "quote":{"symbol":"CRWV", "price":52.015, "previous_close":54.86, "change_pct":-5.19}
        });
        save_json(profile.join("live.json"), &original)?;
        // Reject a damaged bookmark before launching any child process.
        save_json(profile.join("live-session.json"), &json!({}))?;
        let mut replacement = original.clone();
        replacement["model"] = json!("local/second");
        assert!(save_and_start(profile, &replacement).is_err());
        assert_eq!(read_report(profile)?, original);
        Ok(())
    }
}
