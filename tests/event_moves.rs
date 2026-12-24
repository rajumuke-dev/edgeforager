#![cfg(target_os = "linux")]

// Exercise watcher restarts and receipts with local fixtures for both external commands.
use anyhow::Result;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

type Watcher<F> = (tempfile::TempDir, F);
fn watcher(delivery: &str) -> Result<Watcher<impl Fn(i64, i64, i64) -> Result<Value>>> {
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
        "account":"default","delivery":delivery,"scheduled_only":false,"min_score":100}}).to_string())?;
    fs::write(home.join("collection.json"),json!({"markets":["prediction-markets"],"stocks":[],"commodities":[],"event_ids":[],"event_limit":30,"hacker_news":false,
        "topics":[],"rss":[],"extras":["event-moves","event-news"],"base_status":false,"interval":1200,"news_interval":3600,"retention_days":0}).to_string())?;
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
  printf '{"asset_class":"prediction-markets","request_capture":{"capture_id":"%s","source":"rustls.write_all","request_count":2},"started":%s,"collected_ts":%s,"errors":%s,"prices":%s,"news":%s}' "$8" "$NOW" "$NOW" "$ERRORS" "$PRICES" "$NEWS"
fi
"#,
    )?;
    let dir = dir.to_owned();
    let run = move |age: i64, p: i64, k: i64| -> Result<Value> {
        let ts = chrono::Utc::now().timestamp() - age;
        let prices = json!({"P:12":[p,ts,"Oregon Senate election","elections","123:456",ts+1000,"The certified statewide result determines settlement."],"K:ABC":[k,ts,"Test AI","ABC",null,ts+1000,"The final public model ranking determines settlement."]});
        let received = chrono::Utc::now().timestamp();
        let mut books = json!({});
        let size = if age == 70 { 249999999 } else { 250000000 };
        if [100, 90, 70, 40].contains(&age) {
            books["P:123:456"] = json!({"yes":{"ask":[400000,size],"ts":received,"min_size":5000000},"no":{"ask":[610000,200000000],"ts":received,"min_size":5000000}});
        }
        if [100, 70, 20].contains(&age) {
            books["K:ABC"] = json!({"no":{"ask":[400000,size],"ts":received,"min_size":0},"yes":{"ask":[610000,200000000],"ts":received,"min_size":0}});
        }
        let o = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("HOME", &dir)
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("NOW", ts.to_string())
            .env("PRICES", prices.to_string())
            .env("NEWS", json!([{"title":"Oregon Senate election results delayed","source":"https://apnews.com","published":ts-30,"link":"https://news.google.com/rss/articles/TestStory?oc=5"}]).to_string())
            .env("BOOKS", books.to_string())
            .env("RECEIVED", received.to_string())
            .env("ERRORS", if k == 0 { r#"["Kalshi"]"# } else { "[]" })
            .args(["watch", "--cycles", "1"])
            .output()?;
        assert_eq!(o.status.success(), k != 0, "age {age} {o:?}");
        let log = fs::read_to_string(home.join("state/audit/mandate_runs.jsonl"))?;
        Ok(serde_json::from_str(log.lines().last().unwrap())?)
    };
    Ok((tmp, run))
}

#[test]
fn movement_watch_uses_private_route_and_distinct_transitions() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let outbox = tmp.path().join("outbox");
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
    assert_eq!(text.matches("Related news · AP").count(), 2);
    assert!(text.contains("Oregon Senate election results delayed"));
    assert!(text.contains("https://news.google.com/rss/articles/TestStory?oc=5"));
    assert_eq!(
        text.matches("Venue rules · The final public model ranking")
            .count(),
        1
    );
    assert!(text.contains("40¢ → 47¢") && text.contains("60¢ → 39¢") && text.contains("50¢ → 40¢"));
    assert!(
        !text.contains("PRIVATE")
            && !text.contains("47¢ → 60¢")
            && text.contains("YES 40¢ ($100.00) · NO 61¢ ($122.00)")
    );
    Ok(())
}

#[test]
fn daily_digest_counts_each_qualifying_contract_once() -> Result<()> {
    let (tmp, run) = watcher("daily")?;
    let outbox = tmp.path().join("outbox");
    run(110, 400000, 400000)?;
    let first = run(100, 470000, 470000)?;
    assert_eq!(first["event_moves"]["triggered"], 2);
    assert_eq!(first["event_moves"]["delivery"], json!(["digest-queued"]));
    assert_eq!(run(40, 390000, 470000)?["event_moves"]["triggered"], 1);
    assert!(!outbox.exists());

    // Move the isolated queue into the previous window to exercise actual delivery.
    let db = rusqlite::Connection::open(tmp.path().join(".edgeforager/state/alerts.sqlite3"))?;
    db.execute("UPDATE digest SET period = period - 1", [])?;
    run(20, 390000, 470000)?;
    let text = fs::read_to_string(outbox)?;
    assert!(text.contains("2 markets qualified"), "{text}");
    assert!(!text.contains("Oregon Senate") && !text.contains("Test AI"));
    Ok(())
}

#[test]
fn venue_only_ignores_unrequested_news_even_if_returned_by_worker() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let config = tmp.path().join(".edgeforager/collection.json");
    let mut settings: Value = serde_json::from_slice(&fs::read(&config)?)?;
    settings["extras"] = json!(["event-moves"]);
    fs::write(config, settings.to_string())?;
    run(110, 400000, 400000)?;
    run(90, 470000, 400000)?;
    let text = fs::read_to_string(tmp.path().join("outbox"))?;
    assert!(text.contains("Venue rules · The certified statewide result"));
    assert!(!text.contains("news.google.com") && !text.contains("Related news"));
    Ok(())
}

#[test]
fn reminders_omit_news_and_market_details() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let config = tmp.path().join(".edgeforager/profile.json");
    let mut profile: Value = serde_json::from_slice(&fs::read(&config)?)?;
    profile["notifications"]["scheduled_only"] = json!(true);
    fs::write(config, profile.to_string())?;
    run(110, 400000, 400000)?;
    run(100, 480000, 480000)?;
    let text = fs::read_to_string(tmp.path().join("outbox"))?;
    assert!(text.contains("Private reminder"));
    for detail in ["news.google.com", "Oregon", "Test AI", "Venue rules", "¢"] {
        assert!(!text.contains(detail));
    }
    Ok(())
}

#[test]
fn fresh_setup_runs_only_the_starter_with_news() -> Result<()> {
    let (tmp, run) = watcher("instant")?;
    let home = tmp.path().join(".edgeforager");
    for file in ["profile.json", "collection.json"] {
        fs::remove_file(home.join(file))?;
    }
    let setup = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env_clear()
        .env("HOME", tmp.path())
        .args(["setup", "--non-interactive"])
        .output()?;
    assert!(setup.status.success(), "{setup:?}");
    assert_eq!(run(200, 400000, 400000)?["event_moves"]["triggered"], 0);
    let second = run(100, 470000, 470000)?;
    assert_eq!(second["event_moves"]["triggered"], 2);
    assert_eq!(second["event_moves"]["delivery"], json!(["local"]));
    assert!(!tmp.path().join("outbox").exists());
    let log = fs::read_to_string(home.join("state/audit/mandate_runs.jsonl"))?;
    assert_eq!(log.lines().count(), 2);
    // Repeated watches must also work on hosts without local model weights.
    let t = chrono::Utc::now().timestamp();
    let result = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env_clear()
        .env("HOME", tmp.path())
        .env("PATH", format!("{}:/usr/bin:/bin", tmp.path().display()))
        .env("NOW", t.to_string())
        .env(
            "PRICES",
            json!({"P:12":[470000,t,"Example","test"],"K:ABC":[470000,t,"Example","abc"]})
                .to_string(),
        )
        .env("NEWS", "[]")
        .env("ERRORS", "[]")
        .args(["watch", "--cycles", "2", "--interval", "1"])
        .output()?;
    assert!(result.status.success(), "{result:?}");
    Ok(())
}

#[test]
fn opt_out_and_existing_profiles_are_preserved() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let setup = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env_clear()
            .env("EDGEFORAGER_HOME", tmp.path())
            .env("HOME", tmp.path())
            .args(["setup", "--non-interactive"])
            .args(extra)
            .output()
    };
    assert!(setup(&["--no-starter"])?.status.success());
    assert!(setup(&[])?.status.success());
    assert!(!tmp.path().join("mandates.json").exists());
    Ok(())
}
