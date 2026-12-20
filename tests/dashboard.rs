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
