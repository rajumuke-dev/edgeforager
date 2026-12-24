#![cfg(target_os = "linux")]

//! System-level performance and scalability regression tests.
//! Budgets are generous enough to stay reliable on shared debug CI runners
//! while still catching algorithmic regressions (e.g. O(N^2) loops or lock
//! contention across concurrent dashboard requests).

mod common;

use anyhow::Result;
use common::{DashboardHarness, cli_command, write_executable};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

fn write_synthetic_base_archive(root: &Path, count: u64) -> Result<(i64, i64)> {
    let replay_dir = root.join("config/replay");
    let ideas_dir = root.join("config/ideas");
    fs::create_dir_all(&replay_dir)?;
    fs::create_dir_all(&ideas_dir)?;

    let t0 = 1_764_895_500_i64; // 2025-12-05T00:45:00Z
    let mut quotes = BufWriter::new(fs::File::create(replay_dir.join("quotes.jsonl"))?);
    let mut follow = BufWriter::new(fs::File::create(replay_dir.join("follow.jsonl"))?);

    for i in 0..count {
        let block = 66_000_000 + i * 300;
        let ts = t0 + (i as i64) * 600;
        // Alternate slight positive and negative spreads to exercise both branches.
        let p_sell = if i % 5 == 0 {
            221_800_000_u64
        } else {
            219_500_000_u64
        };
        let row = json!({
            "b": block,
            "t": ts,
            "base": 10_000_000,
            "l1": 1_000_000,
            "U1": [2_500_000_000_000_000_000_000_000_000_000_u128, 220_000_000, 219_800_000, 2_200_000_000_u64, 2_198_000_000_u64],
            "U5": [2_500_000_000_000_000_000_000_000_000_000_u128, 220_100_000, 219_700_000, 2_201_000_000_u64, 2_197_000_000_u64],
            "P1": [2_500_000_000_000_000_000_000_000_000_000_u128, 220_200_000, p_sell, 2_202_000_000_u64, p_sell * 10],
            "P5": [2_500_000_000_000_000_000_000_000_000_000_u128, 220_300_000, p_sell - 100_000, 2_203_000_000_u64, (p_sell - 100_000) * 10]
        });
        writeln!(quotes, "{row}")?;

        let follow_row = json!({
            "b": block + 30,
            "t": ts + 60,
            "base": 10_000_000,
            "l1": 1_000_000,
            "U1": [2_500_000_000_000_000_000_000_000_000_000_u128, 220_000_000, 219_900_000, 2_200_000_000_u64, 2_199_000_000_u64],
            "U5": [2_500_000_000_000_000_000_000_000_000_000_u128, 220_100_000, 219_800_000, 2_201_000_000_u64, 2_198_000_000_u64],
            "P1": [2_500_000_000_000_000_000_000_000_000_000_u128, 220_200_000, 220_100_000, 2_202_000_000_u64, 2_201_000_000_u64],
            "P5": [2_500_000_000_000_000_000_000_000_000_000_u128, 220_300_000, 220_000_000, 2_203_000_000_u64, 2_200_000_000_u64]
        });
        writeln!(follow, "{follow_row}")?;
    }
    quotes.flush()?;
    follow.flush()?;

    for (name, min_net_bps, size_weth, horizon) in [
        ("idea-a.json", 0.0, 0.07, 60),
        ("idea-b.json", 5.0, 0.07, 60),
        ("idea-c.json", 0.0, 0.70, 60),
        ("idea-d.json", 10.0, 0.70, 60),
    ] {
        fs::write(
            ideas_dir.join(name),
            json!({
                "name": name,
                "size_weth": size_weth,
                "min_net_bps": min_net_bps,
                "horizon_seconds": horizon
            })
            .to_string(),
        )?;
    }

    let end = t0 + (count as i64) * 600 + 120;
    Ok((t0, end))
}

#[test]
fn offline_replay_parallel_matches_serial_and_meets_throughput_budget() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("checkout");
    let count = 2_000_u64;
    let (_start, end_ts) = write_synthetic_base_archive(&root, count)?;
    let as_of = chrono::DateTime::from_timestamp(end_ts, 0)
        .unwrap()
        .to_rfc3339();

    let run_engine = |engine: &str| -> Result<(Value, Duration)> {
        let started = Instant::now();
        let output = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .current_dir(&root)
            .env("EDGEFORAGER_HOME", temp.path().join("profile"))
            .env("EDGEFORAGER_ROOT", &root)
            .env("PATH", "")
            .args([
                "backtest",
                "--engine",
                engine,
                "--as-of",
                &as_of,
                "--idea",
                "config/ideas/idea-a.json",
                "--idea",
                "config/ideas/idea-b.json",
                "--idea",
                "config/ideas/idea-c.json",
                "--idea",
                "config/ideas/idea-d.json",
            ])
            .output()?;
        let elapsed = started.elapsed();
        assert!(
            output.status.success(),
            "engine={engine} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout)?;
        Ok((report, elapsed))
    };

    let (serial, serial_elapsed) = run_engine("rust")?;
    let (parallel, parallel_elapsed) = run_engine("parallel")?;

    assert_eq!(parallel, serial, "parallel replay diverged from serial");
    let reports = serial.as_array().unwrap();
    assert_eq!(reports.len(), 4);
    assert_eq!(reports[0]["observations"], count);
    assert!(
        serial_elapsed < Duration::from_secs(10),
        "serial replay of {count} quotes x 4 ideas took {serial_elapsed:?}"
    );
    assert!(
        parallel_elapsed < Duration::from_secs(10),
        "parallel replay of {count} quotes x 4 ideas took {parallel_elapsed:?}"
    );
    Ok(())
}

#[test]
fn dashboard_handles_concurrent_requests_with_many_reports_within_budget() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let setup = cli_command(home)
        .args(["setup", "--non-interactive", "--markets", "stocks"])
        .output()?;
    assert!(setup.status.success(), "{setup:?}");

    // Seed 120 decision cards and 25 study reports to exercise listing, ranking, and caching.
    let cards_dir = home.join("state/cards");
    let research_dir = home.join("state/research");
    fs::create_dir_all(&cards_dir)?;
    fs::create_dir_all(&research_dir)?;
    for i in 0..120 {
        let id = format!("card-perf-{i:04}");
        let card = json!({
            "card_id": id,
            "created_utc": format!("2026-12-05T00:{:02}:{:02}Z", i / 60, i % 60),
            "snapshot_id": format!("snap-{i}"),
            "block": 1000 + i,
            "verdict": if i % 3 == 0 { "REVIEW" } else { "REJECT" },
            "rejected_by_validator": false,
            "sandbox_checks_matched": true,
            "alpha_metrics": {
                "instrument": format!("SYM{i}"),
                "alpha_score": 50.0 + (i as f64) * 0.25
            },
            "analyst_summary": format!("Synthetic finding {i}")
        });
        fs::write(cards_dir.join(format!("{id}.json")), card.to_string())?;
    }
    for i in 0..25 {
        let study = research_dir.join(format!("study-perf-{i:02}"));
        fs::create_dir_all(&study)?;
        fs::write(
            study.join("report.json"),
            json!({
                "automated": true,
                "discovery": {"scheduled_quotes": 100 + i},
                "contributions": [{"text": format!("Note {i}")}]
            })
            .to_string(),
        )?;
    }

    let dash = Arc::new(DashboardHarness::spawn(home, Path::new(""))?);
    let started = Instant::now();
    let mut handles = Vec::new();
    for worker in 0..8 {
        let dash = Arc::clone(&dash);
        handles.push(thread::spawn(move || -> Result<()> {
            for step in 0..5 {
                match (worker + step) % 4 {
                    0 => {
                        let summary = dash.get_json("/api/summary")?;
                        assert!(summary["count"].as_u64().unwrap_or(0) > 0);
                    }
                    1 => {
                        let reports = dash.get_json("/api/reports")?;
                        // 100 recent cards (bounded window) + 25 studies = 125.
                        assert_eq!(reports.as_array().unwrap().len(), 125);
                    }
                    2 => {
                        let mo = dash.get_json("/mo.json")?;
                        assert!(mo["research"]["configured"] == true);
                    }
                    _ => {
                        let asset = dash.get_raw("/app.js")?.error_for_status()?.bytes()?;
                        assert!(!asset.is_empty());
                    }
                }
            }
            Ok(())
        }));
    }
    for h in handles {
        h.join().expect("worker panicked")?;
    }
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(10),
        "40 concurrent dashboard requests over 145 artifacts took {elapsed:?}"
    );
    Ok(())
}

#[test]
fn movement_watch_handles_large_contract_and_news_batch_within_budget() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let home = dir.join(".edgeforager");
    fs::create_dir_all(&home)?;
    fs::write(
        home.join("profile.json"),
        json!({"research_mandate": "PRIVATE"}).to_string(),
    )?;
    fs::write(
        home.join("collection.json"),
        json!({
            "markets": ["prediction-markets"],
            "stocks": [],
            "commodities": [],
            "event_ids": [],
            "event_limit": 30,
            "hacker_news": false,
            "topics": [],
            "rss": [],
            "extras": ["event-moves", "event-news"],
            "base_status": false,
            "interval": 600,
            "news_interval": 3600,
            "retention_days": 0
        })
        .to_string(),
    )?;

    let now = chrono::Utc::now().timestamp();
    let mut prices_t0 = serde_json::Map::new();
    let mut prices_t1 = serde_json::Map::new();
    let mut books = serde_json::Map::new();
    for i in 0..250_i64 {
        let p_key = format!("P:{}", 50_000 + i);
        let k_key = format!("K:PERF{i}");
        let tok = format!("{}:{}", 100_000 + i, 200_000 + i);
        let p_title = format!("Will Region{i} senate election finish early?");
        let k_title = format!("Will Company{i} release AI model?");
        prices_t0.insert(
            p_key.clone(),
            json!([
                400_000,
                now - 100,
                p_title,
                format!("reg-{i}"),
                tok,
                now + 3600,
                "Standard certified settlement rules apply to this market."
            ]),
        );
        prices_t0.insert(
            k_key.clone(),
            json!([
                500_000,
                now - 100,
                k_title,
                format!("comp-{i}"),
                Value::Null,
                now + 3600,
                "Standard certified settlement rules apply to this market."
            ]),
        );
        let moved = i < 25;
        prices_t1.insert(
            p_key,
            json!([
                if moved { 520_000 } else { 410_000 },
                now,
                p_title,
                format!("reg-{i}"),
                tok,
                now + 3600,
                "Standard certified settlement rules apply to this market."
            ]),
        );
        prices_t1.insert(
            k_key.clone(),
            json!([
                if moved { 620_000 } else { 510_000 },
                now,
                k_title,
                format!("comp-{i}"),
                Value::Null,
                now + 3600,
                "Standard certified settlement rules apply to this market."
            ]),
        );
        if moved {
            let book = json!({
                "yes": {"ask": [520_000, 300_000_000], "ts": now, "min_size": 0},
                "no": {"ask": [500_000, 300_000_000], "ts": now, "min_size": 0}
            });
            books.insert(format!("P:{tok}"), book.clone());
            books.insert(k_key, book);
        }
    }
    let news: Vec<Value> = (0..200)
        .map(|i| {
            let title = if i < 25 {
                format!("Region{i} senate election results announced")
            } else {
                format!("Unrelated bulletin {i} on regional transport")
            };
            json!({
                "title": title,
                "source": "https://apnews.com",
                "published": now - 60,
                "link": format!("https://news.google.com/rss/articles/PerfStory{i}?oc=5")
            })
        })
        .collect();

    fs::write(
        dir.join("prices_t0.json"),
        Value::Object(prices_t0).to_string(),
    )?;
    fs::write(
        dir.join("prices_t1.json"),
        Value::Object(prices_t1).to_string(),
    )?;
    fs::write(dir.join("books.json"), Value::Object(books).to_string())?;
    fs::write(dir.join("news.json"), Value::Array(news).to_string())?;

    write_executable(
        &dir.join("openshell"),
        r#"#!/bin/sh
if [ "$1" = policy ]; then
  printf '{"status":"effective","sandbox":"%s","policy":{"network_policies":{"public_market_feeds":{}}}}' "$6"
elif [ "$7" = depth-worker ]; then
  printf '{"request_capture":{"capture_id":"%s","source":"rustls.write_all","request_count":2},"collected_ts":%s,"books":' "$8" "$NOW"
  cat "$HOME/books.json"
  printf '}'
elif [ "$7" = event-worker ]; then
  printf '{"asset_class":"prediction-markets","request_capture":{"capture_id":"%s","source":"rustls.write_all","request_count":2},"started":%s,"collected_ts":%s,"errors":[],"prices":' "$8" "$NOW" "$NOW"
  cat "$PRICES_FILE"
  printf ',"news":'
  cat "$HOME/news.json"
  printf '}'
fi
"#,
    )?;

    let run_cycle = |ts: i64, prices_file: &str| -> Result<Value> {
        let out = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("HOME", dir)
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("NOW", ts.to_string())
            .env("PRICES_FILE", dir.join(prices_file))
            .args(["watch", "--cycles", "1"])
            .output()?;
        assert!(out.status.success(), "{out:?}");
        let log = fs::read_to_string(home.join("state/audit/mandate_runs.jsonl"))?;
        Ok(serde_json::from_str(log.lines().last().unwrap())?)
    };

    assert_eq!(
        run_cycle(now - 100, "prices_t0.json")?["event_moves"]["triggered"],
        0
    );

    let started = Instant::now();
    let second = run_cycle(now, "prices_t1.json")?;
    let elapsed = started.elapsed();

    assert_eq!(second["event_moves"]["compared"], 500);
    assert_eq!(second["event_moves"]["triggered"], 50);
    assert!(
        elapsed < Duration::from_secs(5),
        "500 contracts + 50 moves + 200 news watch cycle took {elapsed:?}"
    );
    Ok(())
}
