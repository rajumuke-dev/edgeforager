//! Per-user loopback dashboard. The browser has read-only access. The CLI
//! controls the process through a private session file, never a PID or HTTP POST.
use super::autostart;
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
    /// Start the dashboard using the saved setup
    Start,
    /// Print the running dashboard's private link
    Status,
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
}

fn session(profile: &Path) -> Result<Session> {
    Ok(serde_json::from_value(read_json(
        profile.join("live-session.json"),
    )?)?)
}

// Verify the expected listener without sending its private link to a reused port.
fn running(profile: &Path) -> Option<String> {
    let Session { port, key } = session(profile).ok()?;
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

pub(super) fn check_setup(profile: &Path) -> Result<()> {
    let report = read_json(profile.join("live.json")).context("Run setup first.")?;
    ensure!(
        report["analysis"].is_string(),
        "Run setup to create a first analysis."
    );
    Ok(())
}

pub(super) fn start() -> Result<String> {
    let profile = home();
    check_setup(&profile)?;
    if let Some(url) = running(&profile) {
        return Ok(url);
    }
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
        .current_dir(&profile)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    for _ in 0..100 {
        thread::sleep(Duration::from_millis(50));
        if let Some(url) = running(&profile) {
            return Ok(url);
        }
        if child.try_wait()?.is_some() {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    anyhow::bail!(
        "The dashboard did not start. Check your local network permissions and retry live start."
    )
}

pub(super) fn run(action: Action) -> Result<()> {
    match action {
        Action::Serve => return serve(&std::env::current_dir()?),
        Action::Autostart { setting } => {
            println!("Start at sign-in · {}", autostart::configure(setting)?)
        }
        Action::Start => println!("{}", start()?),
        Action::Status => println!(
            "{}",
            running(&home()).context("Dashboard is stopped. Use live start.")?
        ),
        Action::Stop => {
            let path = home().join("live-session.json");
            if path.try_exists()? {
                fs::remove_file(path)?;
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
    check_setup(profile)?;
    let report = profile.join("live.json");
    if running(profile).is_some() {
        return Ok(());
    }
    let server = Server::http(("127.0.0.1", 0)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let port = server.server_addr().to_ip().unwrap().port();
    let own = Session {
        port,
        key: uuid::Uuid::new_v4().simple().to_string(),
    };
    let path = format!("/{}/", own.key);
    let proof = digest(&own.key);
    let latest = Arc::new(Mutex::new(Value::Null));
    let updates = latest.clone();
    let saved = report.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_secs(300));
            if let Ok(data) = read_json(&saved)
                && let Some(symbol) = data["symbol"].as_str()
                && let Ok(quote) = super::quote(symbol)
            {
                *updates.lock().unwrap() = quote;
            }
        }
    });
    save_json(
        profile.join("live-session.json"),
        &serde_json::to_value(&own)?,
    )?;
    while session(profile).is_ok_and(|current| current == own) {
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
            let report = read_json(&report)?;
            Response::from_string(page(&report, &latest.lock().unwrap())).with_header(
                Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap(),
            )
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

fn page(report: &Value, latest: &Value) -> String {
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
