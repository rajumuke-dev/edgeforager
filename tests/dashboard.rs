#![cfg(target_os = "linux")]

//! Exercise the actual local server with a fresh, offline profile.
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpListener,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Dashboard(Child);
impl Drop for Dashboard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn preview_and_save_are_separate_and_private() -> anyhow::Result<()> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .unwrap();
    exercise_dashboard(true)?;
    exercise_dashboard(false)
}

fn exercise_dashboard(starter: bool) -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_edgeforager"));
        cmd.env("HOME", home)
            .env("EDGEFORAGER_HOME", home)
            .env("PATH", "");
        cmd
    };
    let setup = || cli().args(["setup", "--non-interactive"]).output();
    if starter {
        assert!(setup()?.status.success());
    } else {
        assert!(
            cli()
                .args([
                    "setup",
                    "--non-interactive",
                    "--markets",
                    "stocks",
                    "--stocks",
                    "AMD",
                    "--mandate",
                    "PRIVATE TEST"
                ])
                .output()?
                .status
                .success()
        );
    }
    let profile = fs::read(home.join("profile.json"))?;
    let path = home.join("collection.json");
    let previous: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let mut settings = previous.clone();
    settings["stocks"] = json!(["NVDA"]);
    let data = json!({"settings":settings,"previous":previous});

    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let url = format!("http://127.0.0.1:{port}");
    let _server = Dashboard(
        cli()
            .args(["dashboard", "--port", &port.to_string()])
            .stdout(Stdio::null())
            .spawn()?,
    );
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()?;
    let start = Instant::now();
    let html = loop {
        match client.get(&url).send() {
            Ok(r) => break r.error_for_status()?.text()?,
            Err(_) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(30))
            }
            Err(e) => return Err(e.into()),
        }
    };
    let token = html
        .split_once("name=\"session\" content=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    assert!(!token.is_empty() && !token.contains("{{"));
    assert!(html.contains("src=\"/logo.svg\""));
    assert!(!html.contains(r#"data-view="validation""#));
    assert!(html.contains(r#"<dialog id="validation""#));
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
        assert!(
            !client
                .get(format!("{url}/{asset}"))
                .send()?
                .error_for_status()?
                .bytes()?
                .is_empty()
        );
    }
    let roster = || -> anyhow::Result<Value> {
        Ok(client
            .get(format!("{url}/api/summary"))
            .send()?
            .error_for_status()?
            .json::<Value>()?["mandates"]
            .clone())
    };
    let change = |data: Value| {
        client
            .post(format!("{url}/api/mandates"))
            .header("Origin", &url)
            .header("X-EdgeForager", token)
            .json(&data)
            .send()
    };
    assert!(html.contains("Include related news"));
    assert!(html.contains("<h1>Market <em>research.</em></h1>"));
    if starter {
        let list = roster()?;
        assert_eq!(list.as_array().unwrap().len(), 2);
        assert_eq!(list[0]["enabled"], false);
        let m = &list[1];
        assert_eq!(m["enabled"], true);
        assert_eq!(m["settings"]["markets"], json!(["prediction-markets"]));
        assert_eq!(
            m["settings"]["extras"],
            json!(["event-moves", "event-news"])
        );
        assert_eq!(m["settings"]["interval"], 600);
        for key in ["stocks", "commodities", "event_ids", "rss", "topics"] {
            assert_eq!(m["settings"][key], json!([]));
        }
        // The temporary profile has neither weights nor an OpenShell CLI.
        // A continuous movement watch should start without loading a model.
        let research = |action: &str| -> anyhow::Result<Value> {
            Ok(client
                .post(format!("{url}/api/research"))
                .header("Origin", &url)
                .header("X-EdgeForager", token)
                .json(&json!({"action":action, "previous":"enabled"}))
                .send()?
                .error_for_status()?
                .json::<Value>()?["research"]
                .clone())
        };
        let started = research("start")?;
        let stopped = research("stop")?;
        assert_eq!(started["watching"], true);
        assert_eq!(stopped["mode"], "stopped");
        let id = &m["id"];
        let edited = change(json!({
            "action":"edit","id":id,"revision":m["revision"],
            "name":"My watch","question":"Custom question"
        }))?
        .error_for_status()?
        .json::<Value>()?;
        let paused = change(
            json!({"action":"enable","id":id,"revision":edited["revision"],"enabled":false}),
        )?
        .error_for_status()?
        .json::<Value>()?;
        assert!(setup()?.status.success());
        assert_eq!(roster()?[1], paused);
        assert_eq!(paused["enabled"], false);
        assert_eq!(paused["name"], "My watch");
        change(json!({"action":"delete","id":id,"revision":paused["revision"]}))?
            .error_for_status()?;
        assert!(setup()?.status.success());
        assert_eq!(roster()?.as_array().unwrap().len(), 1);
        return Ok(());
    }
    let mut events = previous.clone();
    events["markets"] = json!(["prediction-markets"]);
    events["extras"] = json!(["event-moves"]);
    events["hacker_news"] = json!(false);
    let result = client
        .post(format!("{url}/api/evidence"))
        .header("Origin", &url)
        .header("X-EdgeForager", token)
        .json(&json!({"question":"Polymarket, gold and AI news", "settings":events, "saved":true}))
        .send()?
        .error_for_status()?
        .json::<Value>()?;
    assert_eq!(result["settings"], events);
    assert_eq!(result["changed"], false);
    assert_eq!(result["needs"]["extras"], json!(["event-moves"]));
    let initial = roster()?;
    assert_eq!(initial.as_array().unwrap().len(), 1);
    assert_eq!(initial[0]["question"], "PRIVATE TEST");
    assert_eq!(initial[0]["enabled"], true);
    let new = change(
        json!({"action":"create","from":"default","revision":initial[0]["revision"],
        "name":"Second","question":"Private metals question","enabled":true}),
    )?
    .error_for_status()?
    .json::<Value>()?;
    assert_eq!(new["enabled"], false);
    let id = &new["id"];
    let renamed = change(json!({"action":"edit","id":id,"revision":new["revision"],
        "name":"Commodities","question":"Track silver"}))?
    .error_for_status()?
    .json::<Value>()?;
    let mut metals = previous.clone();
    metals["markets"] = json!(["commodities"]);
    metals["commodities"] = json!(["SI=F"]);
    metals["interval"] = json!(1800);
    metals["news_interval"] = json!(3600);
    let saved =
        change(json!({"action":"feeds","id":id,"revision":renamed["revision"],"settings":metals}))?
            .error_for_status()?
            .json::<Value>()?;
    assert_eq!(saved["settings"]["interval"], 1800);
    assert_eq!(saved["settings"]["news_interval"], 3600);
    let mut bad_retention = metals.clone();
    bad_retention["retention_days"] = json!(7);
    assert!(
        !change(
            json!({"action":"feeds","id":id,"revision":saved["revision"],"settings":bad_retention})
        )?
        .status()
        .is_success()
    );
    assert!(
        !change(json!({"action":"enable","id":id,"revision":renamed["revision"],"enabled":true}))?
            .status()
            .is_success()
    );
    let active =
        change(json!({"action":"enable","id":id,"revision":saved["revision"],"enabled":true}))?
            .error_for_status()?
            .json::<Value>()?;
    assert_eq!(active["enabled"], true);
    assert_eq!(active["settings"], metals);
    assert_eq!(roster()?, json!([initial[0], active]));
    assert!(
        !change(json!({"action":"delete","id":"default","revision":initial[0]["revision"]}))?
            .status()
            .is_success()
    );
    change(json!({"action":"delete","id":id,"revision":active["revision"]}))?.error_for_status()?;
    assert_eq!(roster()?, initial);
    assert_eq!(fs::read(home.join("profile.json"))?, profile);
    let inferred=change(json!({"action":"create","from":"default","revision":initial[0]["revision"],
        "name":"Infrastructure","suggest_feeds":true,"question":"OpenAI users, CoreWeave loans and Oracle financing news"}))?.error_for_status()?.json::<Value>()?;
    assert_eq!(inferred["settings"]["stocks"], json!(["CRWV", "ORCL"]));
    assert_eq!(inferred["settings"]["markets"], json!(["stocks"]));
    assert_eq!(inferred["settings"]["topics"], json!([]));
    assert_eq!(inferred["settings"]["interval"], previous["interval"]);
    assert_eq!(inferred["enabled"], false);
    change(json!({"action":"delete","id":inferred["id"],"revision":inferred["revision"]}))?
        .error_for_status()?;
    let suggestion=client.post(format!("{url}/api/evidence"))
        .header("Origin",&url)
        .header("X-EdgeForager",token)
        .json(&json!({"question":"Does CPI lead ticker XYZ and gold? private canary","settings":previous}))
        .send()?.error_for_status()?.json::<Value>()?;
    assert_eq!(suggestion["needs"]["stocks"], json!(["XYZ"]));
    assert_eq!(suggestion["needs"]["commodities"], json!(["GC=F"]));
    assert!(!suggestion["settings"].to_string().contains("canary"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path)?)?,
        previous
    );
    let base = format!("{url}/api/reports");
    assert_eq!(client.get(&base).send()?.json::<Value>()?, json!([]));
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
    let index = client.get(&base).send()?.json::<Value>()?;
    assert_eq!(index[0]["id"], "study-demo");
    assert!(!index.to_string().contains("private question"));
    let detail = client
        .get(format!("{base}/study-demo"))
        .send()?
        .json::<Value>()?;
    assert_eq!(detail["question"], "private question");
    assert_eq!(
        detail["report"]["contributions"][0]["text"],
        "<script>test</script>"
    );
    assert_eq!(
        client
            .get(format!("{base}/study-demo/study.json"))
            .send()?
            .status(),
        400
    );
    // Two verdicts on the same block must never share a trace or later quote.
    let state = home.join("state");
    for sub in ["cards", "traces", "memory", "audit"] {
        fs::create_dir_all(state.join(sub))?;
    }
    for id in ["card-first", "card-second"] {
        let card = json!({"card_id":id,"snapshot_id":"same","block":42,"analyst_summary":"<img> private reason","verdict":"REJECT","runtime":{"session_id":id}});
        fs::write(state.join(format!("cards/{id}.json")), card.to_string())?;
    }
    let trace = json!({"card_id":"card-first","session":"card-first","snapshot":{"snapshot_id":"same","block":42},"trace":{"task":"private prompt"}});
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
    let index = client.get(&base).send()?.json::<Value>()?;
    assert_eq!(index.as_array().unwrap().len(), 3);
    assert!(!index.to_string().contains("private"));
    let html = client
        .get(format!("{url}/api/summary"))
        .send()?
        .json::<Value>()?;
    for id in ["card-first", "card-second"] {
        assert!(
            html["html"]
                .as_str()
                .unwrap()
                .contains(&format!("#/reports/{id}"))
        );
    }
    let first = client
        .get(format!("{base}/card-first"))
        .send()?
        .json::<Value>()?;
    let second = client
        .get(format!("{base}/card-second"))
        .send()?
        .json::<Value>()?;
    assert_eq!(first["evidence"], trace);
    assert_eq!(first["delivery"]["sent"], false);
    assert!(first["settlement"].is_null());
    assert!(second["evidence"].is_null() && second["delivery"].is_null());
    assert_eq!(second["settlement"]["outcome_class"], "INELIGIBLE");
    std::os::unix::fs::symlink(
        state.join("cards/card-first.json"),
        state.join("cards/card-link.json"),
    )?;
    for id in [
        "card-link",
        "card-first%2F",
        "card-first.json",
        "card-second/extra",
    ] {
        assert_eq!(client.get(format!("{base}/{id}")).send()?.status(), 400);
    }
    let post = |action: &str, origin: &str, secret: &str| {
        client
            .post(format!("{url}/api/{action}"))
            .header("Origin", origin)
            .header("X-EdgeForager", secret)
            .json(&data)
            .send()
    };
    // Private validation endpoints must use the existing token and origin
    // checks. Editing constraints must leave research and public plans alone.
    assert!(html["settings"].get("min_samples").is_none());
    assert_eq!(post("validation", &url, "")?.status(), 400);
    let validation = format!("{url}/api/validation");
    let history = || {
        client
            .get(&validation)
            .send()?
            .error_for_status()?
            .json::<Value>()
    };
    let before = history()?["mandate"].clone();
    let mut m = before.clone();
    m["min_seconds"] = json!(86400);
    let save = || {
        client
            .post(format!("{validation}/mandate"))
            .header("Origin", &url)
            .header("X-EdgeForager", token)
            .json(&json!({"previous":before,"mandate":m}))
            .send()
    };
    assert_eq!(save()?.status(), 200);
    assert_eq!(save()?.status(), 400);
    let run = |idea: Value| {
        client.post(&validation).header("Origin",&url).header("X-EdgeForager",token)
        .json(&json!({"idea":idea,"holdout_from":"2026-12-05T00:45:00Z","as_of":"2026-12-05T00:47:00Z","offline":true})).send()
    };
    assert_eq!(run(json!({"name":"bad","score":99}))?.status(), 400);
    let accepted = run(json!({"name":"small","horizon_seconds":60}))?
        .error_for_status()?
        .json::<Value>()?;
    let start = Instant::now();
    loop {
        let response = history()?;
        let item = &response["runs"][0];
        assert_eq!(item["id"], accepted["id"]);
        if item["status"] != "RUNNING" {
            assert_eq!(item["status"], "OUTSIDE_MANDATE");
            assert_eq!(item["mode"], "host-only");
            assert_eq!(item["frozen"]["case"]["mandate"], m);
            assert!(!item.to_string().contains("PRIVATE TEST"));
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(post("collection", &url, "")?.status(), 400);
    assert_eq!(
        post("collection", "http://example.invalid", token)?.status(),
        400
    );
    let preview = post("preview", &url, token)?
        .error_for_status()?
        .json::<Value>()?;
    assert_eq!(preview["plan"]["stocks"], settings["stocks"]);
    assert!(!preview.to_string().contains("PRIVATE"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path)?)?,
        previous
    );
    post("collection", &url, token)?.error_for_status()?;
    assert_eq!(post("collection", &url, token)?.status(), 400);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path)?)?,
        settings
    );
    assert_eq!(fs::read(home.join("profile.json"))?, profile);
    // Use synthetic OpenClaw preferences. PATH is empty and this test never
    // contacts a bot. The dashboard token alone cannot change alert settings.
    fs::create_dir_all(home.join(".openclaw"))?;
    let config = home.join(".openclaw/openclaw.json");
    fs::write(
        &config,
        r#"{"commands":{"ownerAllowFrom":["telegram:12345678"]},"channels":{"telegram":{"dmPolicy":"allowlist","allowFrom":["12345678"]}}}"#,
    )?;
    let mut p: Value = serde_json::from_slice(&profile)?;
    p["notifications"] =
        json!({"mode":"openclaw-channel","channel":"telegram","target":"12345678"});
    fs::write(home.join("profile.json"), p.to_string())?;
    let alerts = format!("{url}/api/alerts");
    let status = || {
        client
            .get(&alerts)
            .send()?
            .error_for_status()?
            .json::<Value>()
    };
    let current = status()?;
    assert_eq!(current["authorized"], true);
    assert!(!current.to_string().contains("12345678"));
    let save_alerts = |payload: &Value| {
        client
            .post(&alerts)
            .header("Origin", &url)
            .header("X-EdgeForager", token)
            .json(payload)
            .send()
    };
    let mut change = json!({"delivery":"daily","private":true,"min_score":81,"cooldown_seconds":1200,
        "revision":current["revision"],"code":"wrong"});
    assert_eq!(save_alerts(&change)?.status(), 400);
    let issue = || -> anyhow::Result<Value> {
        let key = cli().args(["alerts", "code"]).output()?;
        assert!(key.status.success());
        Ok(json!(String::from_utf8(key.stdout)?.trim()))
    };
    change["code"] = issue()?;
    let mut unsafe_change = change.clone();
    unsafe_change["target"] = json!("98765432");
    assert_eq!(save_alerts(&unsafe_change)?.status(), 400);
    let saved = save_alerts(&change)?.error_for_status()?.json::<Value>()?;
    assert_eq!(saved["delivery"], "daily");
    change["revision"] = saved["revision"].clone();
    assert_eq!(save_alerts(&change)?.status(), 400);
    change["code"] = issue()?;
    let file = home.join("alert-code.json");
    let mut key: Value = serde_json::from_slice(&fs::read(&file)?)?;
    key["expires"] = json!(1);
    fs::write(file, key.to_string())?;
    assert_eq!(save_alerts(&change)?.status(), 400);
    fs::remove_file(config)?;
    assert_eq!(status()?["authorized"], false);
    assert!(!cli().args(["alerts", "test"]).output()?.status.success());
    Ok(())
}
