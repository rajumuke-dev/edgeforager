//! Opt-in outbound boundary. Only host-provided public facts reach a channel.
use super::*;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};

pub(super) fn valid_account(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"-_".contains(&x))
}
pub(super) fn valid_profile(s: &str) -> bool {
    let id = s.to_ascii_lowercase();
    s.is_empty()
        || (valid_account(s)
            && !matches!(id.as_str(), "edgeforager-analyst" | "edgeforager-bedrock")
            && !id.starts_with("edgeforager-research-")
            && !id.starts_with("edgeforager-audit-"))
}
pub(super) fn target(channel: &str, s: &str) -> bool {
    static TELEGRAM: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"^[1-9][0-9]{4,15}$").unwrap());
    static WHATSAPP: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"^(?:\+[1-9][0-9]{7,14}|[0-9]{5,24}(?:-[0-9]{5,16})?@g\.us)$").unwrap()
    });
    match channel {
        "telegram" => TELEGRAM.is_match(s),
        "whatsapp" => WHATSAPP.is_match(s),
        _ => false,
    }
}
pub fn notifications(config: &Value) -> Result<Value> {
    let mut n = json!({"mode":"local","channel":"","target":"","account":"default","scheduled_only":true,
        "delivery":"instant","pairing":null,"openclaw_profile":null,"min_score":70.,"cooldown_seconds":3600,"max_age_seconds":1200});
    if config.is_null() {
        return Ok(n);
    }
    for (k, v) in config
        .as_object()
        .context("Invalid notification settings")?
    {
        if n.get(k).is_some() {
            n[k] = v.clone();
        }
    }
    if n["mode"] == "local" {
        return Ok(n);
    }
    let ch = strval(&n["channel"]);
    if n["openclaw_profile"].is_null() {
        n["openclaw_profile"] = json!(if ch == "whatsapp" {
            channels::ALERT_PROFILE
        } else {
            ""
        });
    }
    ensure!(
        (n["mode"] == "openclaw-channel"
            || (n["mode"] == "telegram-bot" && n["channel"] == "telegram"))
            && matches!(strval(&n["delivery"]), "instant" | "daily" | "muted")
            && (n["delivery"] != "daily" || n["channel"] == "telegram")
            && n["openclaw_profile"].as_str().is_some_and(valid_profile)
            && target(strval(&n["channel"]), strval(&n["target"]))
            && valid_account(strval(&n["account"]))
            && n["scheduled_only"].is_boolean()
            && n["cooldown_seconds"].as_i64().is_some_and(|v| v >= 60)
            && n["max_age_seconds"]
                .as_i64()
                .is_some_and(|v| (1..=QUOTE_AGE).contains(&v))
            && number(&n["min_score"]).is_some_and(|v| (45.0..=100.0).contains(&v)),
        "Invalid channel, recipient or alert thresholds"
    );
    Ok(n)
}

fn receipt(status: bool, out: &Value, channel: &str) -> &'static str {
    let parts = [out, &out["payload"], &out["payload"]["result"]];
    if parts
        .iter()
        .any(|p| matches!(strval(&p["deliveryStatus"]), "pending" | "queued"))
    {
        return "pending";
    }
    if parts
        .iter()
        .any(|p| p["sentBeforeError"] == true || p["dryRun"] == true)
    {
        return "unconfirmed";
    }
    if parts
        .iter()
        .any(|p| matches!(strval(&p["deliveryStatus"]), "failed" | "suppressed"))
    {
        return "failed";
    }
    if !status
        || out["channel"] != channel
        || out["action"] != "send"
        || parts.iter().any(|p| {
            p["ok"] == false || (!p["deliveryStatus"].is_null() && p["deliveryStatus"] != "sent")
        })
    {
        return "unconfirmed";
    }
    if parts.iter().any(|p| {
        !strval(&p["messageId"]).is_empty() || p["messageId"].as_u64().is_some_and(|x| x > 0)
    }) {
        "sent"
    } else {
        "unconfirmed"
    }
}
pub(super) fn send(n: &Value, message: &str) -> &'static str {
    send_before(n, message, None)
}
pub(super) fn send_before(n: &Value, message: &str, expires_at: Option<i64>) -> &'static str {
    // The working window can close while waiting for the dispatch lock.
    if crate::stopping() {
        return "cancelled";
    }
    if n["mode"] == "local" || notifications(n).is_err() {
        return "invalid-config";
    }
    let ch = strval(&n["channel"]);
    if ch == "telegram" && !telegram::authorized(n) {
        return "unauthorized";
    }
    if n["mode"] == "telegram-bot" {
        return telegram::send(n, message, expires_at);
    }
    let formatted;
    let message = if ch == "telegram" {
        formatted = telegram::markdown(message);
        &formatted
    } else {
        message
    };
    match channels::run(
        strval(&n["openclaw_profile"]),
        &[
            "message",
            "send",
            "--channel",
            ch,
            "--account",
            strval(&n["account"]),
            "--target",
            strval(&n["target"]),
            "--message",
            message,
            "--json",
        ],
        60,
        None,
    ) {
        Ok((success, out)) => receipt(success, &out, ch),
        Err(_) => "unconfirmed",
    }
}

// Commit a reservation before launching the gateway. Even an interrupted
// send cannot be retried unless a definitive failure was recorded.
pub(super) fn dispatch(
    path: &Path,
    n: &Value,
    topic: &str,
    observed: i64,
    demo: bool,
    expires_at: Option<i64>,
    deliver: impl FnOnce() -> &'static str,
) -> Result<&'static str> {
    let id = memory::identity(&[
        n["openclaw_profile"].clone(),
        n["channel"].clone(),
        n["account"].clone(),
        n["target"].clone(),
        json!(topic),
        json!(demo),
    ]);
    let key = hex::encode(Sha256::digest(id.as_bytes()));
    let mut db = crate::db_open(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("CREATE TABLE IF NOT EXISTS alerts (topic TEXT PRIMARY KEY, observed INTEGER, next_at INTEGER, status TEXT)",[])?;
    // Waiting for the write lock can consume the remaining quote lifetime.
    let fresh = || {
        expires_at.is_none_or(|end| {
            (observed..=end).contains(&Utc::now().timestamp())
                && Utc::now().timestamp_millis() <= end.saturating_mul(1000)
        })
    };
    if !fresh() {
        return Ok("stale-quote");
    }
    let old = tx
        .query_row(
            "SELECT observed,next_at,status FROM alerts WHERE topic=?",
            [&key],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    if let Some((last, next, status)) = old {
        if observed < last || (observed == last && status != "failed") {
            return Ok("duplicate");
        }
        if now() < next {
            return Ok("cooldown");
        }
    }
    let delay = n["cooldown_seconds"].as_i64().context("Invalid cooldown")?;
    tx.execute(
        "INSERT OR REPLACE INTO alerts VALUES (?,?,?,?)",
        params![key, observed, now().saturating_add(delay), "sending"],
    )?;
    tx.commit()?;
    let status = if fresh() { deliver() } else { "stale-quote" };
    let until = now().saturating_add(if status == "failed" { 60 } else { delay });
    db.execute(
        "UPDATE alerts SET status=?,next_at=? WHERE topic=? AND observed=?",
        params![status, until, key, observed],
    )?;
    Ok(status)
}

// Group eligible observations into 08:00 UTC windows. Store only opaque topic
// keys, never quotes or free text. A new route or policy starts a fresh bucket.
fn window(t: i64) -> i64 {
    (t - 8 * 3600).div_euclid(86400)
}
pub(super) fn enqueue<'a>(
    path: &Path,
    n: &Value,
    topics: impl IntoIterator<Item = &'a str>,
    t: i64,
) -> Result<&'static str> {
    let mut db = crate::db_open(path)?;
    let tx = db.transaction()?;
    tx.execute("CREATE TABLE IF NOT EXISTS digest (route TEXT, period INTEGER, topic TEXT, PRIMARY KEY(route,period,topic))",[])?;
    let route = crate::digest(n.to_string());
    let period = window(t);
    {
        let mut insert = tx.prepare("INSERT OR IGNORE INTO digest VALUES(?,?,?)")?;
        for topic in topics {
            insert.execute(params![route, period, crate::digest(topic)])?;
        }
    }
    tx.commit()?;
    Ok("digest-queued")
}
pub(super) const REMINDER: &str =
    "EdgeForager · Private reminder\nOpen Findings → For review on your local dashboard.";
pub(super) fn digest_message(private: bool, count: i64) -> String {
    let detail = if private {
        String::new()
    } else {
        let markets = if count == 1 { "market" } else { "markets" };
        format!("{count} {markets} qualified in the 24 hours ending at 08:00 UTC.\n")
    };
    format!(
        "EdgeForager · Daily digest\n{detail}Open Findings → For review on your local dashboard."
    )
}

fn flush(
    path: &Path,
    n: &Value,
    t: i64,
    deliver: impl FnOnce(&str) -> &'static str,
) -> Result<&'static str> {
    if !path.exists() {
        return Ok("empty");
    }
    let db = crate::db_open(path)?;
    if !db.table_exists(None, "digest")? {
        return Ok("empty");
    }
    let period = window(t) - 1;
    db.execute("DELETE FROM digest WHERE period < ?", [period])?;
    let count: i64 = db.query_row(
        "SELECT count(*) FROM digest WHERE route=? AND period=?",
        params![crate::digest(n.to_string()), period],
        |r| r.get(0),
    )?;
    if count == 0 {
        return Ok("empty");
    }
    let message = digest_message(n["scheduled_only"] == true, count);
    let mut daily = n.clone();
    daily["cooldown_seconds"] = json!(60);
    dispatch(path, &daily, "daily-digest", period, false, None, || {
        deliver(&message)
    })
}
pub fn digest_due() -> Result<()> {
    let n = notifications(&crate::profile()?["notifications"])?;
    if n["delivery"] == "daily" && telegram::authorized(&n) {
        flush(&state().join("alerts.sqlite3"), &n, now(), |text| {
            send(&n, text)
        })?;
    }
    Ok(())
}

struct Recheck {
    t: i64,
    block: u64,
    eligible: bool,
    score: f64,
    net: f64,
}
fn rescore(
    card: &Value,
    later: &Value,
    settled: &Value,
    profile: &Value,
    rules: &Value,
) -> Option<Recheck> {
    let row = rows(settled)
        .iter()
        .map(|r| &r["settlement"])
        .find(|r| r["card_id"] == card["card_id"])?;
    let q = &row["quote_evidence"];
    let raw = &later["raw_quotes"];
    let p = &profile["portfolio"];
    let (calc, buy, sell, size) = memory::route(card, raw).ok()?;
    let observed = stamp(&card["observed_utc"])?;
    let decision = stamp(&card["created_utc"])?;
    let t = raw["t"].as_i64()?;
    let block = raw["b"].as_u64()?;
    let delay = t.checked_mul(1000)?.checked_sub(observed)?;
    if row["verification"] != "live-quote"
        || later["source_mode"] != LIVE
        || q["kind"] != "base-dex"
        || block <= card["block"].as_u64()?
        || observed > decision
        || decision >= t * 1000
        || !(RECHECK_SECONDS * 1000..=RECHECK_AGE * 1000).contains(&delay)
        || q["later_block"] != block
        || q["later_observed_ts"] != t
        || q["buy_pool"] != buy
        || q["sell_pool"] != sell
        || number(&q["size_weth"])? != size
        || number(&p["order_size_weth"])? != size
        || number(&q["net_usdc"])? != number(&calc["sizes"][format!("{size:.2}")]["net_usdc"])?
    {
        return None;
    }
    let b = json!({"asset_class":"crypto","deterministic_calc":calc});
    let fit = research::fit(&b, p).ok()?;
    let a = research::alpha(&b, &fit, p, rules, &json!({})).ok()?;
    let eligible =
        fit["usdc_balance_status"] == "sufficient" && fit["fits_portfolio"] == true && strong(&a);
    Some(Recheck {
        t,
        block,
        eligible,
        score: number(&a["alpha_score"])?,
        net: number(&fit["net_usdc"])?,
    })
}
fn strong(a: &Value) -> bool {
    matches!(strval(&a["conviction_tier"]), "MEDIUM" | "HIGH") && positive(&a["expected_edge_bps"])
}
fn facts(card: &Value) -> Option<(String, i64, String)> {
    // Re-read eligibility at delivery, including pauses or edits made during
    // analysis. Never fall back to a different mandate for a named finding.
    if let Some(id) = card["mandate_id"].as_str() {
        let m = crate::mandates::current(id, card["mandate_revision"].as_str()?).ok()??;
        return scoped_facts(card, Some(&m.settings));
    }
    let plan = if card["authoritative_numbers"]["mode"] == "multi-asset" {
        Some(crate::plan::Settings::load().ok()?)
    } else {
        None
    };
    scoped_facts(card, plan.as_ref())
}
fn scoped_facts(
    card: &Value,
    settings: Option<&crate::plan::Settings>,
) -> Option<(String, i64, String)> {
    let n = &card["authoritative_numbers"];
    let a = &card["alpha_metrics"];
    if n["mode"] == "base-dex" {
        if settings.is_some_and(|s| !s.has("crypto")) {
            return None;
        }
        let venue = |v: &Value| match strval(v) {
            "U1" | "U5" => Some("Uniswap"),
            "P1" | "P5" => Some("PancakeSwap"),
            _ => None,
        };
        let buy = venue(&n["route"]["buy_pool"])?;
        let sell = venue(&n["route"]["sell_pool"])?;
        let block = card["block"].as_u64()?;
        if buy == sell
            || block == 0
            || a["direction"] != "CROSS_VENUE_ARB"
            || !positive(&n["net_usdc"])
        {
            return None;
        }
        return Some((
            "WETH/USDC".into(),
            stamp(&card["observed_utc"])? / 1000,
            format!(
                "WETH/USDC · Base · Block {block}\nBuy quote from {buy} → sell quote from {sell}\nThe simulated gap covered fees, price impact and network costs."
            ),
        ));
    }
    if n["mode"] != "multi-asset" {
        return None;
    }
    let top = &a["ranked_universe"][0];
    let symbol = top["symbol"].as_str()?;
    let plan = settings?;
    if !plan.has(strval(&top["asset_class"])) {
        return None;
    }
    let allowed = match strval(&top["asset_class"]) {
        "stocks" => top["venue"] == "equities-public" && plan.stocks.iter().any(|x| x == symbol),
        "commodities" => {
            top["venue"] == "futures-energy" && plan.commodities.iter().any(|x| x == symbol)
        }
        _ => false,
    };
    let price = number(&top["price"])?;
    let change = number(&top["change_pct"])?;
    if !allowed || top["currency"] != "USD" || price <= 0. || change == 0. {
        return None;
    }
    Some((
        symbol.into(),
        top["observed_ts"].as_i64()?,
        quote_text(symbol, price, change, top),
    ))
}

fn usd(value: f64) -> String {
    let mut s = format!("${value:.4}");
    for _ in 0..2 {
        if s.ends_with('0') {
            s.pop();
        }
    }
    s
}

fn quote_text(symbol: &str, price: f64, change: f64, top: &Value) -> String {
    let up = change > 0.;
    let close =
        number(&top["prev_close"]).filter(|&v| v > 0. && if up { v < price } else { v > price });
    let extreme = if up {
        number(&top["day_high"]).filter(|&v| v >= price)
    } else {
        number(&top["day_low"]).filter(|&v| v > 0. && v <= price)
    };
    let level = usd(extreme.unwrap_or(price));
    let reference = close.map_or("the reference close".into(), usd);
    let move_pct = if change.abs() < 0.01 {
        format!("{change:+.3}")
    } else {
        format!("{change:+.2}")
    };
    let mut text = format!("{symbol} · {} ({move_pct}%)\nYahoo Finance", usd(price));
    if close.is_some() {
        text.push_str(&format!(" · Reference close {reference}"));
    } else {
        text.push_str(" · Change from reference close");
    }
    if let Some(v) = number(&top["relative_change_pct"]) {
        text.push_str(&format!("\n{v:+.2} percentage points vs QQQ"));
    }
    text.push_str("\nThe move passed the cost screen.\n\nNext check\n");
    let (side, turn, label) = if up {
        ("above", "falls", "session high")
    } else {
        ("below", "rises", "session low")
    };
    let marker = if extreme.is_some() {
        format!("{level} ({label})")
    } else {
        level
    };
    text.push_str(&format!("• If a fresh quote moves {side} {marker}, check whether the next quote holds there.\n• If it {turn} toward {reference}, check whether a new scan still clears costs."));
    text
}

fn render(date: &DateTime<Utc>, text: &str, demo: bool) -> String {
    let title = if demo {
        "DEMO · Historical replay"
    } else {
        "Research alert"
    };
    let (headline, body) = text.split_once('\n').unwrap_or((text, ""));
    format!(
        "EdgeForager · {title}\n{headline}\n{}\n{body}\n\nNo trade was placed.",
        date.format("%d %b %Y %H:%M:%S UTC")
    )
}

pub(super) fn example() -> String {
    let quote = quote_text(
        "NVDA",
        153.60,
        2.4,
        &json!({"prev_close":150.,"day_high":154.20}),
    );
    render(
        &DateTime::from_timestamp(1796392800, 0).unwrap(),
        &quote,
        false,
    )
}

pub fn demo_preview(card: &Value) -> Result<String> {
    let (_, observed, text) = facts(card).context("Invalid demo facts")?;
    Ok(render(
        &DateTime::<Utc>::from_timestamp(observed, 0).context("Invalid demo timestamp")?,
        &text,
        true,
    ))
}

fn reason(card: &Value, n: &Value, check: Option<&Recheck>, demo: bool) -> &'static str {
    if n["mode"] == "local" || n["delivery"] == "muted" {
        return "disabled";
    }
    if demo && n["scheduled_only"] == true {
        return "demo-disabled";
    }
    let allowed_source = if demo {
        matches!(
            strval(&card["source_mode"]),
            "archive" | "pinned-openshell-a"
        )
    } else {
        card["source_mode"] == LIVE
    };
    if !allowed_source {
        return "wrong-source";
    }
    if !demo && !production(strval(&card["strategy_id"])) {
        return "test-strategy";
    }
    let nums = &card["authoritative_numbers"];
    if !validated(card) || card["verdict"] != "REVIEW" || nums["fits_portfolio"] != true {
        return "not-validated";
    }
    let a = &card["alpha_metrics"];
    let min = if demo {
        45.
    } else {
        number(&n["min_score"]).unwrap_or(101.)
    };
    if !strong(a) || !number(&a["alpha_score"]).is_some_and(|x| (min..=100.).contains(&x)) {
        return "below-threshold";
    }
    let Some((topic, mut observed, mut text)) = facts(card) else {
        return "invalid-card";
    };
    let mut max_age = n["max_age_seconds"].as_i64().unwrap_or_default();
    if !demo && topic == "WETH/USDC" {
        if nums["usdc_balance_status"] != "sufficient" {
            return "unverified-funding";
        }
        let Some(c) = check else {
            return "missing-recheck";
        };
        if !c.eligible || c.net <= 0. || !(min..=100.).contains(&c.score) {
            return "recheck-failed";
        }
        text.push_str(&format!("\nRechecked {}s later at block {}. Both snapshots cleared costs. Prices between checks are unknown.\n\nNext check\nRefresh both pools in the same block and recalculate costs. The gap can vanish in one block.",c.t-observed,c.block));
        // A refresh never extends the deadline of the original observation.
        let remaining = observed.saturating_add(RECHECK_AGE).saturating_sub(c.t);
        max_age = max_age.min(CAPTURE_AGE).min(remaining);
        observed = c.t;
    }
    let Some(date) = DateTime::<Utc>::from_timestamp(observed, 0) else {
        return "invalid-card";
    };
    if !demo
        && !(0..=max_age * 1000)
            .contains(&(Utc::now().timestamp_millis() - date.timestamp_millis()))
    {
        return "stale-quote";
    }
    if n["channel"] == "telegram" && !telegram::authorized(n) {
        return "unauthorized";
    }
    if !demo && n["delivery"] == "daily" {
        return enqueue(&state().join("alerts.sqlite3"), n, [topic.as_str()], now())
            .unwrap_or("state-unavailable");
    }
    let message = if n["scheduled_only"] == true {
        REMINDER.to_owned()
    } else {
        render(&date, &text, demo)
    };
    let expires_at = (!demo).then(|| observed.saturating_add(max_age));
    dispatch(
        &state().join("alerts.sqlite3"),
        n,
        &topic,
        observed,
        demo,
        expires_at,
        || send_before(n, &message, expires_at),
    )
    .unwrap_or("state-unavailable")
}

fn screen(card: &Value, c: Option<&Recheck>, min: f64, status: &str) -> Value {
    let n = &card["authoritative_numbers"];
    let a = &card["alpha_metrics"];
    let positive = positive(&n["net_usdc"]);
    let funded = n["usdc_balance_status"] == "sufficient";
    let fit = positive && funded && n["fits_portfolio"] == true;
    let rules = fit && a["conviction_tier"] != "NO_EDGE";
    let score =
        rules && strong(a) && number(&a["alpha_score"]).is_some_and(|x| (min..=100.).contains(&x));
    let model = card["model_verdict"] == "REVIEW";
    let valid = model && validated(card);
    let confirmed = score
        && valid
        && c.is_some_and(|r| r.net > 0. && r.eligible && (min..=100.).contains(&r.score));
    let sent = status == "sent";
    let gates = [
        ("costs", positive),
        ("funding", funded),
        ("portfolio", fit),
        ("edge-rules", rules),
        ("score", score),
        ("model", model),
        ("validator", valid),
        ("missing-recheck", c.is_some()),
        ("recheck-costs", c.is_some_and(|r| r.net > 0.)),
        ("recheck-limits", confirmed),
        ("delivery", sent),
    ];
    let stage = gates
        .iter()
        .find(|(_, ok)| !*ok)
        .map_or("sent", |(name, _)| *name);
    json!({"card_id":card["card_id"],"created_utc":card["created_utc"],"stage":stage,"delivery":status,
        "net_positive":positive,"portfolio_pass":fit,"rules_pass":rules,"score_pass":score,"model_review":model,
        "validated_review":valid,"rechecked":c.is_some(),"recheck_positive":c.map(|x|x.net>0.),"recheck_block":c.map(|x|x.block),
        "confirmed":confirmed,"sent":sent})
}

fn notify(card: &Value, profile: &Value, check: Option<&Recheck>, demo: bool) -> Value {
    let Ok(n) = notifications(&profile["notifications"]) else {
        return json!({"delivered_externally":false,"reason":"invalid-config"});
    };
    let status = reason(card, &n, check, demo);
    json!({"delivered_externally":status=="sent","reason":status,"mode":n["mode"],"channel":n["channel"],"scheduled_only":n["scheduled_only"]})
}
pub fn demo_alert(card: &Value, profile: &Value) -> Result<Value> {
    Ok(notify(card, profile, None, true))
}
pub fn deliver(
    card: &Value,
    later: Option<&Value>,
    settled: &Value,
    profile: &Value,
    rules: &Value,
) -> Result<Value> {
    let check = later.and_then(|b| rescore(card, b, settled, profile, rules));
    let mut out = notify(card, profile, check.as_ref(), false);
    if card["source_mode"] == LIVE
        && production(strval(&card["strategy_id"]))
        && card["authoritative_numbers"]["mode"] == "base-dex"
    {
        let row = screen(
            card,
            check.as_ref(),
            number(&profile["notifications"]["min_score"]).unwrap_or(70.),
            strval(&out["reason"]),
        );
        let path = state().join("audit");
        fs::create_dir_all(&path)?;
        memory::append(&path.join("dex_alerts.jsonl"), &row)?;
        out["dex_screen"] = row;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_and_pending_receipts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("alerts.sqlite3");
        let n = notifications(
            &json!({"mode":"openclaw-channel","channel":"telegram","target":"123456"}),
        )?;
        assert_eq!(
            dispatch(&path, &n, "NVDA", 100, false, Some(101), || panic!(
                "expired quote"
            ))?,
            "stale-quote"
        );
        assert_eq!(
            dispatch(&path, &n, "NVDA", 100, false, None, || "pending")?,
            "pending"
        );
        assert_eq!(
            dispatch(&path, &n, "NVDA", 100, false, None, || panic!())?,
            "duplicate"
        );
        assert_eq!(
            dispatch(&path, &n, "NVDA", 101, false, None, || panic!())?,
            "cooldown"
        );
        assert_eq!(
            dispatch(&path, &n, "NVDA", 100, true, None, || "sent")?,
            "sent"
        );
        let mut response =
            json!({"action":"send","channel":"telegram","payload":{"result":{"messageId":84}}});
        assert_eq!(receipt(true, &response, "telegram"), "sent");
        response["dryRun"] = json!(true);
        assert_eq!(receipt(true, &response, "telegram"), "unconfirmed");
        Ok(())
    }
    #[test]
    fn preview_excludes_private_input_and_recheck_is_required() -> Result<()> {
        let n = notifications(
            &json!({"mode":"openclaw-channel","channel":"telegram","target":"123456"}),
        )?;
        let mut card = json!({"card_id":"abc","strategy_id":"watch","source_mode":LIVE,
            "verdict":"REVIEW","model_verdict":"REVIEW","rejected_by_validator":false,"validator_flags":[],
            "block":66205625,"observed_utc":"2026-12-05T00:45:00Z","analyst_summary":"PRIVATE",
            "authoritative_numbers":{"mode":"base-dex","fits_portfolio":true,"usdc_balance_status":"sufficient",
                "net_usdc":0.058577,"matched_size_weth":0.07,"route":{"buy_pool":"P1","sell_pool":"U5"}},
            "alpha_metrics":{"instrument":"PRIVATE","direction":"CROSS_VENUE_ARB","expected_edge_bps":6.01,
                "alpha_score":79.0,"conviction_tier":"MEDIUM"}});
        let preview = demo_preview(&card)?;
        for s in ["0.07", "PRIVATE", "0.058577", "6.01"] {
            assert!(!preview.contains(s));
        }
        for s in [
            "Historical replay",
            "PancakeSwap",
            "Uniswap",
            "No trade was placed",
        ] {
            assert!(preview.contains(s));
        }
        assert_eq!(reason(&card, &n, None, false), "missing-recheck");
        card["authoritative_numbers"]["usdc_balance_status"] = json!("unknown");
        assert_eq!(reason(&card, &n, None, false), "unverified-funding");
        card["source_mode"] = json!("archive");
        assert_eq!(reason(&card, &n, None, false), "wrong-source");
        assert_eq!(reason(&card, &n, None, true), "demo-disabled");
        Ok(())
    }
    #[test]
    fn public_telegram_facts_follow_each_mandate() -> Result<()> {
        let dex = crate::plan::Settings::defaults()?;
        let mut metals = dex.clone();
        metals.markets = vec!["commodities".into(), "prediction-markets".into()];
        metals.commodities = vec!["SI=F".into()];
        let commodity = json!({"mandate_name":"PRIVATE","authoritative_numbers":{"mode":"multi-asset"},"alpha_metrics":{"ranked_universe":[{"asset_class":"commodities","venue":"futures-energy","currency":"USD","symbol":"SI=F","price":45.,"change_pct":2.,"observed_ts":100}]}});
        let base = json!({"mandate_name":"PRIVATE","block":123,"observed_utc":"2026-12-05T00:45:00Z","authoritative_numbers":{"mode":"base-dex","net_usdc":0.4,"route":{"buy_pool":"P1","sell_pool":"U5"}},"alpha_metrics":{"direction":"CROSS_VENUE_ARB"}});
        assert!(scoped_facts(&commodity, Some(&dex)).is_none());
        assert!(scoped_facts(&base, Some(&metals)).is_none());
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("test.sqlite3");
        let n = notifications(
            &json!({"mode":"openclaw-channel","channel":"telegram","target":"123456"}),
        )?;
        for (card, plan, symbol) in [(&commodity, &metals, "SI=F"), (&base, &dex, "WETH/USDC")] {
            let (topic, _, text) = scoped_facts(card, Some(plan)).unwrap();
            assert_eq!(topic, symbol);
            assert!(!text.contains("PRIVATE"));
            assert_eq!(
                dispatch(&db, &n, &topic, 100, false, None, || "sent")?,
                "sent"
            );
        }
        Ok(())
    }
    #[test]
    fn quote_levels_use_only_public_fields_and_fall_back_to_the_quote() {
        let quote = quote_text(
            "TEST",
            97.75,
            -2.25,
            &json!({"prev_close":100.00,"day_low":96.8912,
            "relative_change_pct":-1.3,"day_high":101.90,"next_check":"PRIVATE","modeled_cost_bps":77.77}),
        );
        for expected in [
            "TEST · $97.75 (-2.25%)",
            "Reference close $100.00",
            "below $96.8912 (session low)",
            "rises toward $100.00",
            "-1.30 percentage points vs QQQ",
        ] {
            assert!(quote.contains(expected), "{expected}");
        }
        for private in ["PRIVATE", "77.77", "101.90"] {
            assert!(!quote.contains(private));
        }
        let fallback = quote_text(
            "SI=F",
            45.125,
            2.,
            &json!({"day_high":42.0,"prev_close":46.0}),
        );
        assert!(
            fallback.contains("above $45.125")
                && fallback.contains("falls toward the reference close")
        );
        assert!(!fallback.contains("session high"));
        assert!(example().contains("above $154.20 (session high)"));
    }
    #[test]
    fn digest_window_and_privacy() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("alerts.sqlite3");
        let mut n = notifications(&json!({"mode":"openclaw-channel","channel":"telegram",
            "target":"123456","delivery":"daily","scheduled_only":false}))?;
        let t = 86400 + 8 * 3600;
        for topic in ["NVDA", "NVDA", "AMD"] {
            enqueue(&path, &n, [topic], t - 1)?;
        }
        assert_eq!(flush(&path, &n, t - 1, |_| panic!())?, "empty");
        let mut other = n.clone();
        other["target"] = json!("456789");
        assert_eq!(flush(&path, &other, t, |_| panic!())?, "empty");
        assert_eq!(
            flush(&path, &n, t, |s| {
                assert!(s.contains("2 markets qualified") && !s.contains("NVDA"));
                "sent"
            })?,
            "sent"
        );
        assert_eq!(flush(&path, &n, t + 1, |_| panic!())?, "duplicate");
        let path = dir.path().join("private.sqlite3");
        n["scheduled_only"] = json!(true);
        enqueue(&path, &n, ["NVDA"], t)?;
        assert_eq!(
            flush(&path, &n, t + 86400, |s| {
                assert_eq!(
                    s,
                    "EdgeForager · Daily digest\nOpen Findings → For review on your local dashboard."
                );
                "sent"
            })?,
            "sent"
        );
        assert_eq!(flush(&path, &n, t + 172800, |_| panic!())?, "empty");
        Ok(())
    }
    #[test]
    fn target_and_profile_guards() {
        assert!(!valid_profile("edgeforager-bedrock"));
        assert!(!valid_profile("EDGEFORAGER-analyst"));
        assert!(target("whatsapp", "+12025550101"));
        assert!(!target("whatsapp", "+12025550101\nmore"));
        assert!(!target("telegram", "-12345@evil"));
        assert!(notifications(&json!({"mode":"openclaw-channel","channel":"telegram","target":"12345","scheduled_only":"false"})).is_err());
    }
}
