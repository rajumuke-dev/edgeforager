use crate::{
    analyst, collection, dashboard, decisions, home,
    plan::{self, MARKETS, Settings, split},
    profile, research, save_json, scan, state, verify,
};
use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand};
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{self, Write},
    process::Command,
};

#[derive(Parser)]
#[command(
    name = "edgeforager",
    version,
    about = "Private market research with OpenShell and OpenClaw"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// Guided live quote analysis through your OpenClaw models
    Live(crate::live::Live),
    /// Set up a local profile, private mandate, model and optional notifications
    #[command(alias = "init")]
    Setup(Box<Setup>),
    /// Pair Telegram, manage private alert preferences or send a test
    #[command(subcommand)]
    Alerts(decisions::telegram::AlertCommand),
    /// Plan public inputs privately. Reads stdin when the question is omitted.
    Evidence {
        #[arg(long)]
        question: Option<String>,
        /// Optional managed local model for semantic extraction
        #[arg(long)]
        model: Option<String>,
    },
    /// Show or edit the public collection plan
    Collection(Collection),
    /// Fetch and archive public data without running an analyst
    Collect {
        #[arg(long, default_value = "")]
        asset_class: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        live_decision: bool,
    },
    /// Analyze one snapshot. For Base use --live to leave archive mode
    Run(scan::Run),
    /// Repeat live scans using the saved public schedule
    Watch(scan::Watch),
    /// Open local research cards and collection controls
    Dashboard {
        #[arg(long, default_value_t = 18895)]
        port: u16,
        #[arg(long)]
        terminal: bool,
        /// Collect public quotes on startup and allow manual refresh. No model required.
        #[arg(long, conflicts_with = "terminal")]
        preview: bool,
        #[arg(long, default_value_t = 15)]
        limit: usize,
    },
    /// Manage local inference or test an explicitly selected Bedrock model
    #[command(subcommand)]
    Models(Models),
    /// Configure preferences and private research inputs
    #[command(subcommand)]
    Config(Config),
    /// Review lessons or settle a previous finding
    Memory(decisions::MemoryArgs),
    /// Replay a declarative idea on historical data
    Backtest(research::BacktestArgs),
    /// Score a signal and target against common controls offline
    ScorePanel(research::ScorePanel),
    /// Independently validate a Base hypothesis on a reserved period
    Validate(research::validation::Args),
    /// Investigate historical evidence in an isolated local study
    Research(research::ResearchArgs),
    /// Check automatic research status
    Swarm(research::SwarmArgs),
    /// Sample configured metal spot references only when due
    MetalReference,
    /// Inspect memory and cooling headroom
    Resources,
    /// Run sandbox and analyst integration checks
    Verify(verify::VerifyArgs),
}
#[derive(Subcommand)]
enum Models {
    List,
    /// Check a managed local GPU model, optionally validating streaming tool calls.
    Gpu {
        /// Catalog ID or path to a local GGUF file.
        model: Option<String>,
        #[arg(long)]
        verify: bool,
    },
    Use {
        model_id: String,
    },
    /// Send a billable synthetic tool request. Ergo uses global cross-region inference.
    Probe {
        model_id: String,
        #[arg(long)]
        bedrock_region: String,
    },
}
#[derive(Subcommand)]
enum Config {
    /// Show or set daily research hours in the host's local time
    Hours {
        #[arg(long, requires = "end", value_name = "HH:MM")]
        start: Option<String>,
        #[arg(long, requires = "start", value_name = "HH:MM")]
        end: Option<String>,
        /// Remove the daily limit without changing manual Pause or Stop
        #[arg(long, conflicts_with_all = ["start", "end"])]
        off: bool,
    },
    Show {
        #[arg(long)]
        plugins: bool,
    },
    Collection(Collection),
    Edge(decisions::EdgeArgs),
    Connect(decisions::ConnectArgs),
}
#[derive(Args, Default, PartialEq)]
struct Collection {
    /// Comma-separated stocks, commodities, prediction-markets or crypto
    #[arg(long, alias = "interests")]
    markets: Option<String>,
    #[arg(long)]
    venues: Option<String>,
    #[arg(long)]
    stocks: Option<String>,
    #[arg(long)]
    commodities: Option<String>,
    #[arg(long)]
    event_ids: Option<String>,
    #[arg(long)]
    event_limit: Option<usize>,
    /// Public search terms separated by commas. An empty list uses market defaults
    #[arg(long)]
    topics: Option<String>,
    #[arg(long)]
    hacker_news: Option<bool>,
    /// Supplemental feeds (macro,releases,books,execution,reference,tech-index,downloads,event-moves,event-news)
    /// Use event-moves alone for venue context. Add event-news for Google News on every catalogue scan.
    #[arg(long)]
    extras: Option<String>,
    /// Approved news feeds (fed,cpi,jobs,markets,hn,openai,anthropic,google-ai,huggingface,coreweave,oracle,lab-usage). Use an empty string to disable
    #[arg(long)]
    rss: Option<String>,
    #[arg(long)]
    base_status: Option<bool>,
    /// Target scan interval in seconds
    #[arg(long)]
    interval: Option<u64>,
    /// Target discussion, status and RSS interval in seconds
    #[arg(long)]
    news_interval: Option<u64>,
    /// Expire this runtime's public snapshots and news on successful scans. 0 keeps history
    #[arg(long)]
    retention_days: Option<u64>,
    /// Show the resulting public settings without writing
    #[arg(long)]
    dry_run: bool,
}
impl Collection {
    fn base(&self) -> Result<Settings> {
        // An explicit selection repairs pre-migration profiles where setup
        // stored the default Base venue alongside a different interest.
        if (self.markets.is_some() || self.venues.is_some())
            && !home().join("collection.json").try_exists()?
        {
            return Settings::defaults();
        }
        Settings::load()
    }
    fn apply(&self, s: &mut Settings) -> Result<()> {
        if self.markets.is_some() || self.venues.is_some() {
            let markets = self
                .markets
                .as_deref()
                .map(split)
                .unwrap_or_else(|| vec!["all".into()]);
            s.markets = plan::select(&markets, &split(self.venues.as_deref().unwrap_or_default()))?;
        }
        for (value, out) in [
            (&self.stocks, &mut s.stocks),
            (&self.commodities, &mut s.commodities),
            (&self.event_ids, &mut s.event_ids),
            (&self.topics, &mut s.topics),
            (&self.rss, &mut s.rss),
            (&self.extras, &mut s.extras),
        ] {
            if let Some(v) = value {
                *out = split(v);
            }
        }
        s.event_limit = self.event_limit.unwrap_or(s.event_limit);
        s.base_status = self.base_status.unwrap_or(s.base_status);
        s.hacker_news = self.hacker_news.unwrap_or(s.hacker_news);
        s.interval = self.interval.unwrap_or(s.interval);
        s.news_interval = self.news_interval.unwrap_or(s.news_interval);
        s.retention_days = self.retention_days.unwrap_or(s.retention_days);
        s.validate()?;
        let plan = s.plan("", true)?;
        if let Some(input) = &self.venues {
            let venues = split(input);
            let has = |key: &str| venues.iter().any(|v| v == key);
            ensure!(
                !has("kalshi") || plan.event_moves(),
                "Kalshi requires the event-moves preset together with Polymarket."
            );
            ensure!(
                !plan.event_moves() || venues.is_empty() || (has("polymarket") && has("kalshi")),
                "This preset scans both venues. Omit --venues or select polymarket,kalshi."
            );
        }
        Ok(())
    }
    fn run(&self) -> Result<()> {
        let mut s = self.base()?;
        let old = serde_json::to_value(&s)?;
        self.apply(&mut s)?;
        let changed =
            old != serde_json::to_value(&s)? || self.markets.is_some() || self.venues.is_some();
        if changed && !self.dry_run {
            s.save()?;
            eprintln!("Saved public settings. Providers can see requested symbols and topics.")
        }
        println!("{}", serde_json::to_string_pretty(&s)?);
        Ok(())
    }
}
#[derive(Args, Default)]
struct Setup {
    #[arg(long)]
    non_interactive: bool,
    /// Skip the Polymarket and Kalshi example on first setup
    #[arg(long)]
    no_starter: bool,
    #[arg(long)]
    alerts_only: bool,
    #[arg(long)]
    owner: Option<String>,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    decision_model: Option<String>,
    #[arg(long)]
    no_decision_model: bool,
    #[arg(long)]
    mandate: Option<String>,
    #[arg(long)]
    size_weth: Option<f64>,
    #[arg(long)]
    max_position_usd: Option<f64>,
    #[arg(long)]
    min_edge_usd: Option<f64>,
    #[arg(long)]
    weth_balance: Option<f64>,
    #[arg(long)]
    usdc_balance: Option<f64>,
    #[arg(long)]
    channel: Option<String>,
    #[arg(long, default_value = "default")]
    account: String,
    #[arg(long)]
    target: Option<String>,
    #[arg(long)]
    openclaw_profile: Option<String>,
    #[arg(long, alias = "send-full-card")]
    send_opportunities: bool,
    #[command(flatten)]
    collection: Collection,
}
fn ask(label: &str, default: &str) -> Result<String> {
    print!("{label} [{default}] ");
    io::stdout().flush()?;
    let mut s = String::new();
    ensure!(io::stdin().read_line(&mut s)? > 0, "Setup cancelled");
    Ok(if s.trim().is_empty() {
        default.to_owned()
    } else {
        s.trim().to_owned()
    })
}
fn model_list() -> Result<()> {
    for (id, m) in analyst::models()?.as_object().context("Missing models")? {
        let status = match m["backend"].as_str() {
            Some("bedrock") => "AWS",
            Some("external-openai") => "ENDPOINT",
            _ if m["installed"] == true => "READY",
            _ => "MISSING",
        };
        println!(
            "{id:<30} {status:<10} {}",
            m["display_name"].as_str().unwrap_or("")
        );
    }
    Ok(())
}
fn require_model(id: &str) -> Result<()> {
    let m = &analyst::models()?[id];
    ensure!(m["role"] == "chat", "Choose a chat model from models list");
    if m["backend"] == "bedrock" {
        eprintln!(
            "Bedrock sends private prompts and tool results to AWS. Charges may apply. Each run requires --bedrock-region."
        );
        if m["alias"] == "global.amazon.ergo-1.0" {
            eprintln!(
                "Ergo uses global inference. AWS may process requests outside the selected region."
            );
        }
    }
    Ok(())
}
fn setup(mut a: Setup) -> Result<()> {
    let path = home().join("profile.json");
    let existing = path.try_exists()?;
    ensure!(existing || !a.alerts_only, "Create a profile first");
    let mut p = if existing {
        profile()?
    } else {
        json!({"owner_name":"trader","active_chat_model":"inkling-2-mini","use_decision_model":false,"active_decision_model":"nemotron-3.5-decision-8b","research_mandate":"Look for credible, cost-adjusted opportunities within my risk limits. Cite the evidence.","portfolio":{"base_currency":"USD","capital_usd":25000.0,"max_position_usd":2500.0,"min_move_pct_for_review":1.5,"order_size_weth":0.07,"min_net_edge_usd":0.01,"holdings":{}},"notifications":{"mode":"local"}})
    };
    ensure!(
        !a.collection.dry_run,
        "Use collection --dry-run to preview changes"
    );
    if let Some(channel) = a.channel {
        p["notifications"] = decisions::notifications(
            &json!({"mode":if channel=="local"{"local"}else{"openclaw-channel"},"channel":channel,"account":a.account,"target":a.target,"openclaw_profile":a.openclaw_profile,"scheduled_only":!a.send_opportunities}),
        )?;
        if p["notifications"]["channel"] == "telegram" {
            ensure!(
                decisions::telegram::authorized(&p["notifications"]),
                "Telegram needs the single allowlisted OpenClaw owner. Use edgeforager alerts pair for a dedicated bot."
            );
        }
    } else if !a.non_interactive {
        p["notifications"] = decisions::configure_alerts(&p["notifications"])?;
    }
    p["notifications"] = decisions::notifications(&p["notifications"])?;
    if a.alerts_only {
        return save_json(path, &p);
    }
    // A scripted feed or question selection is already a choice. Never
    // broaden the set of public requests made by a custom setup.
    let custom = a.mandate.is_some()
        || a.collection != Collection::default()
        || a.size_weth.is_some()
        || a.usdc_balance.is_some()
        || a.weth_balance.is_some();
    let starter = !a.no_starter
        && !custom
        && crate::starter::fresh(&home())?
        && (a.non_interactive || crate::starter::consent(&ask(crate::starter::PROMPT, "yes")?)?);
    let mut s = a.collection.base()?;
    a.collection.apply(&mut s)?;
    if !a.non_interactive && !starter {
        println!(
            "Public markets: stocks, commodities, prediction-markets, crypto. Providers see requested symbols and topics."
        );
        s.markets = plan::select(&split(&ask("Markets", &s.markets.join(","))?), &[])?;
        if s.has("stocks") {
            s.stocks = split(&ask("Stock and ETF tickers", &s.stocks.join(","))?.to_uppercase())
        }
        if s.has("commodities") {
            s.commodities = split(&ask("Futures tickers", &s.commodities.join(","))?.to_uppercase())
        }
        s.interval = ask("Seconds between scans", &s.interval.to_string())?.parse()?;
    }
    if !a.non_interactive {
        let hardware = crate::system::detect();
        println!(
            "\nSystem: {} · Hardware: {}\nRecommended: {}\n",
            hardware.platform_label(),
            hardware.hardware_summary(),
            hardware.recommendation_summary()
        );
        model_list()?;
        a.model = Some(ask(
            "Chat model",
            p["active_chat_model"].as_str().unwrap_or(""),
        )?);
    }
    if !a.non_interactive && !starter {
        a.mandate = Some(ask(
            "Private research instructions",
            p["research_mandate"].as_str().unwrap_or(""),
        )?);
        if s.has("crypto") {
            a.size_weth = Some(
                ask(
                    "Target WETH size, 0.07 or 0.70",
                    &p["portfolio"]["order_size_weth"]
                        .as_f64()
                        .unwrap_or(0.07)
                        .to_string(),
                )?
                .parse()?,
            );
            let amount = ask("Private paper USDC balance, blank keeps existing", "")?;
            if !amount.is_empty() {
                a.usdc_balance = Some(amount.parse()?)
            }
        }
    }
    s.validate()?;
    s.plan("", true)?;
    for (key, value) in [
        ("active_chat_model", a.model),
        ("owner_name", a.owner),
        ("research_mandate", a.mandate),
        ("active_decision_model", a.decision_model.clone()),
    ] {
        if let Some(v) = value {
            p[key] = json!(v)
        }
    }
    require_model(
        p["active_chat_model"]
            .as_str()
            .context("Missing model ID")?,
    )?;
    if a.no_decision_model || a.decision_model.is_some() {
        p["use_decision_model"] = json!(!a.no_decision_model)
    }
    if let Some(size) = a.size_weth {
        ensure!([0.07, 0.70].contains(&size), "Size must be 0.07 or 0.70");
        p["portfolio"]["order_size_weth"] = json!(size)
    }
    for (k, value) in [
        ("max_position_usd", a.max_position_usd),
        ("min_net_edge_usd", a.min_edge_usd),
        ("USDC", a.usdc_balance),
        ("WETH", a.weth_balance),
    ] {
        if let Some(n) = value {
            ensure!(
                n.is_finite() && n >= 0. && !(k == "max_position_usd" && n == 0.),
                "Invalid {k}"
            );
            if matches!(k, "USDC" | "WETH") {
                p["portfolio"]["holdings"][k] = json!(n)
            } else {
                p["portfolio"][k] = json!(n)
            }
        }
    }
    p["interests"] = json!(s.markets);
    p["venues"] = if s.extras.iter().any(|e| e == "event-moves") {
        json!(["polymarket", "kalshi"])
    } else {
        json!(
            MARKETS
                .iter()
                .filter(|(m, _)| s.has(m))
                .map(|(_, v)| v)
                .collect::<Vec<_>>()
        )
    };
    if starter {
        crate::mandates::initialize_starter(p, &s)?;
        println!(
            "Enabled {} with Google News every 10 minutes. Select Start research on the dashboard. Edit, pause or delete it under Mandates. Main research starts paused.",
            crate::starter::NAME
        );
        return Ok(());
    }
    s.save()?;
    save_json(path, &p)?;
    println!(
        "Saved settings for {}. Preview public requests with ./edgeforager collect --dry-run.",
        s.markets.join(", ")
    );
    Ok(())
}
pub fn run() -> Result<()> {
    let args = Cli::parse();
    if let Cmd::Models(Models::Gpu {
        model,
        verify: false,
    }) = &args.command
    {
        println!("{}", analyst::gpu_model(model.as_deref(), false)?);
        return Ok(());
    }
    // The portable live command never initializes a private analyst profile.
    if !matches!(args.command, Cmd::Live(_)) {
        for dir in ["staged", "cards", "memory", "audit", "activity"] {
            fs::create_dir_all(state().join(dir))?
        }
    }
    use crate::control::{self, Work};
    let work = match &args.command {
        Cmd::Watch(a) if a.continuous() => Some(Work::Continuous),
        Cmd::MetalReference
        | Cmd::Watch(_)
        | Cmd::Swarm(research::SwarmArgs { once: true, .. }) => Some(Work::Scheduled),
        Cmd::Run(_) | Cmd::Research(_) => Some(Work::Manual),
        _ => None,
    };
    let _worker = if let Some(work) = work {
        let Some(worker) = control::enter(work)? else {
            return Ok(());
        };
        Some(worker)
    } else {
        None
    };
    match args.command {
        Cmd::Live(args) => args.run()?,
        Cmd::Setup(a) => setup(*a)?,
        Cmd::Evidence { question, model } => {
            use std::io::Read;
            let q = match question {
                Some(s) => s,
                None => io::read_to_string(io::stdin().take(4097))?,
            };
            ensure!(
                !q.trim().is_empty() && q.len() <= 4096,
                "Supply a question of 1 to 4096 bytes"
            );
            let hints = match model {
                Some(id) => analyst::Analyst::new(&id, None)?.evidence_hints(q.trim())?,
                None => V::Null,
            };
            println!(
                "{:#}",
                crate::evidence::suggest(q.trim(), &Settings::load()?, &hints)?
            );
        }
        Cmd::Alerts(a) => decisions::telegram::command(a)?,
        Cmd::Collection(c) | Cmd::Config(Config::Collection(c)) => c.run()?,
        Cmd::Collect {
            asset_class,
            dry_run,
            live_decision,
        } => {
            let settings = Settings::load()?;
            let p = settings.plan(&asset_class, true)?;
            if dry_run {
                println!("{}", serde_json::to_string_pretty(&p)?)
            } else {
                let mut bursts = collection::Bursts::default();
                let v = bursts.collect(&p, live_decision, false)?;
                research::validation::after_collection(&v);
                collection::expire(settings.retention_days)?;
                println!("{v:#}");
            }
        }
        Cmd::Run(a) => scan::run(a)?,
        Cmd::MetalReference => collection::metal_reference()?,
        Cmd::Watch(a) => scan::watch(a)?,
        Cmd::Resources => println!("{:#}", analyst::resources()?),
        Cmd::Dashboard {
            terminal,
            limit,
            port,
            preview,
        } => dashboard::run(terminal, limit, port, preview)?,
        Cmd::Config(Config::Hours { start, end, off }) => {
            if off {
                control::hours::set(&V::Null, None)?;
            } else if let (Some(start), Some(end)) = (start, end) {
                control::hours::set(&json!({"start": start, "end": end}), None)?;
            }
            println!("{:#}", control::hours::status()?);
        }
        Cmd::Config(Config::Show { plugins }) => {
            let p = if home().join("profile.json").exists() {
                profile()?
            } else {
                V::Null
            };
            println!(
                "{:#}",
                json!({"model":p["active_chat_model"],"alert_mode":p["notifications"]["mode"],"collection":Settings::load()?,"edge_rules":decisions::rules()?,"oms_connected":decisions::oms()?["connected"]})
            );
            if plugins {
                ensure!(
                    Command::new("openclaw")
                        .args(["plugins", "list"])
                        .status()?
                        .success(),
                    "Cannot list plugins"
                )
            }
        }
        Cmd::Config(Config::Edge(a)) => decisions::edge(a)?,
        Cmd::Config(Config::Connect(a)) => decisions::connect(a)?,
        Cmd::Memory(a) => decisions::memory(a)?,
        Cmd::Validate(a) => research::validation::cli(a)?,
        Cmd::Backtest(a) => research::backtest(a)?,
        Cmd::ScorePanel(a) => research::score_panel(a)?,
        Cmd::Research(a) => research::research(a)?,
        Cmd::Swarm(a) => research::swarm(a)?,
        Cmd::Verify(a) => verify::run(a)?,
        Cmd::Models(Models::List) => model_list()?,
        Cmd::Models(Models::Gpu { model, verify }) => {
            println!("{}", analyst::gpu_model(model.as_deref(), verify)?);
        }
        Cmd::Models(Models::Use { model_id }) => {
            require_model(&model_id)?;
            let mut p = profile()?;
            p["active_chat_model"] = json!(model_id);
            save_json(home().join("profile.json"), &p)?;
        }
        Cmd::Models(Models::Probe {
            model_id,
            bedrock_region,
        }) => println!("{:#}", analyst::probe(&model_id, &bedrock_region)?),
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_contract() {
        use clap::CommandFactory;
        Cli::command().debug_assert()
    }
}
