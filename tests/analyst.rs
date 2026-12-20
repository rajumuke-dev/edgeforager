//! Verify the native guest, OpenClaw and a deterministic loopback model together.
//! Run with cargo test --release --test analyst -- --ignored on an OpenShell host.
use serde_json::{Value as V, json};
use std::{fs, path::Path, process::Command, time::Duration};
use tiny_http::{Header, Method, Response, Server};

fn command(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .env("EDGEFORAGER_HOME", home)
        .env("EDGEFORAGER_ROOT", env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn local_endpoint_cannot_redefine_builtin_or_route_to_cloud() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("models.local.json");
    let base = json!({"role":"chat","backend":"external-openai","display_name":"synthetic","alias":"offline","base_url":"http://localhost:8000","context_window":32768,"api_key":"must-not-leak"});
    for (key, url, valid) in [
        ("desk", "http://127.0.0.1:8000", true),
        ("bedrock-oss-20b", "http://localhost:8000", false),
        ("desk", "http://localhost:8000@invalid.example", false),
    ] {
        let mut item = base.clone();
        item["base_url"] = json!(url);
        fs::write(&path, json!({(key):item}).to_string()).unwrap();
        let result = command(dir.path(), &["models", "list"]);
        assert_eq!(result.status.success(), valid);
        for stream in [result.stdout, result.stderr] {
            assert!(!String::from_utf8_lossy(&stream).contains("must-not-leak"));
        }
    }
}

fn fixture(server: Server) {
    // First ask OpenClaw to execute the read-only Rust check. Then cite the
    // snapshot identifier from that actual tool result in a synthetic verdict.
    let re = regex::Regex::new("base-dex-66205625-[a-f0-9]{8}").unwrap();
    for turn in 0..2 {
        let health = server
            .recv_timeout(Duration::from_secs(120))
            .unwrap()
            .expect("missing model health request");
        assert_eq!(health.method(), &Method::Get);
        assert_eq!(health.url(), "/v1/models");
        health
            .respond(Response::from_string(r#"{"data":[{"id":"offline"}]}"#))
            .unwrap();
        let mut req = server
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .expect("missing chat request");
        assert_eq!(req.method(), &Method::Post);
        assert_eq!(req.url(), "/v1/chat/completions");
        assert!(req.headers().iter().any(
            |h| h.field.equiv("Authorization") && h.value.as_str() == "Bearer host-only-marker"
        ));
        let data: V = serde_json::from_reader(req.as_reader()).unwrap();
        assert_eq!(data["model"], "offline");
        assert!(!data.to_string().contains("host-only-marker"));
        let (delta, finish) = if turn == 1 {
            let tool = data["messages"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["role"] == "tool")
                .unwrap()
                .to_string();
            assert!(tool.contains("edgeforager_review_allowed"));
            let id = re.find(&tool).unwrap().as_str();
            let text=json!({"snapshot_id":id,"block":66205625,"verdict":"REJECT","summary":"Synthetic result"}).to_string();
            (json!({"role":"assistant","content":text}), "stop")
        } else {
            let args = json!({"command":"/sandbox/agent agent-worker tools --limits"}).to_string();
            (
                json!({"role":"assistant","tool_calls":[{"index":0,"id":"call_abc","type":"function","function":{"name":"exec","arguments":args}}]}),
                "tool_calls",
            )
        };
        let chunk = |delta: V, finish: V| json!({"id":"cmpl-123","object":"chat.completion.chunk","created":1750000000,"model":"offline","choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
        let raw = format!(
            "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            chunk(delta, V::Null),
            chunk(json!({}), json!(finish))
        );
        req.respond(
            Response::from_string(raw)
                .with_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap()),
        )
        .unwrap();
    }
}

#[test]
#[ignore = "requires an active OpenShell gateway and the OpenClaw image"]
fn guest_and_host_checks_agree_on_archive_with_loopback_model() {
    let server = Server::http(("127.0.0.1", 0)).unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let catalog = json!({"fake":{"role":"chat","backend":"external-openai","display_name":"synthetic","alias":"offline","base_url":format!("http://127.0.0.1:{port}"),"api_key":"host-only-marker","context_window":32768}});
    fs::write(home.join("models.local.json"), catalog.to_string()).unwrap();
    let setup = command(
        home,
        &[
            "setup",
            "--non-interactive",
            "--model",
            "fake",
            "--markets",
            "crypto",
            "--no-decision-model",
        ],
    );
    assert!(setup.status.success(), "{setup:?}");
    let handle = std::thread::spawn(move || fixture(server));
    let run = command(
        home,
        &["run", "--asset-class", "crypto", "--block", "66205625"],
    );
    assert!(run.status.success(), "{run:?}");
    handle.join().unwrap();
    let file = fs::read_dir(home.join("state/cards"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let card: V = serde_json::from_reader(fs::File::open(file.path()).unwrap()).unwrap();
    assert_eq!(card["sandbox_checks_matched"], true);
    assert!(
        card["validator_sandbox"]
            .as_str()
            .unwrap()
            .starts_with("ef-c-")
    );
    assert!(
        card["runtime"]["sandbox"]
            .as_str()
            .unwrap()
            .starts_with("ef-b-")
    );
    assert_ne!(card["validator_sandbox"], card["runtime"]["sandbox"]);
    assert_eq!(card["rejected_by_validator"], false);
    assert_eq!(card["runtime"]["limits_result_seen"], true);
    assert_eq!(card["runtime"]["agent_runtime"], "openshell-b");
    assert_eq!(card["runtime"]["fallback_used"], false);
    let saved: V = serde_json::from_reader(
        fs::File::open(home.join("state/traces").join(file.file_name())).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["card_id"], card["card_id"]);
    assert_eq!(saved["trace"]["requests"].as_array().unwrap().len(), 2);
    let tool = &saved["trace"]["requests"][1]["tools"][0];
    assert_eq!(tool["operations"], json!(["--limits"]));
    assert_eq!(tool["limits"]["review_allowed"], true);
    assert!(!saved.to_string().contains("host-only-marker"));
    let log = fs::read_to_string(home.join("state/audit/broker_meta.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 2);
    for marker in [
        "host-only-marker",
        "edgeforager_review_allowed",
        "Synthetic result",
    ] {
        assert!(!log.contains(marker));
    }
}
