//! Exercise the installed command surface with an isolated checkout containing
//! only the shipped replay files. Adjacent dex-lab history must not leak in.
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn replay(extra: &[&str]) -> Output {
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
            "backtest",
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
    let result = replay(extra);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn packaged_replay_works_without_python_or_model() {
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
    assert_eq!(batch("pyspark"), expected);
}

#[test]
fn rejects_ambiguous_or_reversed_window() {
    for cutoff in ["2026-12-05T00:47:00", "2026-12-05T00:44:00Z"] {
        let output = replay(&["--as-of", cutoff]);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}
