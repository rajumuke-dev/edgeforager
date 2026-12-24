//! Native live research. Only validated public quote fields reach OpenClaw.
//! No private analyst state, free-form feed text, tool calls or provider secrets.
mod autostart;
mod dashboard;
mod watch;
use crate::{feed, home, plan::Plan, read_json, save_json};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

#[derive(clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Live {
    #[command(subcommand)]
    action: Option<dashboard::Action>,
    /// Choose a model and ticker again, saving only after a successful run
    #[arg(long, conflicts_with_all = ["model", "check", "allow_hosted"])]
    setup: bool,
    /// Skip the prediction-market watch on first setup
    #[arg(long, requires = "setup")]
    no_starter: bool,
    /// Show hardware guidance and OpenClaw routes without requesting a quote or inference
    #[arg(long, conflicts_with_all = ["model", "symbol", "allow_hosted"])]
    check: bool,
    /// Use an exact provider/model from OpenClaw just for this run
    #[arg(long)]
    model: Option<String>,
    /// One public quote, e.g. NVDA, GC=F or BTC-USD
    #[arg(long)]
    symbol: Option<String>,
    /// Authorize hosted inference for this explicit --model (possible charges)
    #[arg(long, requires = "model")]
    allow_hosted: bool,
}

#[derive(Deserialize)]
struct Route {
    key: String,
    local: bool,
    available: bool,
    #[serde(default)]
    input: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct Choice {
    model: String,
    symbol: String,
}

#[cfg(windows)]
fn powershell() -> Result<Command> {
    let windows = std::env::var_os("SystemRoot").context("Cannot find Windows")?;
    let mut command = Command::new(
        std::path::PathBuf::from(windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    command.args(["-NoProfile", "-NonInteractive", "-Command"]);
    Ok(command)
}

#[cfg(windows)]
const GPU_QUERY: &str =
    "@((Get-CimInstance Win32_VideoController).Name) -match 'NVIDIA|Radeon|Intel.*Arc'";

fn gpu_detected() -> bool {
    #[cfg(target_os = "macos")]
    if cfg!(target_arch = "aarch64") {
        return true;
    }
    #[cfg(target_os = "windows")]
    // Match an array even with a single adapter. Scalar -match prints
    // "False" on a miss, which would look like a detected device.
    let result = powershell().and_then(|mut cmd| Ok(cmd.arg(GPU_QUERY).output()?));
    #[cfg(not(target_os = "windows"))]
    let result = Command::new("nvidia-smi").arg("-L").output();
    #[cfg(target_os = "linux")]
    if std::path::Path::new("/dev/kfd").exists() {
        return true;
    }
    result.is_ok_and(|out| out.status.success() && !out.stdout.trim_ascii().is_empty())
}

fn openclaw_command() -> Result<Command> {
    #[cfg(windows)]
    let names = ["openclaw.exe", "openclaw.cmd"];
    #[cfg(unix)]
    let names = ["openclaw"];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let exe = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| names.map(|name| dir.join(name)))
        .find(|file| file.is_file())
        .context("OpenClaw was not found. Install it from https://docs.openclaw.ai/install and reopen Setup. If installed, check that openclaw is on PATH.")?;
    Ok(Command::new(exe))
}

// Keep prompts off the process command line. Drain stdout while the CLI runs,
// but never copy provider errors, auth material or raw CLI output to a report.
fn openclaw(args: &[&str], prompt: Option<&str>) -> Result<Value> {
    let mut child = openclaw_command()?
        .args(args)
        .arg("--json")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context(
            "OpenClaw could not start. Check that openclaw models list works in a terminal.",
        )?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || serde_json::from_reader(output.take(4 << 20)));
    if let Some(prompt) = prompt {
        let _ = input.write_all(prompt.as_bytes());
    }
    drop(input);
    let Some(status) = child.wait_timeout(Duration::from_secs(150))? else {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("OpenClaw timed out. Check your selected model before retrying.");
    };
    ensure!(
        status.success(),
        "OpenClaw failed. Check openclaw models list, provider access and openclaw infer model run --help. For local models, check that the server is running."
    );
    reader
        .join()
        .ok()
        .and_then(Result::ok)
        .context("Invalid OpenClaw JSON response. Check the CLI version.")
}

fn routes(data: Value, gpu: bool) -> Result<Vec<Route>> {
    let mut models: Vec<Route> = serde_json::from_value(data["models"].clone())
        .context("Expected openclaw models list --json with model availability and locality")?;
    models.retain(|m| {
        m.available
            && m.input.contains("text")
            && m.key
                .split_once('/')
                .is_some_and(|(p, id)| !p.is_empty() && !id.is_empty())
            && m.key.len() <= 256
            && !m.key.starts_with('-')
            && m.key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-/:+".contains(&b))
    });
    models.sort_by_key(|m| m.local != gpu);
    Ok(models)
}

fn ask(label: &str) -> Result<String> {
    eprint!("{label} ");
    io::stderr().flush()?;
    let mut line = String::new();
    ensure!(io::stdin().read_line(&mut line)? > 0, "Setup cancelled");
    Ok(line.trim().to_owned())
}

fn select<'a>(models: &'a [Route], choice: &str) -> Result<&'a Route> {
    models.iter().find(|m| m.key == choice)
        .context("Model unavailable. Run openclaw models list, then edgeforager live --setup. No substitute selected.")
}

fn verify(reply: &Value, model: &str) -> Result<String> {
    let (provider, id) = model.split_once('/').context("Expected provider/model")?;
    ensure!(
        reply["ok"] == true
            && reply["capability"] == "model.run"
            && reply["provider"] == provider
            && reply["model"] == id
            && reply["attempts"].as_array().is_some_and(Vec::is_empty),
        "OpenClaw reported a failed, substituted or unverified model route. Result discarded."
    );
    let text = reply["outputs"][0]["text"].as_str().unwrap_or("").trim();
    ensure!(
        !text.is_empty() && text.len() <= 16384,
        "Expected a short text answer from OpenClaw"
    );
    Ok(text.into())
}

fn quote(symbol: &str) -> Result<Value> {
    let plan = Plan {
        stocks: vec![symbol.to_owned()],
        ..Plan::default()
    };
    let result = feed::worker(&plan, "live", false)?;
    let row = &result["instruments"][0];
    ensure!(
        row["symbol"] == symbol && row["price"].is_number() && row["change_pct"].is_number(),
        "No valid quote. Check the ticker and connection. No model request made."
    );
    Ok(
        json!({"symbol":symbol,"price":row["price"],"previous_close":row["prev_close"],
        "change_pct":row["change_pct"],"observed_unix":row["observed_ts"],"retrieved_unix":result["collected_ts"]}),
    )
}

fn catalog(gpu: bool) -> Result<Vec<Route>> {
    routes(openclaw(&["models", "list"], None)?, gpu)
}

fn show(models: &[Route]) -> Result<()> {
    ensure!(
        !models.is_empty(),
        "No available text models. Run live --setup to connect one."
    );
    for (i, m) in models.iter().take(8).enumerate() {
        let kind = if m.local { "local" } else { "hosted" };
        eprintln!("  {}. {} ({kind})", i + 1, m.key);
    }
    eprintln!("For the full list, run openclaw models list.");
    Ok(())
}

fn setup_model(models: &mut Vec<Route>, gpu: bool) -> Result<String> {
    let default = models
        .iter()
        .find(|m| m.tags.iter().any(|t| t == "default"));
    eprintln!("\n  1 / 3   Connect a model\n\n  OpenClaw detected. Credentials stay in OpenClaw.");
    let suggested = default.or_else(|| models.first());
    if let Some(m) = suggested {
        let label = if default.is_some() {
            "my OpenClaw default"
        } else {
            "an existing OpenClaw model"
        };
        eprintln!("  1. Reuse {label} ({})", m.key);
        eprintln!("  2. Browse my OpenClaw models");
    }
    eprintln!("  3. Connect a local model server\n  4. Connect a hosted provider");
    let selection = ask("Choose a connection (blank cancels)")?;
    match selection.as_str() {
        "1" => return Ok(suggested.context("Connect a model first.")?.key.clone()),
        "2" if !models.is_empty() => {}
        "3" | "4" => {
            let local = selection == "3";
            if local {
                eprintln!(
                    "Start your local server and select its provider or custom endpoint in OpenClaw."
                );
            } else {
                eprintln!("Choose your provider and sign in through OpenClaw.");
            }
            eprintln!("OpenClaw's configuration wizard may change your default model.");
            let status = openclaw_command()?
                .args(["configure", "--section", "model"])
                .status()?;
            ensure!(status.success(), "OpenClaw configuration did not finish.");
            *models = catalog(gpu)?;
            models.retain(|m| m.local == local);
        }
        "" => anyhow::bail!("Setup cancelled."),
        _ => anyhow::bail!("Choose one of the displayed connections."),
    }
    show(models)?;
    let answer = ask("Choose a number or enter provider/model (blank cancels)")?;
    ensure!(!answer.is_empty(), "Setup cancelled.");
    if let Ok(n) = answer.parse::<usize>() {
        ensure!(
            (1..=models.len().min(8)).contains(&n),
            "Choose a displayed number."
        );
        return Ok(models[n - 1].key.clone());
    }
    Ok(select(models, &answer)?.key.clone())
}

fn analyze(route: &Route, data: &Value) -> Result<String> {
    let prompt = format!(
        "Use only this public quote. Explain the move versus the previous close in two sentences, identify one limitation and suggest one check. Do not infer causes or recommend trades. Quote times are Unix seconds and may be stale. {data}"
    );
    // OpenClaw chooses the CLI or its running gateway. The transport is
    // independent of whether the selected inference endpoint is local.
    let args = [
        "infer",
        "model",
        "run",
        "--model",
        &route.key,
        "--prompt-stdin",
    ];
    verify(&openclaw(&args, Some(&prompt))?, &route.key)
}

impl Live {
    pub fn run(self) -> Result<()> {
        if let Some(action) = self.action {
            return dashboard::run(action);
        }
        let one_off = self.model.is_some() || self.symbol.is_some();
        let profile = home();
        let path = profile.join("live.json");
        if !self.setup && !self.check && self.model.is_none() && !path.try_exists()? {
            anyhow::bail!("Run Setup first, or use edgeforager live --setup.");
        }
        let gpu = (self.setup || self.check) && gpu_detected();
        if self.setup || self.check {
            eprintln!("\n  EdgeForager   /   OpenClaw\n");
            if gpu {
                eprintln!("  GPU detected. We recommend a local model that fits your memory.");
            } else {
                eprintln!("  No supported GPU detected. We recommend a hosted provider.");
            }
        }
        let mut models = catalog(gpu)?;
        if self.check {
            return show(&models);
        }
        let mut choice = if self.setup {
            let model = setup_model(&mut models, gpu)?;
            eprintln!("\n  2 / 3   Check your connection\n");
            let symbol = match self.symbol {
                Some(s) => s,
                None => ask("Public ticker [NVDA]")?,
            };
            Choice {
                model,
                symbol: if symbol.is_empty() {
                    "NVDA".into()
                } else {
                    symbol
                },
            }
        } else {
            let mut saved: Choice = if path.try_exists()? {
                serde_json::from_value(read_json(&path)?)?
            } else {
                Choice {
                    model: String::new(),
                    symbol: "NVDA".into(),
                }
            };
            if let Some(model) = self.model {
                saved.model = model;
            }
            if let Some(symbol) = self.symbol {
                saved.symbol = symbol;
            }
            saved
        };
        choice.symbol.make_ascii_uppercase();
        let route = select(&models, &choice.model)?;
        if self.setup || (!route.local && !self.allow_hosted) {
            eprintln!(
                "Yahoo Finance receives the ticker. OpenClaw sends the public quote and a fixed question to {}.",
                route.key
            );
            if !route.local {
                eprintln!(
                    "Hosted inference may incur charges. Unattended use requires --model {} --allow-hosted.",
                    route.key
                );
            }
            if self.setup {
                eprintln!(
                    "The local dashboard will run in the background and refresh the public quote every five minutes. Model calls are manual."
                );
            }
            ensure!(
                ask("Run one analysis now? [y/N]")?.eq_ignore_ascii_case("y"),
                "Cancelled. No quote or inference requested."
            );
        }
        let starter = self.setup
            && !self.no_starter
            && crate::starter::fresh(&profile)?
            && crate::starter::consent(&ask(&format!("{} [Y/n]", crate::starter::PROMPT))?)?;
        let policy = openclaw(&["models", "fallbacks", "list"], None)?;
        ensure!(
            policy["fallbacks"].as_array().is_some_and(Vec::is_empty),
            "OpenClaw has fallback models or its fallback policy is unknown. Use a profile without fallbacks to keep this request on your chosen model."
        );
        let data = quote(&choice.symbol)?;
        let answer = analyze(route, &data)?;
        let report = json!({"model":choice.model,"symbol":choice.symbol,"source":"query1.finance.yahoo.com","quote":data,"analysis":answer});
        if self.setup {
            eprintln!("\n  3 / 3   Starting your dashboard…");
            let url = dashboard::save_and_start(&profile, &report)?;
            if starter {
                watch::initialize(&profile)?;
                println!(
                    "Polymarket and Kalshi watch enabled. See the latest scan on your dashboard. Manage it with live starter --help."
                );
            }
            let startup = autostart::prompt().unwrap_or_else(|error| {
                eprintln!("Could not confirm automatic startup. {error:#}");
                "check with live autostart status"
            });
            #[cfg(windows)]
            let cli = r#"& "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe""#;
            #[cfg(unix)]
            let cli = "~/.local/share/edgeforager-live/edgeforager";
            println!(
                "
  ────────────────────────────────────────────────
  ✓  Setup complete

  EdgeForager is running in the background.
  {}  ·  {}
  Start at sign-in · {startup}

  Bookmark your private dashboard
  {url}

  Find this link again
  {cli} live status

  Stop the dashboard
  {cli} live stop
  ────────────────────────────────────────────────",
                choice.symbol, choice.model
            );
        } else {
            if !one_off {
                save_json(&path, &report)?;
            }
            println!("{report:#}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn windows_gpu_guidance_checks_single_and_multiple_adapters() -> Result<()> {
        for (names, expected) in [
            ("'Intel UHD Graphics'", false),
            ("'NVIDIA GeForce'", true),
            ("'Intel UHD Graphics','AMD Radeon'", true),
        ] {
            let script = format!(
                "function Get-CimInstance {{ foreach ($name in @({names})) {{ [pscustomobject]@{{Name=$name}} }} }}; {GPU_QUERY}"
            );
            let out = powershell()?.arg(script).output()?;
            assert!(out.status.success(), "{out:?}");
            assert_eq!(!out.stdout.trim_ascii().is_empty(), expected);
        }
        Ok(())
    }

    #[test]
    fn gpu_changes_guidance_without_removing_alternatives() -> Result<()> {
        let catalog = json!({"models":[
            {"key":"cloud/model","local":false,"available":true,"input":"text+image"},
            {"key":"local/model:8b","local":true,"available":true,"input":"text"},
            {"key":"cloud/locked","local":false,"available":false,"input":"text"},
            {"key":"invalid/shell&command","local":false,"available":true,"input":"text"},
            {"key":"other/image","local":false,"available":true,"input":"image"}
        ]});
        for gpu in [true, false] {
            let models = routes(catalog.clone(), gpu)?;
            assert_eq!(models.len(), 2);
            assert_eq!(models[0].local, gpu);
            assert!(select(&models, "local/model:8b")?.local);
            assert!(!select(&models, "cloud/model")?.local);
            assert!(select(&models, "cloud/locked").is_err());
        }
        Ok(())
    }

    #[test]
    fn require_an_exact_successful_route() {
        let mut reply = json!({"ok":true,"capability":"model.run","provider":"loopback","model":"test","attempts":[],"transport":"local","outputs":[{"text":"ok"}]});
        assert_eq!(verify(&reply, "loopback/test").unwrap(), "ok");
        assert!(verify(&reply, "cloud/test").is_err());
        reply["transport"] = json!("gateway");
        assert!(verify(&reply, "loopback/test").is_ok());
        reply["attempts"] = json!([{"provider":"other"}]);
        assert!(verify(&reply, "loopback/test").is_err());
    }
}
