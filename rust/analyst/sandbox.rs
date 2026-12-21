use super::*;
use crate::{guest_binary, root};
use std::{io::BufReader, process::Child};
use wait_timeout::ChildExt;

#[derive(Debug)]
pub(crate) struct StudyWindowEnded;

impl std::fmt::Display for StudyWindowEnded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Research time exhausted")
    }
}

impl std::error::Error for StudyWindowEnded {}

// Setup and turn budgets are rounded down separately. The broker can run out
// of time just before the scheduler's absolute deadline.
fn chat_budget(role: &str, limit: Duration, elapsed: Duration) -> Result<Duration> {
    let left = limit.saturating_sub(elapsed);
    if role == "research" && left <= Duration::from_secs(5) {
        return Err(StudyWindowEnded.into());
    }
    ensure!(!left.is_zero(), "Agent timed out");
    Ok(left)
}

fn openshell(seconds: u64) -> Command {
    let mut cmd = clean("timeout");
    cmd.args(["--kill-after=5", &seconds.to_string(), "openshell"]);
    cmd
}
fn shell(args: &[&str]) -> Result<Vec<u8>> {
    ensure!(
        args.get(1) == Some(&"delete") || !crate::stopping(),
        "Analysis cancelled"
    );
    let out = openshell(90)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("Start OpenShell")?;
    ensure!(
        out.status.success(),
        "OpenShell {} {} failed ({})",
        args[0],
        args[1],
        out.status
    );
    Ok(out.stdout)
}
fn policy_ok(p: &V, name: &str) -> bool {
    p["sandbox"] == name
        && p["status"] == "effective"
        && p["policy"]["version"] == 1
        && p["policy"]
            .get("network_policies")
            .is_none_or(|net| net.as_object().is_some_and(|m| m.is_empty()))
}

pub(super) struct Sandbox {
    pub name: String,
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        if !self.name.is_empty() && shell(&["sandbox", "delete", &self.name]).is_err() {
            eprintln!("Check cleanup of OpenShell sandbox {}", self.name);
        }
    }
}
impl Sandbox {
    pub fn create() -> Result<Self> {
        Self::launch("b")
    }
    pub fn validator() -> Result<Self> {
        Self::launch("c")
    }
    fn launch(role: &str) -> Result<Self> {
        let name = format!("ef-{role}-{}", hex::encode(rand::random::<[u8; 7]>()));
        let policy = root().join("policies/agent.yaml");
        let out = openshell(360)
            .args([
                "sandbox",
                "create",
                "--name",
                &name,
                "--from",
                "ghcr.io/openclaw/openclaw:2026.12.16",
                "--policy",
            ])
            .arg(policy)
            .args([
                "--no-auto-providers",
                "--detach",
                "--no-keep",
                "--",
                "sleep",
                "3600",
            ])
            .stdin(Stdio::null())
            .output()?;
        // A timeout may mean the gateway already created our unique sandbox. An
        // explicit rejection may mean the name belongs to someone else.
        if !out.status.success() && !matches!(out.status.code(), None | Some(124 | 137)) {
            bail!("OpenShell creation rejected ({})", out.status);
        }
        let sb = Sandbox { name };
        ensure!(out.status.success(), "OpenShell creation timed out");
        let status: V = serde_json::from_slice(&shell(&[
            "policy", "get", "--full", "-o", "json", &sb.name,
        ])?)?;
        ensure!(
            policy_ok(&status, &sb.name),
            "OpenShell needs an effective offline policy"
        );
        sb.exec(&["mkdir", WORKSPACE])?;
        sb.upload(&guest_binary()?, WORKER)?;
        sb.exec(&["chmod", "0555", WORKER])?;
        Ok(sb)
    }
    fn exec(&self, args: &[&str]) -> Result<Vec<u8>> {
        let mut command = vec!["sandbox", "exec", "--no-login-shell", &self.name, "--"];
        command.extend_from_slice(args);
        shell(&command)
    }
    pub fn upload(&self, path: &Path, dest: &str) -> Result<()> {
        shell(&[
            "sandbox",
            "upload",
            "--no-git-ignore",
            &self.name,
            path.to_str().context("Non-UTF-8 staging path")?,
            dest,
        ])?;
        Ok(())
    }
    pub fn stage(&self, directory: &Path) -> Result<()> {
        self.upload(directory, "/sandbox")?;
        self.exec(&[
            "sh",
            "-ec",
            "chmod 0444 /sandbox/inputs/* && chmod 0555 /sandbox/inputs",
        ])?;
        Ok(())
    }
    // Only a clean worker can receive held-out evidence. Never reuse a
    // workspace in which an OpenClaw session could have changed files.
    pub fn verify(job: &V) -> Result<V> {
        let sb = Self::validator()?;
        let temp = tempfile::tempdir()?;
        let inputs = temp.path().join("inputs");
        fs::create_dir(&inputs)?;
        crate::save_json(inputs.join("job.json"), job)?;
        sb.stage(&inputs)?;
        let bytes = sb.exec(&[WORKER, "agent-worker", "validate"])?;
        let answer: V = serde_json::from_slice(&bytes)?;
        ensure!(
            answer == crate::research::validation::worker(job)?,
            "OpenShell C disagrees with the host"
        );
        Ok(json!({"sandbox":sb.name,"result":answer}))
    }
    fn probe(&self, cmd: &str) -> Result<V> {
        let mut data: V = serde_json::from_slice(&self.exec(&[WORKER, "agent-worker", cmd])?)?;
        data["sandbox"] = json!(self.name);
        Ok(data)
    }
    pub fn network(&self) -> Result<V> {
        let start = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs_f64();
        let out = openshell(30)
            .args([
                "sandbox",
                "exec",
                "--no-login-shell",
                &self.name,
                "--",
                WORKER,
                "agent-worker",
                "network",
            ])
            .output()?;
        std::thread::sleep(Duration::from_secs(1));
        let log = shell(&["logs", &self.name, "--since", "5m", "--source", "sandbox"])?;
        let denied = String::from_utf8_lossy(&log).lines().any(|line| {
            line.strip_prefix('[')
                .and_then(|s| s.split_once(']'))
                .and_then(|(ts, _)| ts.parse::<f64>().ok())
                .is_some_and(|ts| ts >= start)
                && line.contains("NET:OPEN")
                && line.contains("DENIED")
                && line.contains("-> example.com:443 ")
        });
        ensure!(
            denied && !out.status.success(),
            "No independent OpenShell supervisor denial observed"
        );
        Ok(
            json!({"sandbox":self.name,"supervisor_denied":true,"probe_exit_code":out.status.code()}),
        )
    }
    fn process(&self) -> Result<V> {
        let data = self.probe("process")?;
        ensure!(
            data["pids"].as_array().is_some_and(|p| !p.is_empty()) && data["session_db"] == true,
            "No live OpenClaw session observed inside OpenShell B"
        );
        Ok(data)
    }
    pub fn turn(
        &self,
        model: &Model,
        prompt: &str,
        role: &str,
        timeout: u64,
        verify: bool,
    ) -> Result<V> {
        model.check()?;
        ensure!(
            (1..=MAX_TURN_SECONDS).contains(&timeout),
            "Invalid agent timeout"
        );
        let session = Uuid::new_v4().to_string();
        let mut cfg = config(&model.spec, model.provider());
        if role == "validator" {
            cfg["tools"]["allow"] = json!(["read"]);
        }
        let job =
            json!({"config":cfg,"session":session,"timeout":timeout,"role":role,"prompt":prompt});
        let limit = timeout + 45;
        let start = Instant::now();
        let mut proc = Turn(
            openshell(limit)
                .args([
                    "sandbox",
                    "exec",
                    "--no-login-shell",
                    "--no-tty",
                    "--timeout",
                    &limit.to_string(),
                    &self.name,
                    "--",
                    WORKER,
                    "agent-worker",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let mut pipe = proc.0.stdin.take().unwrap();
        let mut reader = BufReader::new(proc.0.stdout.take().unwrap());
        writeln!(pipe, "{job}")?;
        let mut trace = trace::Trace::default();
        let mut completed = 0;
        let mut probes = json!({});
        let mut limits = false;
        let raw: V = loop {
            let (kind, body) = read_frame(&mut reader, BODY)?;
            match kind.as_str() {
                "result" => {
                    ensure!(
                        completed > 0
                            && proc
                                .0
                                .wait_timeout(Duration::from_secs(10))?
                                .is_some_and(|s| s.success()),
                        "No completed OpenClaw turn"
                    );
                    break serde_json::from_slice(&body)?;
                }
                frame if frame == "chat" || frame.starts_with("chat:") => {
                    let actor = frame.strip_prefix("chat:").unwrap_or(&session);
                    ensure!(Uuid::parse_str(actor).is_ok(), "Invalid session label");
                    ensure!(completed < 32, "Exceeded OpenShell request budget");
                    let chat: V = serde_json::from_slice(&body)?;
                    limits |= check_chat(&chat)?;
                    trace.observe(&chat, actor, role == "research");
                    if verify && completed == 0 {
                        probes["analyst"] = self.process()?;
                    }
                    // The extra process grace is for returning results and cleanup.
                    // An inference finishing in that window has no waiting guest.
                    let budget = Duration::from_secs(timeout);
                    let time = chat_budget(role, budget, start.elapsed())?;
                    let requested = Instant::now();
                    let (stream, reply) = match model.chat(chat, time) {
                        Err(e) if role == "research" && start.elapsed() >= budget => {
                            return Err(e.context(StudyWindowEnded));
                        }
                        result => result?,
                    };
                    trace.complete(requested.elapsed());
                    send_frame(&mut pipe, if stream { "stream" } else { "json" }, &reply)?;
                    completed += 1;
                }
                _ => bail!("Invalid OpenShell frame"),
            }
        };
        let returned = chrono::Utc::now();
        model.check()?;
        check_identity(&raw, &session, model.provider(), &model.spec["alias"])?;
        let tools = raw["meta"]["toolSummary"]["tools"]
            .as_array()
            .context("Missing OpenClaw tool report")?;
        ensure!(
            tools
                .iter()
                .all(|v| v.as_str().is_some_and(|v| TOOLS.contains(&v))),
            "OpenClaw reported an unexpected tool in the {role} session"
        );
        ensure!(
            tools.iter().any(|v| v == "read" || v == "exec"),
            "OpenClaw recorded no evidence tool in the {role} session"
        );
        if role == "validator" {
            ensure!(
                tools.iter().all(|t| t == "read"),
                "Unexpected validation design tool"
            );
        }
        if verify {
            probes["analyst"]["seconds"] = json!(start.elapsed().as_secs_f64());
            probes["snapshot"] = self.probe("readonly")?;
            ensure!(
                probes["snapshot"]["write_blocked"] == true,
                "Snapshot writable inside B"
            );
            probes["network"] = self.network()?;
        }
        let mut runtime = json!({"sandbox":self.name,"agent_runtime":if role=="validator" {"openshell-c"} else {"openshell-b"},"model_id":model.spec["id"],"model_alias":model.spec["alias"],"provider":model.provider(),"backend":model.spec["backend"],"fallback_used":false,"tools":tools,"session_id":session,"limits_result_seen":limits});
        if model.spec["region"].is_string() {
            runtime["region"] = model.spec["region"].clone();
        }
        Ok(
            json!({"session":session,"text":draft(&raw),"trace":trace.finish(prompt),"returned_utc":returned.to_rfc3339(),"runtime":runtime,"probes":probes}),
        )
    }
}
// Kill a stalled exec on errors and cancellation before disposing the sandbox.
struct Turn(Child);
impl Drop for Turn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn reject_wide_or_stale_policies() {
    let mut p =
        json!({"status":"effective","sandbox":"test","policy":{"version":1,"network_policies":{}}});
    assert!(policy_ok(&p, "test"));
    assert!(!policy_ok(&p, "other"));
    for bad in [V::Null, json!([]), json!({"allow":{}})] {
        p["policy"]["network_policies"] = bad;
        assert!(!policy_ok(&p, "test"));
    }
}

#[test]
fn stop_new_study_requests_before_broker_timeout() {
    let limit = Duration::from_secs(180);
    for elapsed in [175, 180, 181] {
        let error = chat_budget("research", limit, Duration::from_secs(elapsed)).unwrap_err();
        assert!(error.is::<StudyWindowEnded>());
    }
    assert_eq!(
        chat_budget("research", limit, Duration::from_secs(174))
            .unwrap()
            .as_secs(),
        6
    );
    assert_eq!(
        chat_budget("analyst", limit, Duration::from_secs(179))
            .unwrap()
            .as_secs(),
        1
    );
}
