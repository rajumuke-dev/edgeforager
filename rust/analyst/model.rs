//! Only the host selects an endpoint, obtains credentials, or starts model processes.
use super::{clean, resources::Guard};
use crate::{home, read_json, root, state};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::{Value as V, json};
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

mod gpu;
pub use gpu::gpu_model;

fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(s) => env::home_dir().unwrap_or_default().join(s),
        None => PathBuf::from(path),
    }
}
fn parts(path: &Path) -> Result<Vec<PathBuf>> {
    static SHARD_RE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"^(.+)-00001-of-([0-9]{5})\.gguf$").unwrap());
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("Invalid model path")?;
    let Some(m) = SHARD_RE.captures(name) else {
        return Ok(vec![path.to_path_buf()]);
    };
    let total = m[2].parse::<usize>()?;
    ensure!(total > 0, "Invalid GGUF shard count");
    Ok((1..=total)
        .map(|i| path.with_file_name(format!("{}-{i:05}-of-{total:05}.gguf", &m[1])))
        .collect())
}
fn local_origin(url: &str) -> Result<String> {
    static LOCAL_ORIGIN_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"^http://(?:127\.0\.0\.1|localhost):([0-9]{1,5})/?$").unwrap()
    });
    let port = LOCAL_ORIGIN_RE
        .captures(url)
        .and_then(|c| c[1].parse::<u16>().ok())
        .filter(|&p| p > 0)
        .context("Expected http://127.0.0.1:PORT")?;
    Ok(format!("http://127.0.0.1:{port}"))
}

fn catalog() -> Result<V> {
    let mut models = read_json(root().join("config/models.json"))?["models"].take();
    let custom = home().join("models.local.json");
    if custom.try_exists()? {
        let entries = read_json(custom)?;
        for (id, item) in entries
            .as_object()
            .context("Expected a models.local.json object")?
        {
            ensure!(
                !id.trim().is_empty()
                    && models.get(id).is_none()
                    && item["backend"] == "external-openai"
                    && item["role"] == "chat"
                    && item["context_window"].as_u64().is_some_and(|n| n > 0)
                    && ["display_name", "alias", "base_url"]
                        .iter()
                        .all(|k| item[k].as_str().is_some_and(|s| !s.trim().is_empty())),
                "Invalid or duplicate local endpoint"
            );
            let url = local_origin(
                item["base_url"]
                    .as_str()
                    .context("Missing local model base_url")?,
            )?;
            models[id] = item.clone();
            models[id]["base_url"] = json!(url);
        }
    }
    let gpu_path = home().join("gpu-model.json");
    if gpu_path.try_exists()? {
        let path = read_json(gpu_path)?;
        ensure!(models.get(gpu::ID).is_none(), "Duplicate GPU model ID");
        models[gpu::ID] = gpu::gguf_spec(Path::new(path.as_str().context("Expected a GGUF path")?));
    }
    for (id, m) in models.as_object_mut().context("Expected a model catalog")? {
        m["id"] = json!(id);
        m["installed"] = json!(false);
        m["resolved_path"] = V::Null;
        if let Some(path) = m["model_path"].as_str() {
            let path = expand(path);
            m["installed"] = json!(if m["backend"] == "transformers-decision" {
                path.is_dir()
            } else {
                parts(&path)?
                    .iter()
                    .all(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
            });
            m["resolved_path"] = json!(path);
        }
    }
    Ok(models)
}
pub fn models() -> Result<V> {
    let mut all = catalog()?;
    for item in all
        .as_object_mut()
        .context("Expected a model catalog")?
        .values_mut()
    {
        let map = item.as_object_mut().context("Invalid model")?;
        map.retain(|k, _| {
            matches!(
                k.as_str(),
                "id" | "backend"
                    | "role"
                    | "alias"
                    | "display_name"
                    | "notes"
                    | "installed"
                    | "resolved_path"
                    | "context_window"
                    | "model_path"
                    | "base_url"
            )
        });
    }
    Ok(all)
}
pub fn model_reserve_bytes(spec: &V) -> Result<u64> {
    if matches!(
        spec["backend"].as_str(),
        Some("external-openai" | "bedrock")
    ) {
        return Ok(0);
    }
    let path = Path::new(
        spec["resolved_path"]
            .as_str()
            .context("Missing model path")?,
    );
    let mut total = 4u64 << 30;
    for p in parts(path)? {
        let info = p
            .metadata()
            .with_context(|| format!("Missing model shard {}", p.display()))?;
        ensure!(info.is_file() && info.len() > 0, "Incomplete model weights");
        total = total
            .checked_add(info.len())
            .context("Invalid model size")?;
    }
    Ok(total)
}
fn region_ok(region: &str) -> bool {
    static REGION_RE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new("^[a-z]{2}-[a-z]+-[1-9][0-9]?$").unwrap());
    !region.starts_with("cn-") && REGION_RE.is_match(region)
}
fn selected(model: &str, region: Option<&str>) -> Result<V> {
    let mut spec = catalog()?[model].take();
    ensure!(
        spec["role"] == "chat",
        "Select a chat model from models list"
    );
    if spec["backend"] == "bedrock" {
        ensure!(
            region.is_some_and(region_ok),
            "Pass --bedrock-region REGION to allow sending private prompts, portfolio and tool results to AWS. Charges may apply."
        );
        spec["region"] = json!(region);
    } else {
        ensure!(
            region.is_none(),
            "--bedrock-region requires a Bedrock model"
        );
    }
    Ok(spec)
}
pub fn validate_route(model: &str, region: Option<&str>) -> Result<()> {
    selected(model, region).map(|_| ())
}

fn key_file(path: &Path) -> Result<String> {
    let file = fs::File::open(path)?;
    let m = file.metadata()?;
    // SAFETY: getuid has no preconditions.
    ensure!(
        m.is_file()
            && m.uid() == unsafe { libc::getuid() }
            && m.mode() & 0o077 == 0
            && m.len() <= 4097,
        "Model key must be an owner-only regular file"
    );
    let mut key = String::new();
    file.take(4097).read_to_string(&mut key)?;
    let key = key.trim();
    ensure!(
        !key.is_empty() && key.len() <= 4096 && !key.chars().any(char::is_control),
        "Invalid model key"
    );
    Ok(key.to_owned())
}
pub(super) fn direct() -> Result<Client> {
    crate::init_tls();
    Ok(Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .build()?)
}
struct CachedAwsCreds {
    env_key: [Option<String>; 6],
    access_key: String,
    secret_key: String,
    session_token: Option<String>,
    expires_at: Instant,
}
fn aws_env_key() -> [Option<String>; 6] {
    [
        env::var("AWS_PROFILE").ok(),
        env::var("AWS_ACCESS_KEY_ID").ok(),
        env::var("AWS_SECRET_ACCESS_KEY").ok(),
        env::var("AWS_SESSION_TOKEN").ok(),
        env::var("AWS_CONFIG_FILE").ok(),
        env::var("AWS_SHARED_CREDENTIALS_FILE").ok(),
    ]
}
fn aws_credentials() -> Result<aws_credential_types::Credentials> {
    static CACHE: std::sync::Mutex<Option<CachedAwsCreds>> = std::sync::Mutex::new(None);
    let env_key = aws_env_key();
    {
        let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = guard.as_ref()
            && c.env_key == env_key
            && Instant::now() < c.expires_at
        {
            return Ok(aws_credential_types::Credentials::new(
                c.access_key.clone(),
                c.secret_key.clone(),
                c.session_token.clone(),
                None,
                "AWS CLI",
            ));
        }
    }
    let output = Command::new("timeout")
        .args([
            "15",
            "aws",
            "configure",
            "export-credentials",
            "--format",
            "process",
        ])
        .env("AWS_PAGER", "")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .context("Install AWS CLI v2 for Bedrock")?;
    ensure!(
        output.status.success(),
        "AWS credentials unavailable. Check the instance role or AWS_PROFILE. For SSO, run aws sso login --profile YOUR_PROFILE, then retry."
    );
    let keys: V = serde_json::from_slice(&output.stdout)
        .ok()
        .context("Invalid AWS credentials")?;
    let get = |k: &str| keys[k].as_str().context("Missing AWS credentials");
    let access_key = get("AccessKeyId")?.to_owned();
    let secret_key = get("SecretAccessKey")?.to_owned();
    let session_token = keys["SessionToken"].as_str().map(String::from);
    let ttl = keys["Expiration"]
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|exp| {
            let secs = exp
                .timestamp()
                .saturating_sub(chrono::Utc::now().timestamp())
                .saturating_sub(60);
            Duration::from_secs(secs.clamp(0, 300) as u64)
        })
        .unwrap_or(Duration::from_secs(120));
    if !ttl.is_zero() {
        *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedAwsCreds {
            env_key,
            access_key: access_key.clone(),
            secret_key: secret_key.clone(),
            session_token: session_token.clone(),
            expires_at: Instant::now() + ttl,
        });
    }
    Ok(aws_credential_types::Credentials::new(
        access_key,
        secret_key,
        session_token,
        None,
        "AWS CLI",
    ))
}
// Cache AWS CLI credentials briefly until near expiration (max 5 min),
// invalidated on env changes; prompts never appear in argv or the environment.
fn bedrock(client: &Client, region: &str, body: &[u8]) -> Result<RequestBuilder> {
    use aws_sigv4::{
        http_request::{SignableBody, SignableRequest, SigningSettings, sign},
        sign::v4,
    };
    ensure!(region_ok(region), "Invalid Bedrock region");
    let id = aws_credentials()?.into();
    let url = format!("https://bedrock-runtime.{region}.amazonaws.com/openai/v1/chat/completions");
    let params = v4::SigningParams::builder()
        .identity(&id)
        .region(region)
        .name("bedrock")
        .time(std::time::SystemTime::now())
        .settings(SigningSettings::default())
        .build()?
        .into();
    let headers = [("content-type", "application/json")];
    let req = SignableRequest::new("POST", &url, headers.into_iter(), SignableBody::Bytes(body))?;
    let (instructions, _) = sign(req, &params)?.into_parts();
    let mut request = client.post(&url).header("content-type", "application/json");
    for (name, value) in instructions.headers() {
        request = request.header(name, value);
    }
    Ok(request)
}

// Ergo counts reasoning against the completion budget. Use the documented
// Chat Completions fields for both the synthetic probe and OpenClaw requests.
fn prepare_chat(spec: &V, data: &mut V) {
    data["model"] = spec["alias"].clone();
    if spec["backend"] == "bedrock" && spec["alias"] == "global.amazon.ergo-1.0" {
        data.as_object_mut().unwrap().remove("max_tokens");
        data["max_completion_tokens"] = spec["max_tokens"].clone();
        data["reasoning_effort"] = json!("low");
    }
}

pub fn llama_server() -> Result<PathBuf> {
    if let Ok(value) = env::var("EDGEFORAGER_LLAMA_SERVER") {
        return Ok(expand(&value));
    }
    let cfg = read_json(root().join("config/models.json"))?;
    let path = expand(
        cfg["llama_server_bin"]
            .as_str()
            .context("Missing llama-server path")?,
    );
    Ok(if path.is_file() {
        path
    } else {
        "llama-server".into()
    })
}

pub(super) struct Model {
    pub spec: V,
    client: Client,
    origin: String,
    key: String,
    guard: Option<Guard>,
    study: bool,
}
impl Model {
    pub fn verify_shutdown(mut self) -> Result<()> {
        ensure!(
            self.spec["backend"] == "llama-server",
            "The stop check requires a managed local llama-server"
        );
        self.health()?;
        drop(self.guard.take());
        ensure!(self.health().is_err(), "Local model endpoint still running");
        ensure!(
            self.chat(
                json!({"messages":[{"role":"user","content":"offline check"}]}),
                Duration::from_secs(3)
            )
            .is_err(),
            "Unexpected inference after managed model shutdown"
        );
        Ok(())
    }
    pub fn new(id: &str, region: Option<&str>, study: bool) -> Result<Self> {
        ensure!(!crate::stopping(), "Inference cancelled");
        Self::launch(selected(id, region)?, study)
    }
    fn launch(spec: V, study: bool) -> Result<Self> {
        let mut model = Self {
            spec,
            client: direct()?,
            origin: String::new(),
            key: String::new(),
            guard: None,
            study,
        };
        if model.spec["backend"] == "bedrock" {
            ensure!(!study, "Research requires local inference");
            return Ok(model);
        }
        let spec = &model.spec;
        let guard = Guard::new(model_reserve_bytes(spec)?)?;
        if spec["backend"] == "external-openai" {
            model.origin =
                local_origin(spec["base_url"].as_str().context("Endpoint URL required")?)?;
            model.key = match spec["api_key_file"].as_str() {
                Some(path) => key_file(&expand(path))?,
                None => spec["api_key"].as_str().unwrap_or("local").to_owned(),
            };
        } else {
            ensure!(
                spec["backend"] == "llama-server" && spec["installed"] == true,
                "Expected installed llama-server model"
            );
            let executable = llama_server()?;
            // Reserve an unused loopback port until launch. Never attach to a
            // pre-existing service that happens to use a historical port.
            let reservation = std::net::TcpListener::bind(("127.0.0.1", 0))?;
            let port = reservation.local_addr()?.port().to_string();
            model.origin = format!("http://127.0.0.1:{port}");
            model.key = hex::encode(rand::random::<[u8; 24]>());
            let mut args: Vec<String> = serde_json::from_value(spec["extra_args"].clone())?;
            // The relay serves one model request at a time. Give its single slot
            // the same context window we advertise to the guest.
            single_slot(&mut args)?;
            let mut command = clean(executable.to_str().context("Invalid llama-server path")?);
            command
                .args([
                    "--host",
                    "127.0.0.1",
                    "--port",
                    &port,
                    "--offline",
                    "--no-webui",
                    "--alias",
                    spec["alias"].as_str().context("Missing model alias")?,
                    "--model",
                    spec["resolved_path"].as_str().context("Missing weights")?,
                    "-c",
                    &spec["context_window"].to_string(),
                    "--api-key",
                    &model.key,
                    "--log-disable",
                ])
                .args(args)
                .env("OPENBLAS_NUM_THREADS", "1")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::null());
            drop(reservation);
            let proc = command.spawn().context("Start llama-server")?;
            guard.attach(proc)?;
            let deadline = Instant::now() + Duration::from_secs(120);
            loop {
                guard.check()?;
                if model.health().is_ok() {
                    break;
                }
                ensure!(Instant::now() < deadline, "Local model startup timed out");
                thread::sleep(Duration::from_millis(500));
            }
        }
        model.guard = Some(guard);
        Ok(model)
    }

    pub fn check(&self) -> Result<()> {
        ensure!(!crate::stopping(), "Inference cancelled");
        if let Some(g) = &self.guard {
            g.check()?;
        }
        Ok(())
    }
    fn health(&self) -> Result<()> {
        self.check()?;
        let res = self
            .client
            .get(format!("{}/v1/models", self.origin))
            .bearer_auth(&self.key)
            .timeout(Duration::from_secs(2))
            .send()?;
        ensure!(res.status() == 200, "Model unavailable or redirected");
        let reply: V = serde_json::from_reader(res.take(1 << 20))?;
        ensure!(
            reply["data"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["id"] == self.spec["alias"])),
            "Local model identity mismatch"
        );
        Ok(())
    }
    pub fn provider(&self) -> &'static str {
        if self.spec["backend"] == "bedrock" {
            "edgeforager-bedrock"
        } else {
            "edgeforager-local"
        }
    }
    pub fn chat(&self, mut data: V, timeout: Duration) -> Result<(bool, Vec<u8>)> {
        // Waiting for scan priority consumes the guest's remaining turn.
        let deadline = Instant::now() + timeout;
        self.check()?;
        prepare_chat(&self.spec, &mut data);
        let body = serde_json::to_vec(&data)?;
        if self.study {
            yield_to_scans(deadline)?;
            self.check()?;
        }
        let start = Instant::now();
        let result = (|| {
            let request = if let Some(region) = self.spec["region"].as_str() {
                bedrock(&self.client, region, &body)?
            } else {
                self.health()?;
                self.client
                    .post(format!("{}/v1/chat/completions", self.origin))
                    .header("content-type", "application/json")
                    .bearer_auth(&self.key)
            };
            let response = request
                .timeout(
                    deadline
                        .checked_duration_since(Instant::now())
                        .context("Turn timed out")?,
                )
                .body(body)
                .send()
                .ok()
                .context("Inference failed, fallback disabled")?;
            if response.status() != 200 {
                // Do not put provider error text (which may echo private prompts)
                // into logs. Only report a recognized error category.
                let status = response.status().as_u16();
                let mut detail = String::new();
                let _ = response.take(8192).read_to_string(&mut detail);
                let detail = detail.to_ascii_lowercase();
                if [
                    "context size",
                    "context length",
                    "context_length",
                    "exceed_context",
                ]
                .iter()
                .any(|s| detail.contains(s))
                {
                    anyhow::bail!(
                        "Model context window exceeded. Reduce the number of instruments or use a larger context window."
                    );
                }
                if self.spec["backend"] == "bedrock" {
                    match status {
                        401 | 403 => bail!(
                            "Bedrock HTTP {status}. Check AWS identity, model access and permissions for streaming inference and cross-region routing."
                        ),
                        429 => bail!("Bedrock HTTP 429. Check model quotas and retry later."),
                        _ => {}
                    }
                }
                anyhow::bail!("Model returned HTTP {status}");
            }
            let sse = response
                .headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .is_some_and(|s| {
                    s.split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .eq_ignore_ascii_case("text/event-stream")
                });
            let mut raw = vec![];
            response.take(16 * 1024 * 1024 + 1).read_to_end(&mut raw)?;
            ensure!(raw.len() <= 16 * 1024 * 1024, "Oversized model response");
            if sse {
                ensure!(completed(&raw), "Incomplete model stream");
            } else {
                ensure!(
                    serde_json::from_slice::<V>(&raw).is_ok_and(|r| r["choices"].is_array()),
                    "Invalid model response"
                );
            }
            self.check()?;
            Ok((sse, raw))
        })();
        let dir = state().join("audit");
        fs::create_dir_all(&dir)?;
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(dir.join("broker_meta.jsonl"))?;
        writeln!(
            file,
            "{}",
            json!({"ts":crate::now(),"path":"/v1/chat/completions","model_id":self.spec["id"],"status":if result.is_ok(){200}else{503},"latency_ms":start.elapsed().as_millis()})
        )?;
        result
    }
}
fn single_slot(args: &mut Vec<String>) -> Result<()> {
    if let Some(i) = args.iter().position(|v| v == "--parallel" || v == "-np") {
        *args.get_mut(i + 1).context("Invalid --parallel")? = "1".into();
    } else if let Some(arg) = args.iter_mut().find(|v| v.starts_with("--parallel=")) {
        *arg = "--parallel=1".into();
    } else {
        args.extend(["--parallel".into(), "1".into()]);
    }
    Ok(())
}

#[test]
fn one_complete_context_per_relay() {
    for mut args in [vec![], vec!["--parallel".into(), "2".into()]] {
        single_slot(&mut args).unwrap();
        assert_eq!(args, ["--parallel", "1"]);
    }
    assert!(single_slot(&mut vec!["--parallel".into()]).is_err());
}

fn completed(raw: &[u8]) -> bool {
    std::str::from_utf8(raw).is_ok_and(|s| {
        s.lines()
            .rev()
            .find(|s| !s.trim().is_empty())
            .and_then(|s| s.strip_prefix("data:"))
            .is_some_and(|s| s.trim() == "[DONE]")
    })
}
pub(super) fn yield_to_scans(until: Instant) -> Result<()> {
    fs::create_dir_all(state())?;
    let lock = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(state().join("scan-priority.lock"))?;
    loop {
        ensure!(!crate::stopping(), "Study cancelled");
        match lock.try_lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < until => {
                thread::sleep(Duration::from_millis(500))
            }
            _ => bail!("Research deferred for an active scan"),
        }
    }
}
pub fn probe(model: &str, region: &str) -> Result<V> {
    let client = Model::new(model, Some(region), false)?;
    tool_probe(&client)?;
    Ok(json!({"model_id":model,"region":region,"tool_call_verified":true}))
}
fn tool_probe(client: &Model) -> Result<()> {
    let body = json!({"messages":[{"role":"user","content":"Call the check tool once with value 42. Do not answer in prose."}],
 "tools":[{"type":"function","function":{"name":"check","description":"Check a number","parameters":{"type":"object","properties":{"value":{"type":"integer"}},"required":["value"]}}}],
 "max_tokens":512,"stream":true});
    let (stream, bytes) = client.chat(body, Duration::from_secs(150))?;
    ensure!(stream, "Expected a streamed tool call");
    let (mut name, mut args) = (String::new(), String::new());
    for line in std::str::from_utf8(&bytes)?
        .lines()
        .filter_map(|line| line.strip_prefix("data:").map(str::trim))
    {
        if line == "[DONE]" {
            break;
        }
        let chunk: V = serde_json::from_str(line)?;
        for choice in chunk["choices"].as_array().into_iter().flatten() {
            for part in choice["delta"]["tool_calls"]
                .as_array()
                .into_iter()
                .flatten()
            {
                name.push_str(part["function"]["name"].as_str().unwrap_or(""));
                args.push_str(part["function"]["arguments"].as_str().unwrap_or(""));
            }
        }
    }
    ensure!(
        name == "check" && serde_json::from_str::<V>(&args).ok() == Some(json!({"value":42})),
        "The model did not return the expected tool call"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ergo_uses_global_profile_only_with_explicit_region() {
        assert!(selected("bedrock-ergo", None).is_err());
        let spec = selected("bedrock-ergo", Some("eu-west-1")).unwrap();
        let mut request =
            json!({"max_tokens":512,"stream":true,"reasoning_effort":"none","tools":[]});
        prepare_chat(&spec, &mut request);
        assert_eq!(
            request,
            json!({"model":"global.amazon.ergo-1.0","stream":true,"tools":[],"max_completion_tokens":8192,"reasoning_effort":"low"})
        );
        let mut original = json!({"max_tokens":512});
        prepare_chat(
            &selected("bedrock-oss-20b", Some("eu-west-1")).unwrap(),
            &mut original,
        );
        assert_eq!(
            original,
            json!({"model":"openai.gpt-oss-20b-1:0","max_tokens":512})
        );
    }

    #[test]
    fn refusal_to_follow_a_local_model_redirect() {
        use tiny_http::{Header, Response, Server};
        let endpoint = Server::http(("127.0.0.1", 0)).unwrap();
        let observer = Server::http(("127.0.0.1", 0)).unwrap();
        let location = format!("http://{}/unexpected", observer.server_addr());
        let url = format!("http://{}/v1/chat/completions", endpoint.server_addr());
        let serve = thread::spawn(move || {
            let req = endpoint
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap();
            req.respond(
                Response::empty(307).with_header(Header::from_bytes("Location", location).unwrap()),
            )
            .unwrap();
        });
        let res = direct()
            .unwrap()
            .post(url)
            .timeout(Duration::from_secs(2))
            .bearer_auth("test")
            .body("synthetic")
            .send()
            .unwrap();
        serve.join().unwrap();
        assert_eq!(res.status(), 307);
        assert!(observer.try_recv().unwrap().is_none());
    }
    #[test]
    fn pin_loopback_and_region() {
        assert_eq!(
            local_origin("http://localhost:139/").unwrap(),
            "http://127.0.0.1:139"
        );
        for url in [
            "http://localhost:1@invalid",
            "https://localhost:1",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:0",
            "http://localhost:8000/path",
        ] {
            assert!(local_origin(url).is_err());
        }
        assert!(region_ok("eu-west-1"));
        for r in ["us-west-2.invalid", "eu-west-1/path", "cn-east-1", ""] {
            assert!(!region_ok(r));
        }
    }
    #[test]
    fn reject_partial_and_missing_shards() {
        assert!(!completed(b"data: {}\n\n"));
        assert!(completed(b"data: {}\n\ndata: [DONE]\n\n"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model-00001-of-00002.gguf");
        fs::write(&path, [1]).unwrap();
        let spec = json!({"resolved_path":path,"backend":"llama-server"});
        assert!(model_reserve_bytes(&spec).is_err());
        fs::write(dir.path().join("model-00002-of-00002.gguf"), [1]).unwrap();
        assert_eq!(model_reserve_bytes(&spec).unwrap(), (4u64 << 30) + 2);
    }
}
