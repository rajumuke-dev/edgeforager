//! Native live research. Only validated public quote fields reach OpenClaw.
//! No private analyst state, free-form feed text, tool calls or provider secrets.
use crate::{feed, home, plan::Settings, read_json, save_json};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

#[derive(clap::Args)]
pub struct Live {
    /// Choose a model and ticker again, saving only after a successful run
    #[arg(long, conflicts_with_all = ["model", "check", "allow_hosted"])]
    setup: bool,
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
}

#[derive(Serialize, Deserialize)]
struct Choice {
    model: String,
    symbol: String,
}

fn gpu_detected() -> bool {
    #[cfg(target_os = "macos")]
    if cfg!(target_arch = "aarch64") {
        return true;
    }
    #[cfg(target_os = "windows")]
    let result = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-CimInstance Win32_VideoController).Name -match 'NVIDIA|Radeon|Intel.*Arc'",
        ])
        .output();
    #[cfg(not(target_os = "windows"))]
    let result = Command::new("nvidia-smi").arg("-L").output();
    #[cfg(target_os = "linux")]
    if std::path::Path::new("/dev/kfd").exists() {
        return true;
    }
    result.is_ok_and(|out| out.status.success() && !out.stdout.is_empty())
}

// Keep prompts off the process command line. Drain stdout while the CLI runs,
// but never copy provider errors, auth material or raw CLI output to a report.
fn openclaw(args: &[&str], prompt: Option<&str>) -> Result<Value> {
    let mut command = Command::new("openclaw");
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .filter(|d| d.is_absolute())
            .flat_map(|d| [d.join("openclaw.exe"), d.join("openclaw.cmd")])
            .find(|p| p.is_file())
    }) {
        command = Command::new(path);
    }
    let mut child = command.args(args).arg("--json")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().context("Install OpenClaw from https://docs.openclaw.ai/install and run openclaw onboard. Then retry edgeforager live.")?;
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
    let mut settings = Settings::defaults()?;
    settings.stocks = vec![symbol.to_owned()];
    let plan = settings.plan("stocks", false)?;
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

fn choose(models: &[Route], symbol: Option<String>) -> Result<Choice> {
    let answer = ask("Choose a number or enter provider/model (blank cancels)")?;
    ensure!(!answer.is_empty(), "Setup cancelled.");
    let model = if let Ok(n) = answer.parse::<usize>() {
        ensure!(
            (1..=models.len().min(8)).contains(&n),
            "Choose a displayed number."
        );
        models[n - 1].key.clone()
    } else {
        select(models, &answer)?.key.clone()
    };
    let symbol = match symbol {
        Some(s) => s,
        None => ask("Public ticker [NVDA]")?,
    };
    Ok(Choice {
        model,
        symbol: if symbol.is_empty() {
            "NVDA".into()
        } else {
            symbol
        },
    })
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
        let path = home().join("live.json");
        let setup = self.setup || (!self.check && self.model.is_none() && !path.try_exists()?);
        let gpu = (setup || self.check) && gpu_detected();
        if setup || self.check {
            if gpu {
                eprintln!(
                    "GPU detected. Try a local model first. Check memory and start its model server."
                );
            } else {
                eprintln!(
                    "No supported GPU detected. Try a hosted provider, or choose an available local model."
                );
            }
        }
        let models = routes(openclaw(&["models", "list"], None)?, gpu)?;
        if setup || self.check {
            if !models.iter().any(|m| m.local == gpu) {
                let target = if gpu {
                    "local model server"
                } else {
                    "hosted provider"
                };
                eprintln!(
                    "To add a {target}, run openclaw onboard. Then retry edgeforager live --setup."
                );
            }
            ensure!(
                !models.is_empty(),
                "No available text models. Run openclaw onboard to connect one."
            );
            for (i, m) in models.iter().take(8).enumerate() {
                let kind = if m.local { "local" } else { "hosted" };
                eprintln!("  {}. {} ({kind})", i + 1, m.key);
            }
            eprintln!(
                "For all routes run openclaw models list. Keep provider credentials in OpenClaw."
            );
            if self.check {
                return Ok(());
            }
        }
        let mut choice = if setup {
            choose(&models, self.symbol)?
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
        if setup || (!route.local && !self.allow_hosted) {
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
            ensure!(
                ask("Run one analysis now? [y/N]")?.eq_ignore_ascii_case("y"),
                "Cancelled. No quote or inference requested."
            );
        }
        let policy = openclaw(&["models", "fallbacks", "list"], None)?;
        ensure!(
            policy["fallbacks"].as_array().is_some_and(Vec::is_empty),
            "OpenClaw has fallback models or its fallback policy is unknown. Use a profile without fallbacks to keep this request on your chosen model."
        );
        let data = quote(&choice.symbol)?;
        let answer = analyze(route, &data)?;
        if setup {
            save_json(&path, &json!(choice))?;
            eprintln!("Saved. Use live to run again or live --setup to switch.");
        }
        println!(
            "{:#}",
            json!({"model":choice.model,"source":"query1.finance.yahoo.com","quote":data,"analysis":answer})
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
