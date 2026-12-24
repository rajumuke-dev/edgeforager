#![cfg(target_os = "linux")]

// Exercise watcher restarts and receipts with local fixtures for both external commands.
use anyhow::Result;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn movement_watch_uses_private_route_and_distinct_transitions() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let home = dir.join(".edgeforager");
    fs::create_dir_all(&home)?;
    fs::create_dir(dir.join(".openclaw"))?;
    fs::write(
        dir.join(".openclaw/openclaw.json"),
        json!({"commands":{"ownerAllowFrom":["1234567"]},
        "channels":{"telegram":{"dmPolicy":"allowlist","allowFrom":["1234567"]}}})
        .to_string(),
    )?;
    fs::write(home.join("profile.json"),json!({"research_mandate":"PRIVATE","notifications":{"mode":"openclaw-channel","channel":"telegram","target":"1234567",
        "account":"default","scheduled_only":false,"min_score":100}}).to_string())?;
    fs::write(home.join("collection.json"),json!({"markets":["prediction-markets"],"stocks":[],"commodities":[],"event_ids":[],"event_limit":30,"hacker_news":false,
        "topics":[],"rss":[],"extras":["event-moves"],"base_status":false,"interval":1200,"news_interval":3600,"retention_days":0}).to_string())?;
    let executable = |name: &str, script: &str| -> Result<()> {
        let path = dir.join(name);
        fs::write(&path, script)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        Ok(())
    };
    executable(
        "openclaw",
        r#"#!/bin/sh
[ "$1 $2" = 'message send' ] || exit 2
printf '%s\n' "$*" >> "$HOME/outbox"
printf '%s\n' '{"channel":"telegram","action":"send","messageId":1}'
"#,
    )?;
    executable(
        "openshell",
        r#"#!/bin/sh
if [ "$1" = policy ]; then
  printf '{"status":"effective","sandbox":"%s","policy":{"network_policies":{"public_market_feeds":{}}}}' "$6"
elif [ "$7" = depth-worker ]; then
  printf '{"request_capture":{"capture_id":"%s","source":"rustls.write_all","request_count":2},"collected_ts":%s,"books":%s}' "$8" "$RECEIVED" "$BOOKS"
elif [ "$7" = event-worker ]; then
  printf '{"asset_class":"prediction-markets","request_capture":{"capture_id":"%s","source":"rustls.write_all","request_count":2},"started":%s,"collected_ts":%s,"errors":%s,"prices":%s}' "$8" "$NOW" "$NOW" "$ERRORS" "$PRICES"
fi
"#,
    )?;
    let run = |age: i64, p: i64, k: i64| -> Result<Value> {
        let ts = chrono::Utc::now().timestamp() - age;
        let prices = json!({"P:12":[p,ts,"Test election","elections","123:456"],"K:ABC":[k,ts,"Test AI","ABC"]});
        let received = chrono::Utc::now().timestamp();
        let mut books = json!({});
        let size = if age == 70 { 249999999 } else { 250000000 };
        if [90, 70, 40].contains(&age) {
            books["P:123:456"] = json!({"yes":{"ask":[400000,size],"ts":received,"min_size":5000000},"no":{"ask":[610000,200000000],"ts":received,"min_size":5000000}});
        }
        if age == 20 || age == 70 {
            books["K:ABC"] = json!({"no":{"ask":[400000,size],"ts":received,"min_size":0},"yes":{"ask":[610000,200000000],"ts":received,"min_size":0}});
        }
        let o = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("HOME", dir)
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("NOW", ts.to_string())
            .env("PRICES", prices.to_string())
            .env("BOOKS", books.to_string())
            .env("RECEIVED", received.to_string())
            .env("ERRORS", if k == 0 { r#"["Kalshi"]"# } else { "[]" })
            .args(["watch", "--cycles", "1"])
            .output()?;
        assert_eq!(o.status.success(), k != 0, "age {age} {o:?}");
        let log = fs::read_to_string(home.join("state/audit/mandate_runs.jsonl"))?;
        Ok(serde_json::from_str(log.lines().last().unwrap())?)
    };
    let outbox = dir.join("outbox");
    assert_eq!(run(190, 30000, 970000)?["event_moves"]["triggered"], 0);
    assert_eq!(run(150, 99999, 900000)?["event_moves"]["triggered"], 0);
    assert_eq!(run(110, 400000, 400000)?["event_moves"]["compared"], 0);
    assert!(!outbox.exists());
    assert_eq!(run(90, 470000, 340000)?["event_moves"]["triggered"], 1);
    assert_eq!(run(70, 600000, 500000)?["event_moves"]["thin"], 2);
    assert_eq!(run(60, 600000, 500000)?["event_moves"]["triggered"], 0);
    assert_eq!(run(40, 390000, 0)?["status"], "Missing prices");
    assert_eq!(run(20, 390000, 400000)?["event_moves"]["sent"], 1);
    assert_eq!(run(10, 900000, 99999)?["event_moves"]["sent"], 0);
    let text = fs::read_to_string(outbox)?;
    assert_eq!(text.matches("message send").count(), 3);
    assert!(text.contains("40¢ → 47¢") && text.contains("60¢ → 39¢") && text.contains("50¢ → 40¢"));
    assert!(
        !text.contains("PRIVATE")
            && !text.contains("47¢ → 60¢")
            && text.contains("YES 40¢ ($100.00) · NO 61¢ ($122.00)")
    );
    Ok(())
}
