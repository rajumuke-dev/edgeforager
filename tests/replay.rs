#![cfg(target_os = "linux")]

//! Exercise the installed command surface with an isolated checkout containing
//! only the shipped replay files. Adjacent dex-lab history must not leak in.
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(command: &str, extra: &[&str]) -> Output {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("checkout");
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("config");
    for dir in ["replay", "ideas"] {
        fs::create_dir_all(root.join("config").join(dir)).unwrap();
    }
    for name in [
        "replay/quotes.jsonl",
        "replay/follow.jsonl",
        "ideas/small-gap.json",
        "ideas/news.json",
    ] {
        fs::copy(config.join(name), root.join("config").join(name)).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .current_dir(&root)
        .env("EDGEFORAGER_HOME", temp.path().join("profile"))
        .env("EDGEFORAGER_ROOT", &root)
        .env("PATH", "")
        .args([
            command,
            "--idea",
            "config/ideas/small-gap.json",
            "--holdout-from",
            "2026-12-05T00:45:00Z",
        ])
        .args(extra)
        .output()
        .unwrap()
}

fn report(extra: &[&str]) -> Value {
    let result = run("backtest", extra);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn packaged_replay_works_offline() {
    let result = report(&["--as-of", "2026-12-05T00:47:00Z"]);
    assert_eq!(result["observations"], 1);
    assert_eq!(result["status"], "exploratory");
    assert_eq!(result["strategy"]["observed"], 1);
    assert_eq!(result["strategy"]["positive"], 0);
    assert_eq!(result["strategy"]["mean_net_bps"], -12.359858);
    let early = report(&["--as-of", "2026-12-05T00:46:00Z"]);
    assert_eq!(early["status"], "missing_outcomes");
    assert_eq!(early["strategy"]["missing"], 1);
}

#[test]
fn native_parallel_batch_matches_serial_and_keeps_order() {
    let batch = |engine: &str| {
        report(&[
            "--idea",
            "config/ideas/news.json",
            "--as-of",
            "2026-12-05T00:47:00Z",
            "--engine",
            engine,
        ])
    };
    let expected = batch("rust");
    assert_eq!(expected[0]["status"], "exploratory");
    assert_eq!(expected[1]["status"], "insufficient_news_history");
    assert_eq!(batch("parallel"), expected);
}

#[test]
fn rejects_ambiguous_or_reversed_window() {
    for cutoff in ["2026-12-05T00:47:00", "2026-12-05T00:44:00Z"] {
        let output = run("backtest", &["--as-of", cutoff]);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn validation_requires_a_prior_baseline_and_never_backfills_a_missing_quote() {
    for (end, later) in [
        ("2026-12-05T00:46:00Z", Value::Null),
        ("2026-12-05T00:47:00Z", serde_json::json!(66205925)),
    ] {
        let output = run("validate", &["--offline", "--as-of", end]);
        assert!(output.status.success());
        let r: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(r["mode"], "host-only");
        assert!(r["sandbox"].is_null());
        assert_eq!(r["status"], "INSUFFICIENT_EVIDENCE");
        assert_eq!(r["report"]["diagnostics"]["unknown_baseline"], 1);
        assert_eq!(
            r["report"]["diagnostics"]["last_match"]["later_block"],
            later
        );
        assert!(r["report"]["mean_net_usdc"].is_null());
        assert!(r["report"]["brier"].is_null());
    }
    for extra in [
        vec!["--offline", "--probability", "1.1"],
        vec!["--offline", "--question", "test"],
        vec!["--offline", "--as-of", "2026-12-05T00:45:00Z"],
    ] {
        assert!(!run("validate", &extra).status.success());
    }
}
