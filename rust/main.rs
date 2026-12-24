#[cfg(target_os = "linux")]
mod analyst;
mod base;
#[cfg(target_os = "linux")]
mod cli;
#[cfg(target_os = "linux")]
mod collection;
#[cfg(target_os = "linux")]
mod control;
#[cfg(target_os = "linux")]
mod dashboard;
#[cfg(target_os = "linux")]
mod decisions;
#[cfg(target_os = "linux")]
mod evidence;
mod feed;
mod live;
#[cfg(target_os = "linux")]
mod mandates;
mod movements;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod plan;
mod public_text;
#[cfg(target_os = "linux")]
mod research;
#[cfg(target_os = "linux")]
mod scan;
mod starter;
mod system;
#[cfg(target_os = "linux")]
mod verify;
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

#[cfg(not(target_os = "linux"))]
fn main() -> Result<()> {
    use clap::Parser;
    #[derive(Parser)]
    #[command(
        name = "edgeforager",
        version,
        about = "EdgeForager — guided market research with automatic hardware detection"
    )]
    enum Command {
        /// Run the guided setup wizard (detects your GPU and connects a model)
        #[command(alias = "init")]
        Setup {
            /// Skip the prediction-market watch on first setup
            #[arg(long)]
            no_starter: bool,
            /// Show hardware guidance and OpenClaw routes without starting setup
            #[arg(long)]
            check: bool,
            /// Public ticker to verify with, e.g. NVDA, GC=F or BTC-USD
            #[arg(long)]
            symbol: Option<String>,
        },
        /// Guided live quote analysis through your OpenClaw models
        Live(live::Live),
    }
    match Command::parse() {
        Command::Setup {
            no_starter,
            check,
            symbol,
        } => {
            if check {
                live::Live::for_check().run()
            } else {
                live::Live::for_setup(no_starter, symbol).run()
            }
        }
        Command::Live(args) => args.run(),
    }
}

fn root() -> PathBuf {
    env::var_os("EDGEFORAGER_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}
fn home() -> PathBuf {
    #[cfg(target_os = "linux")]
    let base = PathBuf::from(env::var_os("HOME").expect("HOME required"));
    #[cfg(not(target_os = "linux"))]
    let base = env::home_dir().expect("Cannot locate the user home directory");
    if let Ok(value) = env::var("EDGEFORAGER_HOME")
        && !value.is_empty()
    {
        if let Some(rest) = value.strip_prefix("~/") {
            return base.join(rest);
        }
        return value.into();
    }
    base.join(".edgeforager")
}
#[cfg(target_os = "linux")]
fn state() -> PathBuf {
    home().join("state")
}
#[cfg(target_os = "linux")]
fn guest_binary() -> Result<tempfile::TempPath> {
    // Pin this invocation's inode. A rebuild can replace target/release/edgeforager
    // while a watcher is running. Uploading the replacement would mix versions.
    let mut file = tempfile::Builder::new()
        .prefix("edgeforager-guest-")
        .tempfile()?;
    std::io::copy(&mut fs::File::open("/proc/self/exe")?, &mut file)?;
    Ok(file.into_temp_path())
}
pub(crate) fn strval(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}

pub(crate) fn number(v: &V) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}
pub(crate) fn rows(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn digest(data: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(data))
}
fn read_json(path: impl AsRef<Path>) -> Result<V> {
    let path = path.as_ref();
    serde_json::from_reader(std::io::BufReader::new(
        fs::File::open(path).with_context(|| format!("Opening {}", path.display()))?,
    ))
    .with_context(|| format!("Reading {}", path.display()))
}
fn save_json(path: impl AsRef<Path>, v: &V) -> Result<()> {
    let path = path.as_ref();
    let dir = path.parent().context("Missing parent directory")?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut file, v)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn profile() -> Result<V> {
    let mut p = read_json(home().join("profile.json")).context("Run ./edgeforager setup first")?;
    ensure!(p.is_object(), "Expected profile object");
    for (k, v) in [
        ("interests", json!(["crypto"])),
        ("venues", json!([])),
        ("active_chat_model", json!("inkling-2-mini")),
        ("portfolio", json!({})),
        ("notifications", json!({"mode":"local"})),
    ] {
        if p.get(k).is_none() {
            p[k] = v;
        }
    }
    ensure!(p["portfolio"].is_object(), "Expected portfolio object");
    if p["portfolio"].get("holdings").is_none() {
        p["portfolio"]["holdings"] = json!({});
    }
    Ok(p)
}
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
static STOP: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
fn stopping() -> bool {
    STOP.load(Ordering::Relaxed) || control::cancelled()
}
#[cfg(target_os = "linux")]
fn db_open(path: impl AsRef<Path>) -> Result<rusqlite::Connection> {
    let db = rusqlite::Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    Ok(db)
}
#[cfg(target_os = "linux")]
fn db_open_readonly(path: impl AsRef<Path>) -> Result<rusqlite::Connection> {
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(db)
}
#[cfg(target_os = "linux")]
fn main() -> Result<()> {
    init_tls();
    // Each new profile directory, ledger and child inherits owner-only permissions.
    // SAFETY: umask is a process-wide POSIX syscall with no memory preconditions; called once at startup before spawning threads.
    unsafe {
        libc::umask(0o077);
    }
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|v| v == "agent-worker") {
        return analyst::worker(&args[1..]);
    }
    if args.first().is_some_and(|v| {
        v == "public-worker" || v == "metal-worker" || v == "event-worker" || v == "depth-worker"
    }) {
        let id = args.get(1).context("Missing capture ID")?;
        ensure!(
            id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid capture ID"
        );
        let input = read_json("/sandbox/workspace/plan.json")?;
        if args[0] == "depth-worker" {
            println!(
                "{}",
                feed::EventClient::new(&|| true)?
                    .depth(&serde_json::from_value::<Vec<String>>(input)?, id)?
            );
            return Ok(());
        }
        let p: plan::Plan = serde_json::from_value(input)?;
        println!("{}", feed::worker(&p, id, args[0] == "metal-worker")?);
        return Ok(());
    }
    if matches!(
        args.first().map(String::as_str),
        Some("models" | "validate" | "run" | "watch" | "verify" | "collect" | "research" | "swarm")
    ) {
        ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed))?;
    }
    cli::run()
}
#[cfg(target_os = "linux")]
fn init_tls() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        rustls::crypto::aws_lc_rs::default_provider()
            .install_default()
            .expect("Install Rustls provider");
    });
}
#[cfg(all(test, target_os = "linux"))]
mod db_tests {
    use super::*;
    #[test]
    fn db_open_enables_wal_and_busy_timeout() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.sqlite3");
        let db = db_open(&path)?;
        let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        let timeout: i64 = db.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
        assert_eq!(mode.to_ascii_lowercase(), "wal");
        assert_eq!(timeout, 5000);
        let ro = db_open_readonly(&path)?;
        let ro_timeout: i64 = ro.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
        assert_eq!(ro_timeout, 5000);
        Ok(())
    }
}
