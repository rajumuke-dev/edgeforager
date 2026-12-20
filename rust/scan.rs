use crate::{
    analyst::{self, Analyst},
    collection, decisions, now,
    plan::{Plan, Settings},
    profile, research, save_json, state,
};
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value as V, json};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
#[derive(Args)]
pub struct Run {
    #[arg(long, default_value = "")]
    asset_class: String,
    #[arg(long)]
    live: bool,
    #[arg(long, default_value_t = 66205625)]
    block: u64,
    #[arg(long)]
    status_note: Option<String>,
    #[arg(long)]
    size_weth: Option<f64>,
    #[arg(long, default_value = "default")]
    strategy: String,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    live_decision: bool,
    /// Explicitly allow this selected Bedrock model to receive private data in AWS
    #[arg(long)]
    bedrock_region: Option<String>,
}
#[derive(Args)]
pub struct Watch {
    #[arg(long, default_value = "")]
    asset_class: String,
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..=86400))]
    interval: Option<u64>,
    #[arg(long, default_value_t = 0)]
    cycles: u64,
    #[arg(long, default_value = "watch")]
    strategy: String,
    #[arg(long)]
    no_live_decision: bool,
    #[arg(long)]
    bedrock_region: Option<String>,
}
fn model(p: &V) -> Result<&str> {
    p["active_chat_model"]
        .as_str()
        .context("Missing chat model")
}
fn checks(p: &V, plan: &Plan, strategy: &str) -> Result<()> {
    ensure!(
        regex::Regex::new("^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,79}$")?.is_match(strategy),
        "Invalid strategy"
    );
    if plan.asset() == "crypto" {
        ensure!(
            matches!(
                p["portfolio"]["order_size_weth"].as_f64(),
                Some(0.07 | 0.70)
            ),
            "Set a private size of 0.07 or 0.70 WETH"
        )
    }
    Ok(())
}
pub fn examine(
    bundle: &V,
    p: &V,
    strategy: &str,
    manager: &Analyst,
    live_decision: bool,
    probe: bool,
) -> Result<V> {
    let verify = !decisions::production(strategy);
    let rules = if verify {
        decisions::default_rules()
    } else {
        decisions::rules()?
    };
    let oms = if verify {
        json!({"connected":false})
    } else {
        decisions::oms()?
    };
    let mut private = p.clone();
    // Don't give the analyst conflicting venue hints from a pre-migration profile.
    if let Some(symbols) = bundle["instruments"].as_array() {
        let mut venues = std::collections::BTreeSet::new();
        let mut interests = std::collections::BTreeSet::new();
        for row in symbols {
            if let Some(v) = row["venue"].as_str() {
                venues.insert(v);
            }
            if let Some(v) = row["asset_class"].as_str() {
                interests.insert(v);
            }
        }
        if bundle["raw_quotes"].is_object() {
            venues.insert("base-dex");
            interests.insert("crypto");
        }
        private["interests"] = json!(interests);
        private["venues"] = json!(venues);
    }
    private
        .as_object_mut()
        .context("Missing profile")?
        .remove("notifications");
    let portfolio = &private["portfolio"];
    let fit = research::fit(bundle, portfolio)?;
    let alpha = research::alpha(bundle, &fit, portfolio, &rules, &oms)?;
    let recall = decisions::recall(bundle, strategy)?;
    let input = json!({"bundle":bundle,"profile":private,"fit":fit,"alpha_metrics":alpha,"edge_rules":rules,"oms_context":oms,"recall":recall,"verification":verify});
    let scored = chrono::Utc::now();
    let mut turn = manager.analyze(&input, live_decision, probe)?;
    turn["trace"]["scored_utc"] = json!(scored.to_rfc3339());
    turn["trace"]["returned_utc"] = turn["returned_utc"].take();
    research::validation::check_scan(&input, &mut turn)?;
    let card = decisions::validate(&input, &turn, strategy)?;
    Ok(json!({"card":card,"probes":turn["probes"],"rules":rules}))
}
fn cycle(
    p: &V,
    plan: &Plan,
    strategy: &str,
    manager: &Analyst,
    live_decision: bool,
    archive: Option<(u64, Option<&str>)>,
) -> Result<V> {
    checks(p, plan, strategy)?;
    let priority = fs::File::options()
        .create(true)
        .append(true)
        .open(state().join("scan-priority.lock"))?;
    priority.lock_shared()?;
    let active = tempfile::Builder::new()
        .prefix("scan-")
        .tempfile_in(state().join("activity"))?;
    active.as_file().lock()?;
    ensure!(!crate::stopping(), "Scan cancelled");
    let mut b = match archive {
        Some((block, note)) => collection::replay(block, note)?,
        None => collection::live(plan, live_decision)?,
    };
    ensure!(!crate::stopping(), "Scan cancelled");
    let dex = archive.is_none() && plan.asset() == "crypto" && decisions::production(strategy);
    if archive.is_none() {
        decisions::settle(&b, strategy)?;
    }
    if dex {
        b["deterministic_calc"] = research::snapshot(
            &b["raw_quotes"],
            p["portfolio"]["order_size_weth"]
                .as_f64()
                .context("Missing size")?,
            None,
        )?;
        b["public_content_sha256"] = b
            .as_object_mut()
            .unwrap()
            .remove("content_sha256")
            .unwrap_or_default();
    }
    let result = examine(&b, p, strategy, manager, live_decision, false)?;
    // A fresh observation must follow the decision. Every verdict uses
    // the same public two-size quote plan, including a rejected finding.
    let later = if dex {
        match refresh(&b) {
            Ok(quote) => Some(quote),
            Err(err) => {
                eprintln!("Base recheck unavailable. Alert withheld. {err:#}");
                None
            }
        }
    } else {
        None
    };
    let rechecked = dex.then(|| chrono::Utc::now().to_rfc3339());
    let settled = match &later {
        Some(v) => decisions::settle(v, strategy)?,
        None => json!([]),
    };
    let mut current = p.clone();
    current["notifications"] = profile()?["notifications"].clone();
    let card = &result["card"];
    ensure!(!crate::stopping(), "Scan cancelled before delivery");
    let delivery = decisions::deliver(card, later.as_ref(), &settled, &current, &result["rules"])?;
    // Checkpoints can involve several replays, outside the alert deadline.
    research::validation::after_collection(&b);
    let id = card["card_id"].as_str().context("Missing card ID")?;
    // Delivery has already happened. A report write failure must not make
    // this cycle look like a failed scan that should be retried.
    if let Err(err) = save_json(
        state().join("delivery").join(format!("{id}.json")),
        &json!({"card_id":id,"checked_utc":chrono::Utc::now().to_rfc3339(),
            "reason":delivery["reason"],"sent":delivery["delivered_externally"],
            "dex_screen":delivery["dex_screen"],"rechecked_utc":rechecked,"recheck_snapshot":later.as_ref().map(|v| &v["snapshot_id"])}),
    ) {
        eprintln!("Could not save notification details for the report. {err:#}");
    }
    println!(
        "{}",
        json!({"card":card,"delivery":delivery,"feed_errors":b["feed_errors"]})
    );
    Ok(
        json!({"card_id":card["card_id"],"verdict":card["verdict"],"alpha_score":card["alpha_metrics"]["alpha_score"],"delivery_reason":delivery["reason"],"dex_screen":delivery["dex_screen"]}),
    )
}
fn refresh(b: &V) -> Result<V> {
    let observed = b["raw_quotes"]["t"]
        .as_i64()
        .context("Missing Base quote time")?;
    let age = || chrono::Utc::now().timestamp_millis() - observed * 1000;
    let delay = decisions::refresh_after(age()).context("Base confirmation window elapsed")?;
    let until = Instant::now() + delay;
    while Instant::now() < until {
        ensure!(!crate::stopping(), "Recheck cancelled");
        thread::sleep(Duration::from_millis(100));
    }
    ensure!(!crate::stopping(), "Recheck cancelled");
    ensure!(
        age() < decisions::RECHECK_AGE * 1000,
        "Base confirmation window elapsed"
    );
    collection::live(&Plan::base_only(None), false)
}
pub fn run(a: Run) -> Result<()> {
    let mut p = profile()?;
    if let Some(name) = a.model {
        p["active_chat_model"] = json!(name)
    }
    if let Some(size) = a.size_weth {
        ensure!([0.07, 0.70].contains(&size), "Invalid WETH size");
        p["portfolio"]["order_size_weth"] = json!(size)
    }
    let s = Settings::load()?;
    let plan = s.plan(&a.asset_class, true)?;
    let archived = !a.live && plan.asset() == "crypto";
    ensure!(
        archived || a.status_note.is_none(),
        "Manual status notes require an archive"
    );
    checks(&p, &plan, &a.strategy)?;
    let region = a.bedrock_region.as_deref();
    analyst::validate_route(model(&p)?, region)?;
    let manager = Analyst::new(model(&p)?, region)?;
    cycle(
        &p,
        &plan,
        &a.strategy,
        &manager,
        a.live_decision,
        archived.then_some((a.block, a.status_note.as_deref())),
    )?;
    if !archived {
        collection::expire(s.retention_days)?
    }
    Ok(())
}

pub fn watch(a: Watch) -> Result<()> {
    let p = profile()?;
    let lock = fs::File::options()
        .append(true)
        .create(true)
        .open(state().join("watch.lock"))?;
    lock.try_lock().context("A watcher is already active")?;

    let first = Settings::load()?.plan(&a.asset_class, true)?;
    checks(&p, &first, &a.strategy)?;
    let mut manager = None;
    let specialist =
        !a.no_live_decision && p["use_decision_model"] == true && a.bedrock_region.is_none();
    let mut last_news = None::<(String, Instant)>;
    let mut count = 0;
    let mut failures = 0;
    let mut report = json!({"started_ts":now(),"cards_generated":[],"errors":[]});
    while !crate::stopping() && (a.cycles == 0 || count < a.cycles) {
        if crate::control::paused()? {
            if a.cycles == 1 {
                return Ok(());
            }
            // Release the managed model while parked. Keep the watch lock,
            // CLI options and remaining cycle count until resume or stop.
            manager = None;
            thread::sleep(Duration::from_millis(250));
            continue;
        }
        let start = Instant::now();
        let analyst = match &manager {
            Some(analyst) => analyst,
            None => manager.insert(Analyst::new(model(&p)?, a.bedrock_region.as_deref())?),
        };
        if crate::control::paused()? {
            continue;
        }
        count += 1;
        let s = Settings::load()?;
        let interval = a.interval.unwrap_or(s.interval);
        let full = s.plan(&a.asset_class, true)?;
        let key = serde_json::to_string(&full)?;
        let due = last_news
            .as_ref()
            .is_none_or(|(k, t)| *k != key || t.elapsed().as_secs() >= s.news_interval);
        let plan = if due {
            full
        } else {
            s.plan(&a.asset_class, false)?
        };
        eprintln!(
            "Cycle {count} · {} · news {}",
            plan.asset(),
            if due { "on" } else { "deferred" }
        );
        let (field, row) = match cycle(&p, &plan, &a.strategy, analyst, specialist, None) {
            Ok(row) => {
                if due {
                    last_news = Some((key, start))
                }
                collection::expire(s.retention_days)?;
                ("cards_generated", row)
            }
            Err(_) if crate::stopping() => break,
            Err(err) => {
                failures += 1;
                eprintln!("Cycle failed. {err:#}");
                (
                    "errors",
                    json!({"cycle":count,"ts":now(),"error":err.to_string()}),
                )
            }
        };
        let items = report[field].as_array_mut().unwrap();
        items.push(row);
        if items.len() > 200 {
            items.remove(0);
        }
        report["asset_class"] = json!(plan.asset());
        report["cycles_completed"] = json!(count - failures);
        report["cycles_failed"] = json!(failures);
        report["updated_ts"] = json!(now());
        save_json(state().join("audit/watch_soak.json"), &report)?;
        if count == a.cycles {
            break;
        }
        let sleep = Duration::from_secs(interval)
            .saturating_sub(start.elapsed())
            .max(Duration::from_secs(1));
        let until = Instant::now() + sleep;
        while !crate::stopping() && !crate::control::paused()? && Instant::now() < until {
            thread::sleep(Duration::from_millis(250))
        }
    }
    report["stopped_utc"] = json!(chrono::Utc::now().to_rfc3339());
    save_json(state().join("audit/watch_soak.json"), &report)?;
    ensure!(
        count == 0 || failures < count,
        "All {failures} cycles failed"
    );
    Ok(())
}
