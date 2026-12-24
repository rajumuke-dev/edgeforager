mod admission;
pub(crate) mod prices;
mod schedule;
use crate::{
    analyst::{self, Analyst},
    collection, decisions, now,
    plan::{Plan, Settings},
    profile, research, save_json, state,
};
use anyhow::{Context, Result, ensure};
use clap::Args;
use schedule::Feed;
use serde_json::{Value as V, json};
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// Public scan count, or zero to run continuously. Busy analysts take the newest pending snapshot.
    #[arg(long, default_value_t = 0)]
    cycles: u64,
    /// For a timer service, keep collecting on schedule until the analyst catches up.
    #[arg(long, conflicts_with = "cycles")]
    until_idle: bool,
    #[arg(long, default_value = "watch")]
    strategy: String,
    #[arg(long)]
    no_live_decision: bool,
    #[arg(long)]
    bedrock_region: Option<String>,
}
impl Watch {
    pub fn continuous(&self) -> bool {
        self.cycles == 0 && !self.until_idle
    }
}
fn model(p: &V) -> Result<&str> {
    p["active_chat_model"]
        .as_str()
        .context("Missing chat model")
}
fn checks(p: &V, plan: &Plan, strategy: &str) -> Result<()> {
    static STRATEGY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new("^[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,79}$").unwrap()
    });
    ensure!(STRATEGY.is_match(strategy), "Invalid strategy");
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
fn relative_trigger(q: &str) -> Option<f64> {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)\bor\s+diverge(?:s)?\s+(?:at least\s+)?([0-9]+(?:\.[0-9]+)?)\s*(?:pp|percentage points?)\s+(?:from|vs\.?)\s+QQQ\b"
    ).unwrap()
    });
    RE.captures(q)?[1]
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.)
}
#[test]
fn divergence_must_be_an_explicit_alternative() {
    assert_eq!(
        relative_trigger("A stock moves 2% or diverges at least 2.25 pp from QQQ"),
        Some(2.25)
    );
    assert_eq!(relative_trigger("CRWV or ORCL must diverge from QQQ"), None);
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
    let q = p["research_mandate"].as_str().unwrap_or("").trim();
    if !verify && bundle["source_mode"] == "live-openshell-a" && !crate::evidence::generic(q) {
        // Model-generated feed suggestions belong in the settings preview.
        // Do not turn unrelated suggestions into mandatory live gates.
        let mut plan = crate::evidence::audit(q, bundle, &V::Null);
        // Preserve alias resolution for questions without a recognized target.
        if plan["stocks"] == json!([])
            && plan["commodities"] == json!([])
            && plan["base"] == false
            && plan["events"] == false
            && let Ok(hints) = manager.evidence_hints(q)
        {
            plan = crate::evidence::audit(q, bundle, &hints);
            plan["semantic"] = json!(true);
        } else {
            plan["semantic"] = json!(false);
        }
        private["evidence_plan"] = plan;
    }
    // Allow divergence only when the question explicitly asks for it.
    if bundle["asset_class"] == "stocks"
        && private["portfolio"].is_object()
        && let Some(min) = relative_trigger(q)
    {
        private["portfolio"]["relative_trigger_pp"] = json!(min);
    }
    let portfolio = &private["portfolio"];
    let fit = research::fit(bundle, portfolio)?;
    let mut alpha = research::alpha(bundle, &fit, portfolio, &rules, &oms)?;
    if let Some(gap) = crate::evidence::corroboration_gap(q, bundle, &alpha["ranked_universe"][0])
        && let Some(missing) = private["evidence_plan"]["missing"].as_array_mut()
    {
        missing.push(json!(gap));
    }
    if private["evidence_plan"]["missing"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        alpha["evidence_incomplete"] = json!(true);
        alpha["evidence_gaps"] = private["evidence_plan"]["missing"].clone();
    }
    let (recall, outcomes) = decisions::scan_recall(bundle, strategy, &private)?;
    let input = json!({"bundle":bundle,"profile":private,"fit":fit,"alpha_metrics":alpha,"edge_rules":rules,"oms_context":oms,"recall":recall,"prior_outcomes":outcomes,"verification":verify});
    let scored = chrono::Utc::now();
    let mut turn = manager.analyze(&input, live_decision, probe)?;
    turn["trace"]["scored_utc"] = json!(scored.to_rfc3339());
    turn["trace"]["returned_utc"] = turn["returned_utc"].take();
    research::validation::check_scan(&input, &mut turn)?;
    let card = decisions::validate(&input, &turn, strategy)?;
    Ok(json!({"card":card,"probes":turn["probes"],"rules":rules}))
}
// Include analyst startup in the scan so a slow model load does not
// look like idle time between collection and the first decision.
fn scan_activity() -> Result<tempfile::NamedTempFile> {
    let active = tempfile::Builder::new()
        .prefix("scan-")
        .tempfile_in(state().join("activity"))?;
    active.as_file().lock()?;
    Ok(active)
}
fn cycle(
    p: &V,
    plan: &Plan,
    strategy: &str,
    manager: &Analyst,
    live_decision: bool,
    mut b: V,
    feed: Option<&Feed>,
) -> Result<V> {
    checks(p, plan, strategy)?;
    let priority = fs::File::options()
        .create(true)
        .append(true)
        .open(state().join("scan-priority.lock"))?;
    priority.lock_shared()?;
    ensure!(!crate::stopping(), "Scan cancelled");
    let dex = feed.is_some() && plan.asset() == "crypto" && decisions::production(strategy);
    if feed.is_some() {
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
    let later = if dex {
        feed.and_then(|f| f.confirmation(&result["card"]))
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
        json!({"card_id":card["card_id"],"verdict":card["verdict"],"invalid_output":card["rejected_by_validator"]==true || card["sandbox_checks_matched"]==false,"alpha_score":card["alpha_metrics"]["alpha_score"],"delivery_reason":delivery["reason"],"dex_screen":delivery["dex_screen"]}),
    )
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
    if archived {
        let _active = scan_activity()?;
        let manager = Analyst::new(model(&p)?, region)?;
        cycle(
            &p,
            &plan,
            &a.strategy,
            &manager,
            a.live_decision,
            collection::replay(a.block, a.status_note.as_deref())?,
            None,
        )?;
        return Ok(());
    }
    live(
        &p,
        &Watch {
            asset_class: a.asset_class,
            interval: None,
            cycles: 1,
            until_idle: false,
            strategy: a.strategy,
            no_live_decision: !a.live_decision,
            bedrock_region: a.bedrock_region,
        },
        false,
    )
}

pub fn watch(a: Watch) -> Result<()> {
    let p = profile()?;
    let lock = fs::File::options()
        .append(true)
        .create(true)
        .open(state().join("watch.lock"))?;
    lock.try_lock().context("A watcher is already active")?;

    // In roster mode checks run independently for each mandate, so a
    // missing Base order size cannot block an unrelated stock scan.
    if !a.asset_class.is_empty() {
        checks(
            &p,
            &Settings::load()?.plan(&a.asset_class, true)?,
            &a.strategy,
        )?;
    }
    if !a.asset_class.is_empty() || a.bedrock_region.is_some() || !crate::mandates::prices_only()? {
        analyst::validate_route(model(&p)?, a.bedrock_region.as_deref())?;
    }
    // Keep the watcher lock and CLI options overnight. Start with a fresh
    // feed in the morning so no queued quote or Base check crosses the gap.
    loop {
        if a.continuous() && !crate::control::wait_for_hours()? {
            return Ok(());
        }
        let result = live(&p, &a, true);
        if !crate::control::closed_for_hours() {
            return result;
        }
        if !a.continuous() {
            return Ok(());
        }
    }
}

// Unblock the other side even if a worker unwinds during a scan.
struct SignalOnExit<'a>(Option<&'a AtomicBool>);
impl Drop for SignalOnExit<'_> {
    fn drop(&mut self) {
        if let Some(flag) = self.0 {
            flag.store(true, Ordering::Release);
        }
    }
}

fn live(p: &V, a: &Watch, watch: bool) -> Result<()> {
    let specialist = !a.no_live_decision
        && (!watch || (p["use_decision_model"] == true && a.bedrock_region.is_none()));
    // A running watch can gain a model-backed mandate after startup.
    // Check the route and memory before its first collection, even if the
    // watcher started with just a price mandate and no model installed.
    let mut reserve = None;
    let admission = |persist| -> Result<V> {
        if !watch {
            return Ok(V::Null);
        }
        if reserve.is_none() {
            analyst::validate_route(model(p)?, a.bedrock_region.as_deref())?;
            let specs = analyst::models()?;
            let spec = &specs[model(p)?];
            reserve = Some(
                (spec["backend"] == "llama-server")
                    .then(|| analyst::model_reserve_bytes(spec))
                    .transpose()?,
            );
        }
        match reserve.flatten() {
            Some(bytes) => admission::check(bytes, specialist, persist),
            None => Ok(V::Null),
        }
    };
    let feed = Feed::new(a.until_idle);
    thread::scope(|scope| {
        let collector = scope.spawn(|| {
            let _close = SignalOnExit(Some(&feed.closed));
            schedule::produce(
                &feed,
                &a.asset_class,
                a.cycles,
                a.interval,
                specialist,
                watch,
                admission,
            )
        });
        let result = {
            let mut cancel = SignalOnExit((a.cycles == 0).then_some(&feed.shutdown));
            let result = consume(&feed, p, a, specialist, watch);
            // A normal timer handoff still owes its last Base checkpoints.
            if feed.draining() {
                cancel.0 = None;
            }
            result
        };
        collector
            .join()
            .map_err(|_| anyhow::anyhow!("Public collector panicked"))??;
        result
    })
}

// A new timer process can inherit heat from previous work. Check the first
// turn too. Admission and the running guard still enforce the hard limits.
fn has_headroom(s: &V) -> bool {
    s["dgx_spark"] != true
        || (s["gpu_temperature_c"].as_f64().is_some_and(|t| t < 60.)
            && s["thermal_temperature_c"].as_f64().is_none_or(|t| t < 70.))
}

fn cool_before_turn() -> Result<()> {
    for _ in 0..30 {
        let s = analyst::resources()?;
        if has_headroom(&s) || crate::stopping() || crate::control::paused()? {
            break;
        }
        thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}

fn failure(count: u64, err: &anyhow::Error, captured: bool) -> V {
    let msg = err.to_string();
    let category = if msg.contains("Not enough available memory") {
        "Memory pressure"
    } else if msg.contains("No requested instruments") {
        "No instruments returned"
    } else if msg.contains("context window exceeded") {
        "Model context exceeded"
    } else if msg == analyst::TEMPERATURE_LIMIT {
        analyst::TEMPERATURE_LIMIT
    } else if msg.contains("timed out") {
        "Timeout"
    } else if msg.contains("llama-server") {
        "Model startup"
    } else if captured {
        "Analysis failed"
    } else {
        "Collection failed"
    };
    let r = analyst::resources().unwrap_or_default();
    json!({"cycle":count,"ts":now(),"error":category,"category":category,"resources":{
        "available_bytes":r["memory_available_bytes"],"gpu_c":r["gpu_temperature_c"],"thermal_c":r["thermal_temperature_c"]}})
}

fn attempt_status(row: &V, captured: bool) -> &'static str {
    match row["status"].as_str() {
        Some("Deferred") => return "Deferred",
        Some("Missing prices") => return "Missing prices",
        Some("Stale prices") => return "Stale prices",
        Some("Waiting for market") => return "Waiting for market",
        _ => {}
    }
    let error = row["error"].as_str();
    match error {
        Some(s) if s.contains("context window exceeded") || s == "Model context exceeded" => {
            "Model context exceeded"
        }
        Some(_) if !captured => "Collection failed",
        Some(analyst::TEMPERATURE_LIMIT) => "Temperature limit reached",
        Some(_) => "Analysis failed",
        None if row["invalid_output"] == true => "Validation failed",
        None => "Completed",
    }
}

#[test]
fn watcher_checks_cooling_and_reports_thermal_stops() {
    let mut sample = json!({"dgx_spark":true,"gpu_temperature_c":59,"thermal_temperature_c":69});
    assert!(has_headroom(&sample));
    sample["gpu_temperature_c"] = json!(60);
    assert!(!has_headroom(&sample));
    sample["gpu_temperature_c"] = json!(59);
    sample["thermal_temperature_c"] = json!(70);
    assert!(!has_headroom(&sample));
    assert!(has_headroom(&json!({"dgx_spark":false})));
    let row = json!({"error":analyst::TEMPERATURE_LIMIT});
    assert_eq!(attempt_status(&row, true), "Temperature limit reached");
    assert_eq!(attempt_status(&row, false), "Collection failed");
    assert_eq!(
        attempt_status(&json!({"error":"private details"}), true),
        "Analysis failed"
    );
}

// The invocation summary is replaced by the next timer tick. Retain a
// per-revision last result and a small, sanitized append-only run ledger.
fn record_attempt(m: &crate::mandates::Mandate, row: &V, snapshot: Option<&V>) -> Result<()> {
    use std::io::Write;
    let path = state()
        .join("audit/runs")
        .join(format!("{}.json", crate::digest(&m.id)));
    let status = attempt_status(row, snapshot.is_some());
    let mut item = json!({"mandate_id":m.id,"revision":m.revision(),"time":chrono::Utc::now().to_rfc3339(),
        "status":status,"card_id":row["card_id"],"verdict":row["verdict"],
        "snapshot_id":snapshot.map(|b|&b["snapshot_id"]),"captured":snapshot.map(|b|&b["first_seen_utc"])});
    let prior = crate::read_json(&path).unwrap_or_default();
    let same = prior["revision"] == item["revision"];
    let epoch = crate::control::epoch();
    item["epoch"] = json!(epoch);
    if same {
        for k in ["last_success", "last_fresh", "last_fresh_card"] {
            item[k] = prior[k].clone();
        }
    }
    if status == "Completed" {
        item["last_success"] = item["time"].clone();
        item["last_fresh"] = item["time"].clone();
        item["last_fresh_card"] = item["card_id"].clone();
    }
    if status == "Completed" || status == "Waiting for market" {
        item["failures"] = json!(0);
    } else {
        let count = if same && prior["epoch"] == epoch {
            prior["failures"].as_u64().unwrap_or(0)
        } else {
            0
        };
        item["failures"] = json!(count.saturating_add(1));
    }
    for k in [
        "deferred",
        "stale",
        "missing",
        "oldest_quote",
        "category",
        "resources",
        "event_moves",
    ] {
        if !row[k].is_null() {
            item[k] = row[k].clone();
        }
    }
    item["feed_errors"] = json!(
        snapshot
            .and_then(|b| b["feed_errors"].as_array())
            .map(Vec::len)
    );
    save_json(path, &item)?;
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(state().join("audit/mandate_runs.jsonl"))?;
    log.write_all(format!("{item}\n").as_bytes())?;
    Ok(())
}

fn consume(feed: &Feed, p: &V, a: &Watch, specialist: bool, watch: bool) -> Result<()> {
    let mut manager = None;
    let mut count = 0;
    let mut skipped = 0;
    let mut failures = 0;
    let mut report = json!({"started_ts":now(),"cards_generated":[],"price_checks":[],"skipped_checks":[],"errors":[]});
    while !crate::stopping() {
        let done = feed.closed.load(Ordering::Acquire);
        let sample = feed.pending.lock().unwrap().take();
        let Some(sample) = sample else {
            if done {
                break;
            }
            if watch && crate::control::paused()? {
                manager = None;
            }
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        skipped += sample.number - count - 1;
        count = sample.number;
        let mut succeeded = false;
        let mut failed = false;
        let multi = sample.observations.len() > 1;
        for mut observation in sample.observations {
            observation.finish();
            let plan = &observation.plan;
            report["asset_class"] = json!(if multi { "multiple" } else { plan.asset() });
            for mandate in std::mem::take(&mut observation.mandates) {
                if crate::stopping() || (watch && crate::control::paused()?) {
                    break;
                }

                if let Some(m) = &mandate
                    && crate::mandates::current(&m.id, &m.revision())?.is_none()
                {
                    continue;
                }
                let local = mandate.as_ref().map(|m| m.for_analysis(p));
                let scoped = local.as_ref().unwrap_or(p);
                let newer = mandate.as_ref().and_then(|m| feed.newer(m));
                let (capture, plan, bundle) = match &newer {
                    Some((n, p, b)) => (*n, p, Ok(b)),
                    None => (count, plan, observation.result.as_ref()),
                };
                let result = (|| -> Result<V> {
                    let mut bundle = bundle.map_err(|err| anyhow::anyhow!("{err:#}"))?.clone();
                    if plan.event_moves() {
                        if let Some(m) = &mandate
                            && watch
                            && decisions::production(&a.strategy)
                        {
                            return decisions::movers::check(m, &bundle);
                        }
                        let summary = json!({"contracts":bundle["prices"].as_object().map(|v|v.len()),"feed_errors":bundle["feed_errors"]});
                        println!("{summary}");
                        return Ok(json!({"event_moves":summary}));
                    }
                    if watch {
                        if let Some(gap) = prices::gap(plan, &bundle, now()) {
                            decisions::settle(&bundle, &a.strategy)?;
                            return Ok(gap);
                        }
                        if bundle["deferred"].is_object() {
                            manager = None;
                            decisions::settle(&bundle, &a.strategy)?;
                            return Ok(json!({"status":"Deferred","deferred":bundle["deferred"]}));
                        }
                        if specialist {
                            cool_before_turn()?;
                        }
                        if let Some(m) = &mandate
                            && crate::mandates::current(&m.id, &m.revision())?.is_none()
                        {
                            return Ok(json!({"paused":true}));
                        }
                        if crate::stopping() || crate::control::paused()? {
                            return Ok(json!({"paused":true}));
                        }
                        if let Some(gap) = prices::gap(plan, &bundle, now()) {
                            return Ok(gap);
                        }
                    }
                    if let Some(m) = &mandate
                        && plan.rss.is_empty()
                        && !m.settings.rss.is_empty()
                        && plan.asset() != "crypto"
                    {
                        // Keep cached items separate from public receipts and catalyst scores.
                        if let Ok(items) = research::history::cached_news(&bundle, &m.settings.rss)
                        {
                            bundle["cached_news"] = json!(items);
                        }
                    }
                    checks(scoped, plan, &a.strategy)?;
                    let _active = scan_activity()?;
                    let analyst = match &manager {
                        Some(existing) => existing,
                        None => manager
                            .insert(Analyst::new(model(scoped)?, a.bedrock_region.as_deref())?),
                    };
                    cycle(
                        scoped,
                        plan,
                        &a.strategy,
                        analyst,
                        specialist,
                        bundle,
                        Some(feed),
                    )
                })();
                if !watch {
                    return result.map(|_| ());
                }
                let (field, mut row) = match result {
                    Ok(row) if row["paused"] == true => break,
                    Ok(row) if row["event_moves"].is_object() => {
                        if row["status"].is_string() || row["error"].is_string() {
                            failed = true;
                        } else {
                            succeeded = true;
                        }
                        ("price_checks", row)
                    }
                    Ok(row) if row["status"].is_string() => {
                        if row["status"] == "Waiting for market" {
                            succeeded = true;
                        } else {
                            failed = true;
                        }
                        ("skipped_checks", row)
                    }
                    Ok(row) => {
                        if row["invalid_output"] == true {
                            failed = true;
                        } else {
                            succeeded = true;
                        }
                        ("cards_generated", row)
                    }
                    Err(_) if crate::stopping() => break,
                    Err(err) => {
                        manager = None;
                        failed = true;
                        eprintln!("Cycle failed. {err:#}");
                        ("errors", failure(count, &err, bundle.is_ok()))
                    }
                };
                row["collection_cycle"] = json!(capture);
                row["mandate_id"] = scoped["mandate_id"].clone();
                row["asset_class"] = json!(plan.asset());
                if let Some(m) = &mandate
                    && let Err(e) = record_attempt(m, &row, bundle.ok())
                {
                    eprintln!("Could not save mandate status. {e}");
                }
                let items = report[field].as_array_mut().unwrap();
                items.push(row);
                if items.len() > 200 {
                    items.remove(0);
                }
            }
        }
        if !crate::stopping() && decisions::digest_due().is_err() {
            eprintln!("Could not check the alert digest.");
        }
        if !failed && !succeeded {
            skipped += 1;
        }
        if failed && !succeeded {
            failures += 1;
        }
        if failed && succeeded {
            report["partial_cycles"] = json!(report["partial_cycles"].as_u64().unwrap_or(0) + 1);
        }
        report["cycles_completed"] = json!(count - skipped - failures);
        report["cycles_skipped"] = json!(skipped);
        report["cycles_failed"] = json!(failures);
        report["updated_ts"] = json!(now());
        save_json(state().join("audit/watch_soak.json"), &report)?;
        if count == a.cycles || feed.caught_up(count) {
            break;
        }
    }
    // The collector can still be checking both sizes after the last private
    // turn. Advertise the idle model only after it has actually been released.
    drop(manager);
    if let Ok(id) = std::env::var("INVOCATION_ID") {
        report["scan_invocation"] = json!(id);
    }
    report["stopped_utc"] = json!(chrono::Utc::now().to_rfc3339());
    save_json(state().join("audit/watch_soak.json"), &report)?;
    ensure!(
        failures == 0 || failures < count - skipped,
        "All {failures} cycles failed"
    );
    Ok(())
}
