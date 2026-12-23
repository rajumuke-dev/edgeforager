//! Compare serial and parallel Rust replay on the same batch of ideas.
//! First run cargo build --release, then cargo run --release --example replay_benchmark.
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
    /// Number of measured pairs after one warm-up pair.
    #[arg(long, default_value_t=7, value_parser=clap::value_parser!(u32).range(1..=100))]
    runs: u32,
    /// Exclusive UTC cutoff for both engines.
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
    let report = serde_json::from_slice(&output.stdout).context("Expected JSON replay reports")?;
    Ok((report, ms))
}

fn median_ms(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    let mid = samples.len() / 2;
    (samples[mid] + samples[(samples.len() - 1) / 2]) / 2.
}

fn main() -> Result<()> {
    let args = Args::parse();
    let binary = match args.binary {
        Some(p) => p,
        None => env::current_exe()?
            .parent()
            .and_then(Path::parent)
            .context("Cannot locate release directory")?
            .join(format!("edgeforager{}", env::consts::EXE_SUFFIX)),
    }
    .canonicalize()
    .context("Build the Rust binary first with cargo build --release")?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let temp = tempfile::tempdir()?;
    let command = |engine: &str| {
        let mut cmd = Command::new(&binary);
        cmd.current_dir(root)
            .env("EDGEFORAGER_HOME", temp.path())
            .env("EDGEFORAGER_ROOT", root)
            .args([
                "backtest",
                "--engine",
                engine,
                "--idea",
                "config/ideas/small-gap.json",
                "--idea",
                "config/ideas/news.json",
                "--as-of",
                &args.as_of,
            ]);
        cmd
    };
    let mut engines = [command("rust"), command("parallel")];
    let (reference, _) = run(&mut engines[0])?;
    let count = reference[0]["observations"].as_u64().unwrap_or(0);
    ensure!(count > 0, "No observations in the chosen window");
    ensure!(
        run(&mut engines[1])?.0 == reference,
        "Warm-up reports differ"
    );
    let mut times = [Vec::new(), Vec::new()];
    for pair in 0..args.runs as usize {
        // Alternate which process starts first.
        for idx in [pair % 2, (pair + 1) % 2] {
            let (report, ms) = run(&mut engines[idx])?;
            ensure!(report == reference, "Reports changed during measurement");
            times[idx].push(ms);
        }
    }
    let [serial, parallel] = times.map(median_ms);
    println!(
        "{count} observations per idea, {} matching report pairs",
        args.runs
    );
    println!("Median including startup · serial {serial:.2} ms · parallel {parallel:.2} ms");
    Ok(())
}
