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
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_edgeforager"));
        cmd.env("EDGEFORAGER_HOME", home).env("PATH", "");
        cmd
    };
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
    for asset in [
        "logo.svg",
        "favicon.svg",
        "mo-solo.png",
        "Inter.woff2",
        "Mono.woff2",
        "Source.woff2",
        "style.css",
        "app.js",
        "timeline.js",
        "reports.js",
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
    Ok(())
}
