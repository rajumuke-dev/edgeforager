//! Native live research. Only validated public quote fields reach OpenClaw.
//! No private analyst state, free-form feed text, tool calls or provider secrets.
mod autostart;
mod dashboard;
mod watch;
#[cfg(windows)]
use crate::system::powershell;
use crate::{
    feed, home,
    plan::Plan,
    read_json, save_json,
    system::{self, HardwareProfile},
};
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

impl Live {
    pub fn for_setup(no_starter: bool, symbol: Option<String>) -> Self {
        Self {
            action: None,
            setup: true,
            no_starter,
            check: false,
            model: None,
            symbol,
            allow_hosted: false,
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn for_check() -> Self {
        Self {
            action: None,
            setup: false,
            no_starter: false,
            check: true,
            model: None,
            symbol: None,
            allow_hosted: false,
        }
    }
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
        .with_context(|| {
            format!(
                "OpenClaw was not found on PATH. {}",
                system::Os::current().openclaw_install_hint()
            )
        })?;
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

fn recommended_connection(models: &[Route], recommends_local: bool) -> &'static str {
    let default = models
        .iter()
        .find(|m| m.tags.iter().any(|t| t == "default"));
    let suggested = default.or_else(|| models.first());
    if models.is_empty() {
        if recommends_local { "1" } else { "2" }
    } else if suggested.is_some_and(|m| m.local == recommends_local) {
        "1"
    } else if recommends_local {
        "3"
    } else {
        "4"
    }
}

fn configure_new_model(
    models: &mut Vec<Route>,
    hardware: &HardwareProfile,
    local: bool,
) -> Result<()> {
    if local {
        eprintln!("\n  Setting up a local model for full control and privacy.");
        eprintln!("  {}", hardware.os.local_model_hint());
        eprintln!("  Select your local provider or custom endpoint in OpenClaw.");
    } else {
        eprintln!("\n  Setting up a hosted model provider.");
        eprintln!(
            "  Choose your provider (e.g. Anthropic, OpenAI, Gemini, Bedrock) and sign in through OpenClaw."
        );
    }
    eprintln!("  OpenClaw's configuration wizard may update your default model.\n");
    let status = openclaw_command()?
        .args(["configure", "--section", "model"])
        .status()?;
    ensure!(status.success(), "OpenClaw configuration did not finish.");
    *models = catalog(hardware.recommends_local())?;
    models.retain(|m| m.local == local);
    if models.is_empty() {
        if local {
            anyhow::bail!(
                "No local text models are visible in OpenClaw yet. Make sure your local model server (such as Ollama or llama-server) is running, then run setup again."
            );
        }
        anyhow::bail!(
            "No hosted text models are visible in OpenClaw yet. Verify your provider sign-in or API key in OpenClaw, then run setup again."
        );
    }
    Ok(())
}

fn setup_model(models: &mut Vec<Route>, hardware: &HardwareProfile) -> Result<String> {
    let recommends_local = hardware.recommends_local();
    let default = models
        .iter()
        .find(|m| m.tags.iter().any(|t| t == "default"));
    let suggested = default.or_else(|| models.first());
    let recommended = recommended_connection(models, recommends_local);

    eprintln!("  1 / 3   Connect a model\n\n  OpenClaw detected. Credentials stay in OpenClaw.");
    if models.is_empty() {
        let local_tag = if recommends_local {
            "  [Recommended — full local control]"
        } else {
            ""
        };
        let hosted_tag = if !recommends_local {
            "  [Recommended for this machine]"
        } else {
            ""
        };
        eprintln!("  1. Install or connect a local model server{local_tag}");
        eprintln!("  2. Choose a hosted model provider{hosted_tag}");
        loop {
            let reply = ask(&format!("Choose an option [{recommended}] (q cancels)"))?;
            let choice = if reply.is_empty() {
                recommended
            } else {
                reply.as_str()
            };
            match choice {
                "1" => {
                    configure_new_model(models, hardware, true)?;
                    break;
                }
                "2" => {
                    configure_new_model(models, hardware, false)?;
                    break;
                }
                "q" | "Q" | "quit" | "QUIT" => anyhow::bail!("Setup cancelled."),
                _ => eprintln!(
                    "  Enter 1 or 2, press Enter for [{recommended}], or enter q to cancel."
                ),
            }
        }
    } else {
        if let Some(m) = suggested {
            let label = if default.is_some() {
                "my OpenClaw default"
            } else {
                "an existing OpenClaw model"
            };
            let kind = if m.local { "local" } else { "hosted" };
            let tag = if recommended == "1" {
                "  [Recommended]"
            } else {
                ""
            };
            eprintln!("  1. Reuse {label} ({} · {kind}){tag}", m.key);
            eprintln!("  2. Browse my OpenClaw models");
        }
        let local_tag = if recommended == "3" {
            "  [Recommended — full local control]"
        } else {
            ""
        };
        let hosted_tag = if recommended == "4" {
            "  [Recommended for this machine]"
        } else {
            ""
        };
        eprintln!("  3. Connect a local model server{local_tag}");
        eprintln!("  4. Connect a hosted provider{hosted_tag}");
        loop {
            let reply = ask(&format!("Choose a connection [{recommended}] (q cancels)"))?;
            let choice = if reply.is_empty() {
                recommended
            } else {
                reply.as_str()
            };
            match choice {
                "1" => return Ok(suggested.context("Connect a model first.")?.key.clone()),
                "2" => break,
                "3" => {
                    configure_new_model(models, hardware, true)?;
                    break;
                }
                "4" => {
                    configure_new_model(models, hardware, false)?;
                    break;
                }
                "q" | "Q" | "quit" | "QUIT" => anyhow::bail!("Setup cancelled."),
                _ => {
                    eprintln!("  Enter 1–4, press Enter for [{recommended}], or enter q to cancel.")
                }
            }
        }
    }
    show(models)?;
    loop {
        let answer = ask("Choose a number or enter provider/model [1] (q cancels)")?;
        let answer = if answer.is_empty() {
            "1".to_owned()
        } else {
            answer
        };
        if matches!(answer.to_ascii_lowercase().as_str(), "q" | "quit") {
            anyhow::bail!("Setup cancelled.");
        }
        if let Ok(n) = answer.parse::<usize>() {
            if (1..=models.len().min(8)).contains(&n) {
                return Ok(models[n - 1].key.clone());
            }
            eprintln!("  Choose a number from 1 to {}.", models.len().min(8));
            continue;
        }
        if let Ok(route) = select(models, &answer) {
            return Ok(route.key.clone());
        }
        eprintln!(
            "  Model not found in the available list. Enter a displayed number, an exact provider/model, or q to cancel."
        );
    }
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
            return match action {
                dashboard::Action::Setup { no_starter, symbol } => {
                    Self::for_setup(no_starter, symbol).run()
                }
                other => dashboard::run(other),
            };
        }
        let one_off = self.model.is_some() || self.symbol.is_some();
        let profile = home();
        let path = profile.join("live.json");
        if !self.setup && !self.check && self.model.is_none() && !path.try_exists()? {
            anyhow::bail!(
                "Run Setup first, or use {}.",
                system::Os::current().setup_command()
            );
        }
        let hardware = system::detect();
        let gpu = (self.setup || self.check) && hardware.recommends_local();
        if self.setup || self.check {
            eprintln!("\n  EdgeForager   /   Setup Wizard\n");
            eprintln!("  System       {}", hardware.platform_label());
            eprintln!("  Hardware     {}", hardware.hardware_summary());
            eprintln!("  Recommended  {}\n", hardware.recommendation_summary());
        }
        let mut models = catalog(gpu)?;
        if self.check {
            return show(&models);
        }
        let mut choice = if self.setup {
            let model = setup_model(&mut models, &hardware)?;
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
            let cli = hardware.os.cli_command();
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

    #[test]
    fn recommended_connection_matches_hardware_and_available_models() {
        let hosted_default = vec![
            Route {
                key: "local/model:8b".into(),
                local: true,
                available: true,
                input: "text".into(),
                tags: vec![],
            },
            Route {
                key: "cloud/model".into(),
                local: false,
                available: true,
                input: "text".into(),
                tags: vec!["default".into()],
            },
        ];
        // On a GPU machine when default is hosted, recommend connecting a local model server (3).
        assert_eq!(recommended_connection(&hosted_default, true), "3");
        // On a normal machine when default is hosted, recommend reusing it (1).
        assert_eq!(recommended_connection(&hosted_default, false), "1");

        let local_default = vec![Route {
            key: "local/model:8b".into(),
            local: true,
            available: true,
            input: "text".into(),
            tags: vec!["default".into()],
        }];
        // On a GPU machine when default is local, recommend reusing it (1).
        assert_eq!(recommended_connection(&local_default, true), "1");
        // On a normal machine when default is local, recommend connecting a hosted provider (4).
        assert_eq!(recommended_connection(&local_default, false), "4");

        // Empty catalog uses a clean 1 (local) / 2 (hosted) menu.
        assert_eq!(recommended_connection(&[], true), "1");
        assert_eq!(recommended_connection(&[], false), "2");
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
