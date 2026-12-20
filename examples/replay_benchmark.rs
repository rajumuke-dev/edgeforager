//! Compare the native and legacy CLIs using the same public Base archive.
//!
//! Build first with `cargo build --release`. Then run
//! `cargo run --release --example replay_benchmark -- ../legacy-checkout`.
//! The supplied checkout must be trusted. The benchmark executes its Python CLI.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde_json::Value;
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

#[derive(Parser)]
struct Args {
    /// Trusted historical EdgeForager checkout containing the Python entrypoint.
    legacy: PathBuf,
    /// Number of measured pairs after one warm-up pair.
    #[arg(long, default_value_t=7, value_parser=clap::value_parser!(u32).range(1..=100))]
    runs: u32,
    /// Exclusive UTC cutoff, held fixed for both implementations.
    #[arg(long, default_value = "2026-12-20T00:00:00Z")]
    as_of: String,
    /// Override the binary built by cargo build --release.
    #[arg(long)]
    binary: Option<PathBuf>,
}

fn run(cmd: &mut Command) -> Result<(Value, f64)> {
    let start = Instant::now();
    let output = cmd.output()?;
    let ms = start.elapsed().as_secs_f64() * 1e3;
    ensure!(
        output.status.success(),
        "Replay failed. {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report =
        serde_json::from_slice(&output.stdout).context("Expected one JSON replay report")?;
    Ok((report, ms))
}

fn median_ms(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    let mid = samples.len() / 2;
    (samples[mid] + samples[(samples.len() - 1) / 2]) / 2.
}

fn main() -> Result<()> {
    let args = Args::parse();
    let legacy = args
        .legacy
        .canonicalize()
        .context("Expected the legacy checkout path")?;
    ensure!(
        legacy.join("src/idea_replay.py").is_file() && legacy.join("edgeforager").is_file(),
        "Expected the Python checkout with src/idea_replay.py"
    );
    let native = match args.binary {
        Some(p) => p,
        None => env::current_exe()?
            .parent()
            .and_then(Path::parent)
            .context("Cannot locate release directory")?
            .join("edgeforager"),
    };
    let idea = Path::new(env!("CARGO_MANIFEST_DIR")).join("config/ideas/small-gap.json");
    let temp = tempfile::tempdir()?;
    let mut python = Command::new("python3");
    python.args(["-I", "-B"]).arg(legacy.join("edgeforager"));
    let mut rust = Command::new(
        native
            .canonicalize()
            .context("Build the Rust binary first with cargo build --release")?,
    );
    for cmd in [&mut python, &mut rust] {
        cmd.current_dir(temp.path())
            .env("EDGEFORAGER_HOME", temp.path().join("profile"))
            .env("EDGEFORAGER_ROOT", &legacy)
            .args(["backtest", "--idea"])
            .arg(&idea)
            .arg("--as-of")
            .arg(&args.as_of);
    }
    let (reference, _) = run(&mut python)?;
    ensure!(
        reference["observations"].as_u64().unwrap_or(0) > 0,
        "No observations in the chosen window"
    );
    ensure!(
        run(&mut rust)?.0 == reference,
        "Warm-up reports differ. Refusing to compare speed."
    );
    let mut py_times = vec![];
    let mut rs_times = vec![];
    // Alternate which process starts first. Measure startup, I/O and replay,
    // excluding compilation and report comparison.
    for i in 0..args.runs {
        let ((p, py), (r, rs)) = if i % 2 == 0 {
            (run(&mut python)?, run(&mut rust)?)
        } else {
            let native = run(&mut rust)?;
            (run(&mut python)?, native)
        };
        ensure!(
            p == reference && r == reference,
            "Replay reports changed. Refusing to compare speed."
        );
        py_times.push(py);
        rs_times.push(rs);
    }
    let py = median_ms(py_times);
    let rs = median_ms(rs_times);
    println!(
        "Offline small-gap replay through {} (exclusive)",
        args.as_of
    );
    println!(
        "{} scheduled observations and {} matching report pairs",
        reference["observations"], args.runs
    );
    println!(
        "Median wall time including CLI startup\nPython {py:.2} ms\nRust   {rs:.2} ms\nPython/Rust {:.2}x",
        py / rs
    );
    Ok(())
}
