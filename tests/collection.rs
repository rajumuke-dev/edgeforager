#![cfg(target_os = "linux")]

//! CLI public/private boundary checks use isolated, disposable profiles only.
use serde_json::{Value as V, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
fn cmd(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env("EDGEFORAGER_HOME", home)
        .env("PATH", "")
        .args(args)
        .output()
        .unwrap()
}
fn ok(home: &Path, args: &[&str]) -> String {
    let out = cmd(home, args);
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}
fn preview(h: &Path) -> V {
    serde_json::from_str(&ok(h, &["collect", "--dry-run"])).unwrap()
}
#[test]
fn setup_multi_market_and_private_projection() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    ok(
        h,
        &[
            "setup",
            "--non-interactive",
            "--interests",
            "stocks,crypto,commodities",
            "--venues",
            "base-dex,equities-public",
            "--stocks",
            "AMD,TSLA",
            "--topics",
            "chips,oil",
            "--rss",
            "fed",
            "--size-weth",
            "0.70",
            "--mandate",
            "PRIVATE CANARY",
            "--usdc-balance",
            "54321.99",
            "--news-interval",
            "1800",
            "--interval",
            "300",
        ],
    );
    let public = preview(h);
    assert_eq!(public["stocks"], json!(["AMD", "TSLA"]));
    assert_eq!(public["base"], true);
    assert_eq!(public["commodities"], json!([]));
    assert_eq!(public["topics"], json!(["chips", "oil"]));
    assert_eq!(public["rss"], json!(["fed"]));
    for marker in [
        "PRIVATE",
        "54321",
        "mandate",
        "0.7",
        "interval",
        "portfolio",
        "notifications",
        "disabled",
        "owner",
        "model",
        "venue",
    ] {
        assert!(!public.to_string().contains(marker), "{marker}")
    }
    ok(
        h,
        &[
            "setup",
            "--non-interactive",
            "--size-weth",
            "0.07",
            "--mandate",
            "OTHER PRIVATE",
        ],
    );
    assert_eq!(preview(h), public);
    let private = fs::read(h.join("profile.json")).unwrap();
    ok(
        h,
        &[
            "collection",
            "--markets",
            "prediction-markets",
            "--event-ids",
            "100,200",
            "--event-limit",
            "2",
            "--hacker-news",
            "false",
            "--rss",
            "",
        ],
    );
    let p = preview(h);
    assert_eq!(p["base"], false);
    assert_eq!(p["stocks"], json!([]));
    assert_eq!(p["event_ids"], json!(["100", "200"]));
    assert_eq!(p["topics"], json!([]));
    assert_eq!(fs::read(h.join("profile.json")).unwrap(), private);
    let override_p: V =
        serde_json::from_str(&ok(h, &["collect", "--dry-run", "--asset-class", "stocks"])).unwrap();
    assert_eq!(override_p["stocks"], public["stocks"]);
    assert_eq!(preview(h), p);
}
#[test]
fn invalid_inputs_do_not_replace_settings() {
    let temp = tempfile::tempdir().unwrap();
    let h = temp.path();
    ok(
        h,
        &["collection", "--markets", "stocks", "--stocks", "ABCD"],
    );
    let before = fs::read(h.join("collection.json")).unwrap();
    for (k, v) in [
        ("--markets", "unknown"),
        ("--venues", "unknown"),
        ("--stocks", "NVDA/../../A"),
        ("--stocks", ""),
        ("--rss", "https://example.com"),
        ("--event-ids", "1&limit=500"),
        ("--topics", "\nhttp://localhost"),
        ("--interval", "0"),
        ("--news-interval", "0"),
        ("--retention-days", "90000"),
    ] {
        assert!(!cmd(h, &["collection", k, v]).status.success(), "{k} {v}");
    }
    ok(h, &["collection", "--dry-run", "--stocks", "NVDA"]);
    assert_eq!(before, fs::read(h.join("collection.json")).unwrap());
}
#[test]
fn handles_legacy_profiles_without_silent_broadening() {
    let temp = tempfile::tempdir().unwrap();
    let h = temp.path();
    fs::write(
        h.join("profile.json"),
        r#"{"interests":["stocks","commodities"],"venues":["futures-energy"]}"#,
    )
    .unwrap();
    let p = preview(h);
    assert_eq!(p["base"], false);
    assert_eq!(p["stocks"], json!([]));
    assert_eq!(p["commodities"].as_array().unwrap().len(), 5);
    fs::write(
        h.join("profile.json"),
        r#"{"interests":["stocks"],"venues":["base-dex"]}"#,
    )
    .unwrap();
    assert!(!cmd(h, &["collect", "--dry-run"]).status.success());
    ok(h, &["collection", "--markets", "crypto"]);
    assert_eq!(preview(h)["base"], true);
}
