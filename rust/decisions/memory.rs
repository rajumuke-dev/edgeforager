//! Append-only, point-in-time evidence. Only a first, verified later quote
//! can create a lesson. Manual grades stay in the audit ledger.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Write},
    os::unix::fs::OpenOptionsExt,
};
fn ledger(name: &str) -> Result<Vec<Value>> {
    records(&state().join("memory").join(name))
}
fn records(path: &Path) -> Result<Vec<Value>> {
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    let mut v = vec![];
    for line in BufReader::new(fs::File::open(path)?).lines() {
        let line = line?;
        if !line.trim().is_empty() {
            v.push(serde_json::from_str(&line)?);
        }
    }
    Ok(v)
}
pub(super) fn append(path: &Path, row: &Value) -> Result<()> {
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(format!("{row}\n").as_bytes())?;
    f.sync_data()?;
    Ok(())
}
fn visible(r: &Value, b: &Value, strategy: &str) -> bool {
    let name = strval(&r["strategy_id"]);
    if name.is_empty()
        || (if strategy.is_empty() {
            !production(name)
        } else {
            name != strategy
        })
        || r["source_mode"] != b["source_mode"]
        || (b["asset_class"] != "all" && b["asset_class"] != r["asset_class"])
    {
        return false;
    }
    let later = r["available_block"].as_u64();
    let block_ok = later.is_some_and(|n| {
        r["block"].as_u64().is_some_and(|x| n > x)
            && (b["block"].is_null() || b["block"].as_u64().is_some_and(|cutoff| n < cutoff))
    });
    match strval(&r["source_mode"]) {
        "archive" | "pinned-openshell-a" => r["verification"] == "archive-route" && block_ok,
        LIVE => {
            let Some(t) = stamp(&r["settled_utc"]) else {
                return false;
            };
            if r["verification"] != "live-quote"
                || stamp(&b["first_seen_utc"]).is_none_or(|cut| t >= cut)
            {
                return false;
            }
            let q = &r["quote_evidence"];
            q["kind"] != "base-dex" || (q["entry_eligible"] == true && block_ok)
        }
        _ => false,
    }
}
pub fn recall(bundle: &Value, strategy: &str) -> Result<Value> {
    Ok(scan_recall(bundle, strategy, &Value::Null)?.0)
}

fn same_mandate(row: &Value, profile: &Value) -> bool {
    profile["mandate_id"].is_null()
        || (row["mandate_id"] == profile["mandate_id"]
            && row["mandate_revision"] == profile["mandate_revision"])
}
pub fn scan_recall(bundle: &Value, strategy: &str, profile: &Value) -> Result<(Value, Vec<Value>)> {
    let live = bundle["source_mode"] == LIVE;
    let mut all = ledger("settlements.jsonl")?;
    if live {
        all.retain(|r| same_mandate(r, profile));
    }
    let selected: Vec<_> = all
        .iter()
        .filter(|r| visible(r, bundle, strategy))
        .collect();
    let index: HashMap<_, _> = selected
        .iter()
        .map(|&r| (strval(&r["card_id"]), r))
        .collect();
    let lessons: Vec<_> = ledger("lessons.jsonl")?
        .into_iter()
        .filter(|l| {
            index.get(strval(&l["card_id"])).is_some_and(|r| {
                r.as_object()
                    .is_some_and(|map| map.iter().all(|(k, v)| &l[k] == v))
            })
        })
        .collect();
    let count = |label: &str| {
        selected
            .iter()
            .filter(|r| r["outcome_class"] == label)
            .count()
    };
    let errors: Vec<_> = selected
        .iter()
        .filter_map(|r| number(&r["prediction_error_bps"]))
        .collect();
    let in_scope: Vec<_> = all
        .iter()
        .filter(|r| {
            let name = strval(&r["strategy_id"]);
            !name.is_empty()
                && (if strategy.is_empty() {
                    production(name)
                } else {
                    name == strategy
                })
                && r["source_mode"] == bundle["source_mode"]
                && (bundle["asset_class"] == "all" || bundle["asset_class"] == r["asset_class"])
        })
        .collect();
    let ineligible_rejects = in_scope
        .iter()
        .filter(|r| r["outcome_class"] == "INELIGIBLE")
        .count();
    let track = json!({"total_settled":selected.len(),"all_settled_count":in_scope.len(),"ineligible_rejects":ineligible_rejects,"hits":count("HIT"),"false_positives":count("FALSE_POSITIVE"),
        "correct_rejects":count("CORRECT_REJECT"),"missed_opportunities":count("MISSED_OPPORTUNITY"),
        "avg_prediction_error_bps":round2(errors.iter().sum::<f64>()/errors.len().max(1) as f64)});
    let trim = |r: &Value, lesson: bool| {
        let mut v = json!({});
        for k in [
            "card_id",
            "block",
            if live {
                "settled_utc"
            } else {
                "available_block"
            },
            "asset_class",
            "instrument",
            "original_verdict",
            "outcome_class",
            "expected_edge_bps",
            "realized_edge_bps",
        ] {
            v[k] = r[k].clone();
        }
        if lesson {
            v["lesson"] = r["lesson"].clone();
        }
        v
    };
    let recent = selected
        .iter()
        .rev()
        .take(256)
        .map(|r| trim(r, false))
        .collect();
    Ok((
        json!({"production":live&&(strategy.is_empty()||production(strategy)),"track_record":track,"all_lessons_count":lessons.len(),
        "relevant_lessons":lessons.iter().skip(lessons.len().saturating_sub(10)).map(|l|trim(l,true)).collect::<Vec<_>>(),
        "settled_records":selected.iter().skip(selected.len().saturating_sub(10)).map(|r|trim(r,false)).collect::<Vec<_>>() }),
        recent,
    ))
}

pub fn memory_md(view: &Value) -> String {
    let mut text = format!(
        "# EdgeForager validated research memory\n\nPaper quotes do not establish fills or profit.\n\n## Track record\n\n{}\n\n## Lessons\n",
        view["track_record"]
    );
    for l in rows(&view["relevant_lessons"]) {
        text.push_str(&format!(
            "- {} · {} · {}\n",
            strval(&l["instrument"]),
            strval(&l["outcome_class"]),
            strval(&l["lesson"])
        ));
    }
    text
}

fn outcome(
    card: &Value,
    net: f64,
    note: &str,
    reference: &str,
    evidence: Value,
    block: Option<u64>,
    manual_lesson: Option<&str>,
) -> Result<Value> {
    let a = &card["alpha_metrics"];
    ensure!(
        validated(card) && !matches!(strval(&a["direction"]), "EVENT_WATCH" | "FLAT"),
        "Unvalidated or watch-only card"
    );
    let expected = number(&a["expected_edge_bps"]).context("Missing expected edge")?;
    let net = round2(net);
    let error = round2(net - expected);
    ensure!(
        net.is_finite() && error.is_finite(),
        "Invalid realized edge"
    );
    let verification = if evidence.is_object() {
        "live-quote"
    } else if block.is_some() {
        "archive-route"
    } else {
        "manual"
    };
    let class = if evidence["kind"] == "base-dex" && evidence["entry_eligible"] != true {
        "INELIGIBLE"
    } else if card["verdict"] == "REVIEW" {
        if net > 0. { "HIT" } else { "FALSE_POSITIVE" }
    } else if net >= 15. {
        "MISSED_OPPORTUNITY"
    } else {
        "CORRECT_REJECT"
    };
    let mut row = json!({"settled_utc":Utc::now().to_rfc3339(),"card_id":card["card_id"],"snapshot_id":card["snapshot_id"],
        "mandate_id":card["mandate_id"],"mandate_revision":card["mandate_revision"],
        "block":card["block"],"available_block":block,"quote_evidence":evidence,"verification":verification,
        "source_mode":card["source_mode"],"strategy_id":card["strategy_id"],"asset_class":a.get("asset_class").unwrap_or(&card["asset_class"]),
        "instrument":evidence.get("symbol").unwrap_or(&a["instrument"]),"original_verdict":card["verdict"],
        "expected_edge_bps":expected,"realized_edge_bps":net,"prediction_error_bps":error,
        "outcome_class":class,"later_ref":reference,"market_note":note});
    let mut lesson = Value::Null;
    if verification == "manual" {
        row["manual_lesson"] = json!(manual_lesson);
    } else if matches!(class, "FALSE_POSITIVE" | "MISSED_OPPORTUNITY") {
        let verb = if class == "FALSE_POSITIVE" {
            "Overestimated"
        } else {
            "Underestimated"
        };
        lesson = row.clone();
        lesson["lesson"] = json!(format!("{verb} edge by {:.2} bps. {note}", error.abs()));
    }
    Ok(json!({"settlement":row,"lesson":lesson}))
}

fn persist(result: &Value) -> Result<bool> {
    Ok(!commit(&state().join("memory"), vec![result.clone()])?.is_empty())
}

// Hold the same flock as the legacy writer. Check all candidates under a
// single lock in chronological order so a duplicated quote settles once.
fn commit(dir: &Path, candidates: Vec<Value>) -> Result<Vec<Value>> {
    if candidates.is_empty() {
        return Ok(candidates);
    }
    fs::create_dir_all(dir)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join(".settlement.lock"))?;
    lock.lock()?;
    let path = dir.join("settlements.jsonl");
    let mut ids = HashSet::new();
    let mut keys = HashSet::new();
    for r in records(&path)? {
        ids.insert(strval(&r["card_id"]).to_owned());
        if let Some(k) = r["quote_evidence"]["entry_key"].as_str() {
            keys.insert(k.to_owned());
        }
    }
    let mut accepted = Vec::new();
    for result in candidates {
        let row = &result["settlement"];
        let id = row["card_id"].as_str().context("Missing card ID")?;
        let key = row["quote_evidence"]["entry_key"].as_str();
        if ids.contains(id) || key.is_some_and(|k| keys.contains(k)) {
            continue;
        }
        ids.insert(id.to_owned());
        if let Some(k) = key {
            keys.insert(k.to_owned());
        }
        append(&path, row)?;
        if !result["lesson"].is_null() {
            append(&dir.join("lessons.jsonl"), &result["lesson"])?;
        }
        accepted.push(result);
    }
    Ok(accepted)
}

fn cards(include: impl Fn(&str) -> bool) -> Result<Vec<Value>> {
    let dir = state().join("cards");
    if !dir.try_exists()? {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for file in fs::read_dir(dir)? {
        let file = file?;
        let path = file.path();
        if file.file_type()?.is_file()
            && path.extension().is_some_and(|ext| ext == "json")
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(&include)
            && let Ok(card) = read_json(&path)
            && path.file_stem().and_then(|s| s.to_str()) == card["card_id"].as_str()
        {
            out.push(card);
        }
    }
    Ok(out)
}

// Keep separators compatible with historical entry keys and alert receipts.
pub(super) fn identity(values: &[Value]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

pub(super) fn route<'a>(card: &'a Value, raw: &Value) -> Result<(Value, &'a str, &'a str, f64)> {
    let nums = &card["authoritative_numbers"];
    let buy = strval(&nums["route"]["buy_pool"]);
    let sell = strval(&nums["route"]["sell_pool"]);
    let size = number(&nums["matched_size_weth"]).context("Missing WETH size")?;
    ensure!(
        [0.07, 0.7].contains(&size)
            && [buy, sell]
                .iter()
                .all(|p| matches!(*p, "U1" | "U5" | "P1" | "P5"))
            && buy[..1] != sell[..1],
        "Invalid original route"
    );
    Ok((
        research::snapshot(raw, size, Some((buy, sell)))?,
        buy,
        sell,
        size,
    ))
}

fn dex(card: &Value, b: &Value, imported: i64, now_ms: i64) -> Option<Value> {
    let n = &card["authoritative_numbers"];
    let a = &card["alpha_metrics"];
    let raw = &b["raw_quotes"];
    let start = stamp(&card["observed_utc"])?;
    let seen = stamp(&card["first_seen_utc"])?;
    let decision = stamp(&card["created_utc"])?;
    let later = raw["t"].as_i64()?.checked_mul(1000)?;
    let prev = card["block"].as_u64()?;
    let next = raw["b"].as_u64()?;
    if !matches!(strval(&b["asset_class"]), "crypto" | "all")
        || !matches!(strval(&b["venue"]), "base-dex" | "all")
        || a["asset_class"] != "crypto"
        || a["direction"] != "CROSS_VENUE_ARB"
        || !positive(&n["notional_usd"])
        || prev == 0
        || next <= prev
        || raw["b"] != b["block"]
        || stamp(&b["observed_utc"])? != later
        || !(0 < start
            && start <= seen
            && seen <= decision
            && decision < later
            && later <= imported
            && imported <= now_ms)
        || now_ms - later > 1000 * CAPTURE_AGE
        || seen - start > 1000 * CAPTURE_AGE
        || later - start < 1000 * RECHECK_SECONDS
        || imported - start > 1000 * RECHECK_AGE
    {
        return None;
    }
    let (calc, buy, sell, size) = route(card, raw).ok()?;
    let mut q = calc["sizes"][format!("{size:.2}")].clone();
    let net = number(&q["net_usdc"])?;
    let edge = round2(net / number(&q["buy_usdc"])? * 10000.);
    let key = identity(&[
        card["strategy_id"].clone(),
        json!("base-dex"),
        json!(prev),
        json!(buy),
        json!(sell),
        json!(size),
    ]);
    let eligible = n["fits_portfolio"] == true
        && n["usdc_balance_status"] == "sufficient"
        && positive(&a["expected_edge_bps"])
        && matches!(strval(&a["conviction_tier"]), "MEDIUM" | "HIGH");
    q.as_object_mut()?.extend(json!({"kind":"base-dex","entry_key":key,"symbol":"WETH/USDC","entry_eligible":eligible,
        "entry_observed_ts":start/1000,"later_observed_ts":raw["t"],"later_imported_utc":b["first_seen_utc"],"later_block":next,
        "block_gap":next-prev,"decision_latency_s":(decision-seen) as f64/1000.,"post_decision_delay_s":(later-decision) as f64/1000.,
        "elapsed_s":(imported-start) as f64/1000.,"max_age_seconds":RECHECK_AGE}).as_object()?.clone());
    let note = format!(
        "Paper re-quote {buy}->{sell} at {size:.2} WETH, {} blocks later. Net after modeled costs {net:+.6} USDC ({edge:+.2} bps).",
        next - prev
    );
    outcome(
        card,
        edge,
        &note,
        &format!("snapshot:{}", strval(&b["snapshot_id"])),
        q,
        Some(next),
        None,
    )
    .ok()
}
fn fresh(item: &Value, when: i64) -> Option<i64> {
    let t = item["observed_ts"].as_i64()?.checked_mul(1000)?;
    (t > 0 && t <= when && when - t <= 1000 * QUOTE_AGE && positive(&item["price"])).then_some(t)
}
// Price moves before a decision (or before an immediate alert) cannot
// count toward its result. Save the first eligible subsequent observation
// once, then measure from that quote on the original instrument.
fn general(card: &Value, b: &Value, imported: i64, root: &Path) -> Option<Value> {
    let top = &card["alpha_metrics"]["ranked_universe"][0];
    let decision = stamp(&card["created_utc"])?;
    let seen = stamp(&card["first_seen_utc"])?;
    let fields = ["asset_class", "venue", "symbol", "currency"];
    if !matches!(strval(&top["asset_class"]), "stocks" | "commodities")
        || fields.iter().any(|&k| strval(&top[k]).is_empty())
        || seen > decision
        || decision >= imported
        || fresh(top, decision)? > seen
    {
        return None;
    }
    let mut matches = rows(&b["instruments"])
        .iter()
        .filter(|x| fields.iter().all(|&k| x[k] == top[k]));
    let later = matches.next()?;
    let sign = match strval(&top["direction"]) {
        "MOMENTUM_LONG" | "MEAN_REVERSION_LONG" => 1.,
        "MOMENTUM_SHORT" | "MEAN_REVERSION_SHORT" => -1.,
        _ => return None,
    };
    let horizon = top
        .get("settlement_horizon_seconds")
        .map_or(Some(60), Value::as_i64)?;
    let cost = number(&top["modeled_cost_bps"])?;
    let later_ms = fresh(later, imported)?;
    if matches.next().is_some()
        || cost < 0.
        || !(60..=86400).contains(&horizon)
        || later_ms <= decision
        || later_ms - decision > (3600 + horizon + 300) * 1000
    {
        return None;
    }
    let id = card["card_id"].as_str()?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
    {
        return None;
    }
    let path = root.join("memory/entries").join(format!("{id}.json"));
    if !path.try_exists().ok()? {
        let delivery = read_json(root.join("delivery").join(format!("{id}.json"))).ok()?;
        if delivery["card_id"] != id {
            return None;
        }
        let start = decision.max(stamp(&delivery["checked_utc"])?);
        if later_ms <= start || later_ms - start > 3_600_000 {
            return None;
        }
        save_json(path,&json!({"price":later["price"],"observed_ts":later["observed_ts"],"snapshot_id":b["snapshot_id"],"sent":delivery["sent"],"start_ms":start})).ok()?;
        return None;
    }
    let entry = read_json(&path).ok()?;
    let entry_ms = entry["observed_ts"].as_i64()?.checked_mul(1000)?;
    if entry_ms <= decision || entry_ms <= entry["start_ms"].as_i64()? || !positive(&entry["price"])
    {
        return None;
    }
    let elapsed = (later_ms - entry_ms) / 1000;
    if !(horizon..=horizon + 300).contains(&elapsed) {
        return None;
    }
    let net =
        round2((number(&later["price"])? / number(&entry["price"])? - 1.) * 10000. * sign - cost);
    let mut key = vec![
        card["strategy_id"].clone(),
        card["mandate_revision"].clone(),
    ];
    for k in fields {
        key.push(top[k].clone());
    }
    key.extend([
        entry["observed_ts"].clone(),
        top["direction"].clone(),
        json!(horizon),
    ]);
    let q = json!({"entry_key":identity(&key),"symbol":top["symbol"],"signal_observed_ts":top["observed_ts"],
        "entry_observed_ts":entry["observed_ts"],"entry_price":entry["price"],"entry_snapshot":entry["snapshot_id"],"alert_sent":entry["sent"],
        "later_observed_ts":later["observed_ts"],"later_imported_utc":b["first_seen_utc"],"horizon_seconds":horizon,"elapsed_s":elapsed});
    let note = format!(
        "Paper re-quote of {} from {} to {} over {elapsed}s after the decision, net {net:+.2} bps after {cost:.2} bps modeled cost.",
        strval(&top["symbol"]),
        entry["price"],
        later["price"]
    );
    outcome(
        card,
        net,
        &note,
        &format!("snapshot:{}", strval(&b["snapshot_id"])),
        q,
        None,
        None,
    )
    .ok()
}
pub fn settle(bundle: &Value, strategy: &str) -> Result<Value> {
    let now_ms = Utc::now().timestamp_millis();
    let Some(imported) = stamp(&bundle["first_seen_utc"]) else {
        return Ok(json!([]));
    };
    if !production(strategy)
        || bundle["source_mode"] != LIVE
        || imported > now_ms
        || strval(&bundle["snapshot_id"]).is_empty()
    {
        return Ok(json!([]));
    }
    let already: HashSet<_> = ledger("settlements.jsonl")?
        .into_iter()
        .map(|v| strval(&v["card_id"]).to_owned())
        .collect();
    let mut prior = cards(|id| !already.contains(id))?;
    prior.sort_by_key(|r| (stamp(&r["created_utc"]), strval(&r["card_id"]).to_owned()));
    let mut results = vec![];
    for card in prior {
        if card["strategy_id"] != strategy
            || card["source_mode"] != LIVE
            || card["snapshot_id"] == bundle["snapshot_id"]
            || !validated(&card)
            || strval(&card["snapshot_id"]).is_empty()
        {
            continue;
        }
        let result = match strval(&card["authoritative_numbers"]["mode"]) {
            "base-dex" => dex(&card, bundle, imported, now_ms),
            "multi-asset" => general(&card, bundle, imported, &state()),
            _ => None,
        };
        if let Some(r) = result {
            results.push(r);
        }
    }
    Ok(Value::Array(commit(&state().join("memory"), results)?))
}

#[derive(clap::Args, Debug)]
pub struct MemoryArgs {
    #[command(subcommand)]
    command: MemoryCommand,
}
#[derive(clap::Subcommand, Debug)]
enum MemoryCommand {
    Show,
    Settle {
        #[arg(long)]
        card_id: String,
        #[arg(
            long,
            required_unless_present = "follow_delta",
            allow_negative_numbers = true
        )]
        realized_bps: Option<f64>,
        #[arg(long, conflicts_with = "realized_bps")]
        follow_delta: Option<u64>,
        #[arg(long, default_value = "")]
        note: String,
        #[arg(long, default_value = "")]
        later_ref: String,
        #[arg(long)]
        lesson: Option<String>,
    },
}
fn follow(card: &Value, delta: u64) -> Result<Value> {
    ensure!(
        delta > 0
            && matches!(
                strval(&card["source_mode"]),
                "archive" | "pinned-openshell-a"
            ),
        "A replay needs a later verified block"
    );
    let next = card["block"]
        .as_u64()
        .and_then(|v| v.checked_add(delta))
        .context("Invalid block")?;
    let full = root().join("../dex-lab/follow.jsonl");
    let file = if full.is_file() {
        full
    } else {
        root().join("config/replay/follow.jsonl")
    };
    for line in BufReader::new(fs::File::open(file)?).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let raw: Value = serde_json::from_str(&line)?;
        if raw["b"] != next {
            continue;
        }
        let (calc, buy, sell, size) = route(card, &raw)?;
        let leg = &calc["sizes"][format!("{size:.2}")];
        let net = number(&leg["net_usdc"]).context("Missing follow quote")?;
        let edge = round2(net / number(&leg["buy_usdc"]).context("Missing buy quote")? * 10000.);
        let note = format!(
            "Requoted fixed route {buy}->{sell} at B+{delta} (block {next}). Net quote {net:+.4} USDC ({edge:+.2} bps)."
        );
        return outcome(
            card,
            edge,
            &note,
            &format!("block:{next}"),
            Value::Null,
            Some(next),
            None,
        );
    }
    anyhow::bail!("No archived quote at block {next}")
}
fn find_card(id: &str) -> Result<Value> {
    ensure!(!id.is_empty() && !id.contains('/'), "Invalid card ID");
    let path = state().join("cards").join(format!("{id}.json"));
    if path.is_file() && !path.is_symlink() {
        let card = read_json(path)?;
        ensure!(card["card_id"] == id, "Wrong card ID");
        return Ok(card);
    }
    let mut matching = cards(|name| name.starts_with(id))?.into_iter();
    let card = matching.next().context("No matching card")?;
    ensure!(matching.next().is_none(), "Ambiguous card prefix");
    Ok(card)
}

pub fn settle_follow(id: &str, delta: u64) -> Result<Value> {
    let result = follow(&find_card(id)?, delta)?;
    ensure!(persist(&result)?, "Card already settled");
    Ok(result)
}

pub fn memory(args: MemoryArgs) -> Result<()> {
    let result = match args.command {
        MemoryCommand::Show => recall(
            &json!({"source_mode":LIVE,"asset_class":"all","first_seen_utc":Utc::now().to_rfc3339()}),
            "",
        )?,
        MemoryCommand::Settle {
            card_id,
            realized_bps,
            follow_delta,
            note,
            later_ref,
            lesson,
        } => {
            if let Some(delta) = follow_delta {
                settle_follow(&card_id, delta)?
            } else {
                let result = outcome(
                    &find_card(&card_id)?,
                    realized_bps.context("Missing realized bps")?,
                    &note,
                    &later_ref,
                    Value::Null,
                    None,
                    lesson.as_deref(),
                )?;
                ensure!(persist(&result)?, "Card already settled");
                result
            }
        }
    };
    println!("{result:#}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directional_same_symbol_only() {
        let mut card = json!({"created_utc":"2026-12-05T00:45:00Z","first_seen_utc":"2026-12-05T00:45:00Z",
            "verdict":"REVIEW","model_verdict":"REVIEW","validator_flags":[],"rejected_by_validator":false,
            "alpha_metrics":{"expected_edge_bps":23.,"ranked_universe":[{"direction":"MOMENTUM_SHORT","symbol":"ABC","venue":"equities-public","asset_class":"stocks","currency":"USD","observed_ts":1796431500,"modeled_cost_bps":10,"price":10.0}]}});
        let mut b = json!({"instruments":[{"symbol":"ABC","venue":"equities-public","asset_class":"stocks","currency":"USD","observed_ts":1796431560,"price":11.}]});
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        card["card_id"] = json!("card-test");
        save_json(
            root.join("delivery/card-test.json"),
            &json!({"card_id":"card-test","sent":true,"checked_utc":"2026-12-05T00:46:00Z"}),
        )
        .unwrap();
        let t = 1796431560000;
        assert!(general(&card, &b, t, root).is_none());
        assert!(!root.join("memory/entries/card-test.json").exists());
        b["instruments"][0]["observed_ts"] = json!(1796431561);
        assert!(general(&card, &b, t + 1000, root).is_none());
        b["instruments"][0]["observed_ts"] = json!(1796431620);
        assert!(general(&card, &b, t + 60000, root).is_none());
        b["instruments"][0]["observed_ts"] = json!(1796431621);
        assert_eq!(
            general(&card, &b, t + 61000, root).unwrap()["settlement"]["realized_edge_bps"],
            -10.
        );
        b["instruments"][0]["observed_ts"] = json!(1796431922);
        assert!(general(&card, &b, t + 362000, root).is_none());
        b["instruments"][0]["observed_ts"] = json!(1796431621);
        card["alpha_metrics"]["ranked_universe"][0]["currency"] = json!("GBP");
        assert!(general(&card, &b, t + 61000, root).is_none());
    }
    #[test]
    fn named_memory_requires_both_id_and_revision() {
        let current = json!({"mandate_id":"same","mandate_revision":"rev2"});
        assert!(same_mandate(&current, &current));
        assert!(!same_mandate(
            &json!({"mandate_id":"other","mandate_revision":"rev2"}),
            &current
        ));
        assert!(!same_mandate(
            &json!({"mandate_id":"same","mandate_revision":"rev1"}),
            &current
        ));
        assert!(!same_mandate(&Value::Null, &current));
    }
    #[test]
    fn archived_replay_and_live_quote() -> Result<()> {
        let mut card = json!({"card_id":"test","asset_class":"crypto","source_mode":"archive","strategy_id":"watch","block":66205625,
            "created_utc":"2026-12-05T00:45:15Z","observed_utc":"2026-12-05T00:45:00Z","first_seen_utc":"2026-12-05T00:45:03Z",
            "verdict":"REVIEW","model_verdict":"REVIEW","validator_flags":[],"rejected_by_validator":false,
            "alpha_metrics":{"expected_edge_bps":6.01,"conviction_tier":"MEDIUM","asset_class":"crypto","direction":"CROSS_VENUE_ARB"},
            "authoritative_numbers":{"mode":"base-dex","route":{"buy_pool":"P1","sell_pool":"U5"},"matched_size_weth":0.07,"notional_usd":97.529156,"usdc_balance_status":"sufficient","fits_portfolio":true}});
        let result = follow(&card, 1)?;
        assert_eq!(result["settlement"]["outcome_class"], "FALSE_POSITIVE");
        assert_eq!(result["settlement"]["available_block"], 66205626);
        assert!(result["lesson"].is_object());
        card["source_mode"] = json!(LIVE);
        assert!(follow(&card, 1).is_err());
        let mut raw: Value = serde_json::from_str(
            fs::read_to_string(root().join("config/replay/follow.jsonl"))?
                .lines()
                .next()
                .unwrap(),
        )?;
        raw["t"] = json!(1796431560);
        let b = json!({"source_mode":LIVE,"asset_class":"crypto","block":raw["b"],"venue":"base-dex","snapshot_id":"b","observed_utc":"2026-12-05T00:46:00Z","raw_quotes":raw});
        let t = 1796431560000;
        let measured = dex(&card, &b, t, t).unwrap();
        assert_eq!(measured["settlement"]["quote_evidence"]["buy_pool"], "P1");
        assert_eq!(
            measured["settlement"]["realized_edge_bps"],
            result["settlement"]["realized_edge_bps"]
        );
        assert!(dex(&card, &b, t, t + 15001).is_none());
        card["created_utc"] = b["observed_utc"].clone();
        assert!(dex(&card, &b, t, t).is_none());
        Ok(())
    }
    #[test]
    fn ledger_is_idempotent_by_card_and_quote() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let candidate = |id: &str, key: &str| json!({"settlement":{"card_id":id,"quote_evidence":{"entry_key":key}}});
        let rows = vec![
            candidate("a", "x"),
            candidate("b", "x"),
            candidate("a", "y"),
            candidate("c", "y"),
        ];
        let accepted = commit(tmp.path(), rows.clone())?;
        assert_eq!(accepted, vec![rows[0].clone(), rows[3].clone()]);
        assert!(commit(tmp.path(), rows)?.is_empty());
        assert_eq!(records(&tmp.path().join("settlements.jsonl"))?.len(), 2);
        Ok(())
    }
    #[test]
    fn visibility_cutoffs() {
        let mut row = json!({"source_mode":"archive","strategy_id":"watch","verification":"archive-route","block":12,"available_block":13});
        let mut b = json!({"source_mode":"archive","asset_class":"all","block":13});
        assert!(!visible(&row, &b, "watch"));
        b["block"] = json!(14);
        assert!(visible(&row, &b, "watch"));
        assert!(!visible(&row, &b, "default"));
        row["verification"] = json!("manual");
        assert!(!visible(&row, &b, "watch"));
        row["verification"] = json!("live-quote");
        row["source_mode"] = json!(LIVE);
        b["source_mode"] = json!(LIVE);
        row["settled_utc"] = json!("2026-01-01T00:00:00Z");
        b["first_seen_utc"] = row["settled_utc"].clone();
        assert!(!visible(&row, &b, "watch"));
        b["first_seen_utc"] = json!("2026-01-01T00:00:01Z");
        assert!(visible(&row, &b, "watch"));
        row["quote_evidence"] = json!({"kind":"base-dex","entry_eligible":false});
        assert!(!visible(&row, &b, "watch"));
    }
}
