#![cfg(target_os = "linux")]

//! Exercise the local dashboard server with isolated, offline profiles.
//! Each test covers one dashboard subsystem so failures pinpoint the regression.

mod common;

use anyhow::Result;
use common::{DashboardHarness, cli_command, wait_until};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

fn setup_custom_profile(home: &Path) -> Result<()> {
    let out = cli_command(home)
        .args([
            "setup",
            "--non-interactive",
            "--markets",
            "stocks",
            "--stocks",
            "AMD",
            "--mandate",
            "PRIVATE TEST",
        ])
        .output()?;
    assert!(out.status.success(), "{out:?}");
    Ok(())
}

fn roster(dash: &DashboardHarness) -> Result<Value> {
    Ok(dash.get_json("/api/summary")?["mandates"].clone())
}

#[test]
fn starter_dashboard_serves_assets_and_manages_movement_watch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let run_setup = || {
        cli_command(home)
            .args(["setup", "--non-interactive"])
            .output()
    };
    assert!(run_setup()?.status.success());

    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    assert!(!dash.token.is_empty() && !dash.token.contains("{{"));
    assert!(dash.html.contains("src=\"/logo.svg\""));
    assert!(!dash.html.contains(r#"data-view="validation""#));
    assert!(dash.html.contains(r#"<dialog id="validation""#));
    assert!(dash.html.contains("Include related news"));
    assert!(dash.html.contains("<h1>Market <em>research.</em></h1>"));

    for asset in [
        "logo.svg",
        "favicon.svg",
        "mo-solo.png",
        "Inter.woff2",
        "Mono.woff2",
        "Source.woff2",
        "style.css",
        "app.js",
        "activity.js",
        "timeline.js",
        "reports.js",
        "validation.js",
    ] {
        let bytes = dash
            .get_raw(&format!("/{asset}"))?
            .error_for_status()?
            .bytes()?;
        assert!(!bytes.is_empty(), "empty asset: {asset}");
    }

    let list = roster(&dash)?;
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(list[0]["enabled"], false);
    let starter = &list[1];
    assert_eq!(starter["enabled"], true);
    assert_eq!(
        starter["settings"]["markets"],
        json!(["prediction-markets"])
    );
    assert_eq!(
        starter["settings"]["extras"],
        json!(["event-moves", "event-news"])
    );
    assert_eq!(starter["settings"]["interval"], 600);
    for key in ["stocks", "commodities", "event_ids", "rss", "topics"] {
        assert_eq!(starter["settings"][key], json!([]));
    }

    // Without weights or OpenShell, a movement-only watch starts and stops cleanly.
    let research = |action: &str| -> Result<Value> {
        Ok(dash
            .post_json(
                "/api/research",
                &json!({"action": action, "previous": "enabled"}),
            )?
            .error_for_status()?
            .json::<Value>()?["research"]
            .clone())
    };
    let started = research("start")?;
    let stopped = research("stop")?;
    assert_eq!(started["watching"], true);
    assert_eq!(stopped["mode"], "stopped");

    // User edits, pauses, and deletions survive subsequent non-interactive setup runs.
    let id = &starter["id"];
    let edited: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "edit",
                "id": id,
                "revision": starter["revision"],
                "name": "My watch",
                "question": "Custom question"
            }),
        )?
        .error_for_status()?
        .json()?;
    let paused: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "enable",
                "id": id,
                "revision": edited["revision"],
                "enabled": false
            }),
        )?
        .error_for_status()?
        .json()?;
    assert!(run_setup()?.status.success());
    assert_eq!(roster(&dash)?[1], paused);
    assert_eq!(paused["enabled"], false);
    assert_eq!(paused["name"], "My watch");

    dash.post_json(
        "/api/mandates",
        &json!({"action": "delete", "id": id, "revision": paused["revision"]}),
    )?
    .error_for_status()?;
    assert!(run_setup()?.status.success());
    assert_eq!(roster(&dash)?.as_array().unwrap().len(), 1);
    Ok(())
}

#[test]
fn mandates_support_crud_optimistic_locking_and_feed_suggestions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;

    let profile = fs::read(home.join("profile.json"))?;
    let collection_path = home.join("collection.json");
    let previous: Value = serde_json::from_slice(&fs::read(&collection_path)?)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;

    // Saved movement-only settings are not silently altered by evidence analysis.
    let mut events = previous.clone();
    events["markets"] = json!(["prediction-markets"]);
    events["extras"] = json!(["event-moves"]);
    events["hacker_news"] = json!(false);
    let evidence: Value = dash
        .post_json(
            "/api/evidence",
            &json!({"question": "Polymarket, gold and AI news", "settings": events, "saved": true}),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(evidence["settings"], events);
    assert_eq!(evidence["changed"], false);
    assert_eq!(evidence["needs"]["extras"], json!(["event-moves"]));

    // Create, edit, update feeds, reject stale revisions and retention changes, enable, delete.
    let initial = roster(&dash)?;
    assert_eq!(initial.as_array().unwrap().len(), 1);
    assert_eq!(initial[0]["question"], "PRIVATE TEST");
    assert_eq!(initial[0]["enabled"], true);

    let created: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "create",
                "from": "default",
                "revision": initial[0]["revision"],
                "name": "Second",
                "question": "Private metals question",
                "enabled": true
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(created["enabled"], false);
    let id = &created["id"];

    let renamed: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "edit",
                "id": id,
                "revision": created["revision"],
                "name": "Commodities",
                "question": "Track silver"
            }),
        )?
        .error_for_status()?
        .json()?;

    let mut metals = previous.clone();
    metals["markets"] = json!(["commodities"]);
    metals["commodities"] = json!(["SI=F"]);
    metals["interval"] = json!(1800);
    metals["news_interval"] = json!(3600);
    let saved: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "feeds",
                "id": id,
                "revision": renamed["revision"],
                "settings": metals
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(saved["settings"]["interval"], 1800);
    assert_eq!(saved["settings"]["news_interval"], 3600);

    let mut bad_retention = metals.clone();
    bad_retention["retention_days"] = json!(7);
    assert!(
        !dash
            .post_json(
                "/api/mandates",
                &json!({
                    "action": "feeds",
                    "id": id,
                    "revision": saved["revision"],
                    "settings": bad_retention
                }),
            )?
            .status()
            .is_success()
    );
    // Stale revision must be rejected.
    assert!(
        !dash
            .post_json(
                "/api/mandates",
                &json!({
                    "action": "enable",
                    "id": id,
                    "revision": renamed["revision"],
                    "enabled": true
                }),
            )?
            .status()
            .is_success()
    );

    let active: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "enable",
                "id": id,
                "revision": saved["revision"],
                "enabled": true
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(active["enabled"], true);
    assert_eq!(active["settings"], metals);
    assert_eq!(roster(&dash)?, json!([initial[0], active]));

    // Default mandate cannot be deleted; secondary mandate can.
    assert!(
        !dash
            .post_json(
                "/api/mandates",
                &json!({"action": "delete", "id": "default", "revision": initial[0]["revision"]}),
            )?
            .status()
            .is_success()
    );
    dash.post_json(
        "/api/mandates",
        &json!({"action": "delete", "id": id, "revision": active["revision"]}),
    )?
    .error_for_status()?;
    assert_eq!(roster(&dash)?, initial);
    assert_eq!(fs::read(home.join("profile.json"))?, profile);

    // Deterministic feed inference during creation starts paused and inherits schedule.
    let inferred: Value = dash
        .post_json(
            "/api/mandates",
            &json!({
                "action": "create",
                "from": "default",
                "revision": initial[0]["revision"],
                "name": "Infrastructure",
                "suggest_feeds": true,
                "question": "OpenAI users, CoreWeave loans and Oracle financing news"
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(inferred["settings"]["stocks"], json!(["CRWV", "ORCL"]));
    assert_eq!(inferred["settings"]["markets"], json!(["stocks"]));
    assert_eq!(inferred["settings"]["topics"], json!([]));
    assert_eq!(inferred["settings"]["interval"], previous["interval"]);
    assert_eq!(inferred["enabled"], false);
    dash.post_json(
        "/api/mandates",
        &json!({"action": "delete", "id": inferred["id"], "revision": inferred["revision"]}),
    )?
    .error_for_status()?;

    // Evidence suggestions never leak private question text or overwrite collection.json.
    let suggestion: Value = dash
        .post_json(
            "/api/evidence",
            &json!({
                "question": "Does CPI lead ticker XYZ and gold? private canary",
                "settings": previous
            }),
        )?
        .error_for_status()?
        .json()?;
    assert_eq!(suggestion["needs"]["stocks"], json!(["XYZ"]));
    assert_eq!(suggestion["needs"]["commodities"], json!(["GC=F"]));
    assert!(!suggestion["settings"].to_string().contains("canary"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&collection_path)?)?,
        previous
    );
    Ok(())
}

#[test]
fn reports_and_cards_isolate_private_traces_and_reject_bad_ids() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;

    assert_eq!(dash.get_json("/api/reports")?, json!([]));

    let study = home.join("state/research/study-demo");
    fs::create_dir_all(&study)?;
    fs::write(
        study.join("study.json"),
        r#"{"question":"private question"}"#,
    )?;
    fs::write(
        study.join("report.json"),
        r#"{"automated":true,"discovery":{"scheduled_quotes":25},"contributions":[{"text":"<script>test</script>"}]}"#,
    )?;

    let index = dash.get_json("/api/reports")?;
    assert_eq!(index[0]["id"], "study-demo");
    assert!(!index.to_string().contains("private question"));
    let detail = dash.get_json("/api/reports/study-demo")?;
    assert_eq!(detail["question"], "private question");
    assert_eq!(
        detail["report"]["contributions"][0]["text"],
        "<script>test</script>"
    );
    assert_eq!(
        dash.get_raw("/api/reports/study-demo/study.json")?.status(),
        400
    );

    // Two verdicts on the same block must never share a trace, delivery, or settlement.
    let state = home.join("state");
    for sub in ["cards", "traces", "memory", "audit"] {
        fs::create_dir_all(state.join(sub))?;
    }
    for id in ["card-first", "card-second"] {
        let card = json!({
            "card_id": id,
            "snapshot_id": "same",
            "block": 42,
            "analyst_summary": "<img> private reason",
            "verdict": "REJECT",
            "runtime": {"session_id": id}
        });
        fs::write(state.join(format!("cards/{id}.json")), card.to_string())?;
    }
    let trace = json!({
        "card_id": "card-first",
        "session": "card-first",
        "snapshot": {"snapshot_id": "same", "block": 42},
        "trace": {"task": "private prompt"}
    });
    for id in ["card-first", "card-second"] {
        fs::write(state.join(format!("traces/{id}.json")), trace.to_string())?;
    }
    fs::write(
        state.join("audit/dex_alerts.jsonl"),
        b"\xff\n{\"card_id\":\"card-first\",\"sent\":false,\"delivery\":\"not-validated\"}",
    )?;
    fs::write(
        state.join("memory/settlements.jsonl"),
        r#"{"card_id":"card-second","snapshot_id":"same","block":42,"outcome_class":"INELIGIBLE"}"#,
    )?;

    let index = dash.get_json("/api/reports")?;
    assert_eq!(index.as_array().unwrap().len(), 3);
    assert!(!index.to_string().contains("private"));

    let summary = dash.get_json("/api/summary")?;
    for id in ["card-first", "card-second"] {
        assert!(
            summary["html"]
                .as_str()
                .unwrap()
                .contains(&format!("#/reports/{id}"))
        );
    }

    let first = dash.get_json("/api/reports/card-first")?;
    let second = dash.get_json("/api/reports/card-second")?;
    assert_eq!(first["evidence"], trace);
    assert_eq!(first["delivery"]["sent"], false);
    assert!(first["settlement"].is_null());
    assert!(second["evidence"].is_null() && second["delivery"].is_null());
    assert_eq!(second["settlement"]["outcome_class"], "INELIGIBLE");

    std::os::unix::fs::symlink(
        state.join("cards/card-first.json"),
        state.join("cards/card-link.json"),
    )?;
    for bad_id in [
        "card-link",
        "card-first%2F",
        "card-first.json",
        "card-second/extra",
    ] {
        assert_eq!(
            dash.get_raw(&format!("/api/reports/{bad_id}"))?.status(),
            400,
            "expected 400 for {bad_id}"
        );
    }
    Ok(())
}

#[test]
fn validation_mandate_and_offline_runs_enforce_csrf_and_privacy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;
    let dash = DashboardHarness::spawn(home, Path::new(""))?;

    let summary = dash.get_json("/api/summary")?;
    assert!(summary["settings"].get("min_samples").is_none());
    assert_eq!(
        dash.post_with_headers("/api/validation", &dash.url, "", &json!({}))?
            .status(),
        400
    );

    let before = dash.get_json("/api/validation")?["mandate"].clone();
    let mut updated = before.clone();
    updated["min_seconds"] = json!(86400);
    let payload = json!({"previous": before, "mandate": updated});
    assert_eq!(
        dash.post_json("/api/validation/mandate", &payload)?
            .status(),
        200
    );
    assert_eq!(
        dash.post_json("/api/validation/mandate", &payload)?
            .status(),
        400
    );

    let run = |idea: Value| {
        dash.post_json(
            "/api/validation",
            &json!({
                "idea": idea,
                "holdout_from": "2026-12-05T00:45:00Z",
                "as_of": "2026-12-05T00:47:00Z",
                "offline": true
            }),
        )
    };
    assert_eq!(run(json!({"name": "bad", "score": 99}))?.status(), 400);
    let accepted: Value = run(json!({"name": "small", "horizon_seconds": 60}))?
        .error_for_status()?
        .json()?;

    let mut finished = Value::Null;
    wait_until(Duration::from_secs(5), || {
        let item = dash.get_json("/api/validation").unwrap()["runs"][0].clone();
        assert_eq!(item["id"], accepted["id"]);
        if item["status"] != "RUNNING" {
            finished = item;
            true
        } else {
            false
        }
    });
    assert_eq!(finished["status"], "OUTSIDE_MANDATE");
    assert_eq!(finished["mode"], "host-only");
    assert_eq!(finished["frozen"]["case"]["mandate"], updated);
    assert!(!finished.to_string().contains("PRIVATE TEST"));
    Ok(())
}

#[test]
fn collection_preview_and_save_require_origin_token_and_revision() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;

    let profile = fs::read(home.join("profile.json"))?;
    let path = home.join("collection.json");
    let previous: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let mut settings = previous.clone();
    settings["stocks"] = json!(["NVDA"]);
    let payload = json!({"settings": settings, "previous": previous});
    let dash = DashboardHarness::spawn(home, Path::new(""))?;

    assert_eq!(
        dash.post_with_headers("/api/collection", &dash.url, "", &payload)?
            .status(),
        400
    );
    assert_eq!(
        dash.post_with_headers(
            "/api/collection",
            "http://example.invalid",
            &dash.token,
            &payload
        )?
        .status(),
        400
    );

    let preview: Value = dash
        .post_json("/api/preview", &payload)?
        .error_for_status()?
        .json()?;
    assert_eq!(preview["plan"]["stocks"], settings["stocks"]);
    assert!(!preview.to_string().contains("PRIVATE"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path)?)?,
        previous
    );

    dash.post_json("/api/collection", &payload)?
        .error_for_status()?;
    assert_eq!(dash.post_json("/api/collection", &payload)?.status(), 400);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path)?)?,
        settings
    );
    assert_eq!(fs::read(home.join("profile.json"))?, profile);
    Ok(())
}

#[test]
fn alert_settings_require_authorized_owner_and_single_use_code() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    setup_custom_profile(home)?;

    fs::create_dir_all(home.join(".openclaw"))?;
    let openclaw_config = home.join(".openclaw/openclaw.json");
    fs::write(
        &openclaw_config,
        r#"{"commands":{"ownerAllowFrom":["telegram:12345678"]},"channels":{"telegram":{"dmPolicy":"allowlist","allowFrom":["12345678"]}}}"#,
    )?;
    let mut profile: Value = serde_json::from_slice(&fs::read(home.join("profile.json"))?)?;
    profile["notifications"] =
        json!({"mode": "openclaw-channel", "channel": "telegram", "target": "12345678"});
    fs::write(home.join("profile.json"), profile.to_string())?;

    let dash = DashboardHarness::spawn(home, Path::new(""))?;
    let current = dash.get_json("/api/alerts")?;
    assert_eq!(current["authorized"], true);
    assert!(!current.to_string().contains("12345678"));

    let issue_code = || -> Result<Value> {
        let out = cli_command(home).args(["alerts", "code"]).output()?;
        assert!(out.status.success(), "{out:?}");
        Ok(json!(String::from_utf8(out.stdout)?.trim()))
    };

    let mut change = json!({
        "delivery": "daily",
        "private": true,
        "min_score": 81,
        "cooldown_seconds": 1200,
        "revision": current["revision"],
        "code": "wrong"
    });
    assert_eq!(dash.post_json("/api/alerts", &change)?.status(), 400);

    change["code"] = issue_code()?;
    let mut unsafe_change = change.clone();
    unsafe_change["target"] = json!("98765432");
    assert_eq!(dash.post_json("/api/alerts", &unsafe_change)?.status(), 400);

    let saved: Value = dash
        .post_json("/api/alerts", &change)?
        .error_for_status()?
        .json()?;
    assert_eq!(saved["delivery"], "daily");

    // Reusing a spent code or using an expired code must fail.
    change["revision"] = saved["revision"].clone();
    assert_eq!(dash.post_json("/api/alerts", &change)?.status(), 400);

    change["code"] = issue_code()?;
    let code_file = home.join("alert-code.json");
    let mut key: Value = serde_json::from_slice(&fs::read(&code_file)?)?;
    key["expires"] = json!(1);
    fs::write(&code_file, key.to_string())?;
    assert_eq!(dash.post_json("/api/alerts", &change)?.status(), 400);

    fs::remove_file(openclaw_config)?;
    assert_eq!(dash.get_json("/api/alerts")?["authorized"], false);
    assert!(
        !cli_command(home)
            .args(["alerts", "test"])
            .output()?
            .status
            .success()
    );
    Ok(())
}
