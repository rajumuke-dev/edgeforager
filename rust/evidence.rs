//! Private intent and coverage checks. Only a reviewed Settings projection may
//! cross into the public collector. Never use question text as a search term.
use crate::plan::Settings;
use anyhow::{Result, ensure};
use regex::Regex;
use serde_json::{Value as V, json};

fn add(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|s| s == value) {
        list.push(value.to_owned())
    }
}
#[derive(Default, serde::Serialize)]
struct Needs {
    stocks: Vec<String>,
    commodities: Vec<String>,
    event_ids: Vec<String>,
    events: bool,
    history: bool,
    base: bool,
    extras: Vec<String>,
    rss: Vec<String>,
    missing: Vec<String>,
    checks: Vec<String>,
}
fn infer(q: &str, hints: &V) -> Needs {
    let lower = q.to_lowercase();
    let words = lower
        .split(|c: char| !c.is_alphanumeric())
        .collect::<std::collections::HashSet<_>>();
    let any = |terms: &str| terms.split_whitespace().any(|t| words.contains(t));
    let tag = |id: &str| {
        hints["feeds"]
            .as_array()
            .is_some_and(|a| a.iter().any(|t| t == id))
    };
    let mut n = Needs::default();
    for (terms, symbol) in [
        ("gold xau xauusd", "GC=F"),
        ("silver xag xagusd", "SI=F"),
        ("crude wti oil", "CL=F"),
        ("brent", "BZ=F"),
        ("copper", "HG=F"),
        ("wheat", "ZW=F"),
        ("corn", "ZC=F"),
        ("platinum", "PL=F"),
        ("coffee", "KC=F"),
        ("soybeans", "ZS=F"),
    ] {
        if any(terms) && !(symbol == "CL=F" && any("brent") && !any("wti")) {
            add(&mut n.commodities, symbol)
        }
    }
    if lower.contains("natural gas") {
        add(&mut n.commodities, "NG=F")
    }
    for (terms, symbol) in [
        ("coreweave crwv", "CRWV"),
        ("oracle orcl", "ORCL"),
        ("apple", "AAPL"),
        ("tesla", "TSLA"),
        ("nvidia", "NVDA"),
        ("microsoft", "MSFT"),
        ("bitcoin btc", "BTC-USD"),
        ("ether ethereum eth", "ETH-USD"),
    ] {
        if any(terms) {
            add(&mut n.stocks, symbol)
        }
    }
    static EVENT_ID_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?i)\bevent(?:[ _-]?id)?[ #:=-]+([0-9]{1,18})\b").unwrap()
    });
    static SYMBOL_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?:\$|(?i:\b(?:ticker|symbol)[: ]+))([A-Za-z][A-Za-z0-9.=-]{0,23})\b|\b([A-Z]{1,6}=F|[A-Z]{2,6}-USD|AAPL|SPY|NVDA|QQQ|MSFT|TSLA|XLE)\b").unwrap()
    });
    for c in EVENT_ID_RE.captures_iter(q) {
        add(&mut n.event_ids, &c[1])
    }
    for c in SYMBOL_RE.captures_iter(q) {
        let Some(matched) = c.get(1).or_else(|| c.get(2)) else {
            continue;
        };
        let sym = matched.as_str().to_ascii_uppercase();
        let sym = sym.trim_end_matches('.');
        if sym.ends_with("=F") {
            add(&mut n.commodities, sym)
        } else {
            add(&mut n.stocks, sym)
        }
    }
    // A managed local model can expand aliases, but cannot set search terms,
    // arbitrary endpoints, event identifiers or collection preferences.
    for t in hints["symbols"]
        .as_array()
        .into_iter()
        .flatten()
        .take(8)
        .filter_map(V::as_str)
    {
        if t.len() <= 16
            && t.starts_with(|c: char| c.is_ascii_uppercase())
            && t.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b".-=".contains(&b))
        {
            if t.ends_with("=F") {
                add(&mut n.commodities, t)
            } else {
                add(&mut n.stocks, t)
            }
        }
    }
    n.events = !n.event_ids.is_empty()
        || any("polymarket")
        || lower.contains("prediction market")
        || lower.contains("predictive market")
        || tag("events");
    n.base = any("dex dexes uniswap pancakeswap weth")
        || lower.contains("decentralized exchange")
        || lower.contains("decentralised exchange")
        || tag("base");
    let fed = any(
        "rates yields yield fomc fed treasury dxy dollar inflation cpi payroll payrolls jobs unemployment",
    );
    let metals = n
        .commodities
        .iter()
        .any(|t| matches!(t.as_str(), "GC=F" | "SI=F"));
    if fed || metals || tag("macro") {
        add(&mut n.extras, "macro")
    }
    if any("inflation cpi payroll payrolls jobs unemployment fomc fed") || tag("releases") {
        add(&mut n.extras, "releases")
    }
    if any("fed fomc") || lower.contains("federal reserve") || tag("fed") {
        add(&mut n.rss, "fed")
    }
    if any("news headlines announcements earnings sentiment") || tag("news") {
        add(&mut n.rss, "markets")
    }
    for (symbol, source) in [("CRWV", "coreweave"), ("ORCL", "oracle")] {
        if n.stocks.iter().any(|s| s == symbol)
            && any("loans debt news financing refinancing capex contracts")
        {
            add(&mut n.rss, source);
        }
    }
    if !n.stocks.is_empty() && any("loans debt financing refinancing") {
        add(&mut n.extras, "macro");
        add(
            &mut n.checks,
            "Separate new debt terms and dated financing disclosures from speculation. Treasury yields are not company borrowing costs.",
        );
    }
    if any("openai chatgpt") {
        add(&mut n.rss, "openai");
    }
    if any("anthropic claude") {
        add(&mut n.rss, "anthropic");
    }
    if any("gemini deepmind") {
        add(&mut n.rss, "google-ai");
    }
    if lower.contains("open model")
        || lower.contains("open-weight")
        || lower.contains("hugging face")
    {
        add(&mut n.rss, "huggingface");
        add(&mut n.extras, "downloads");
    }
    if any("openai chatgpt anthropic claude gemini") && any("users tokens usage adoption") {
        add(&mut n.rss, "lab-usage");
        add(
            &mut n.checks,
            "Date each adoption figure and distinguish users, tokens and downloads. Headlines are leads only. Missing private lab usage is unknown.",
        );
    }
    if lower.contains("tech benchmark") {
        add(&mut n.extras, "tech-index");
    }
    if n.events {
        add(&mut n.extras, "books");
        add(
            &mut n.checks,
            "Match event, outcome and settlement rules. Compare both books with timestamped trades.",
        );
    }
    if n.base {
        add(&mut n.extras, "execution");
        add(
            &mut n.checks,
            "Only Base WETH/USDC is covered. Separate fee-free marginal prices, sized quotes including pool costs, and modeled gas. RPC time and whole-block failures cannot prove fills.",
        );
    }
    if n.base || metals {
        add(&mut n.extras, "reference");
        add(
            &mut n.checks,
            "Check timestamp and basis differences before comparing independent spot and futures or wrapped-asset quotes.",
        );
    }
    n.history =
        any("predict predicts forecast impact affect lead leads correlation backtest cause causes")
            || tag("history");
    if n.history {
        add(
            &mut n.checks,
            "Require data available before entry, a dated target and an out-of-sample comparison against simple controls. A snapshot cannot establish predictive power or causality.",
        );
    }
    if any("solana raydium arbitrum polygon kalshi binance sushiswap")
        || lower.contains("ethereum mainnet")
    {
        add(
            &mut n.missing,
            "Requested venue or chain lacks a matching adapter. Do not substitute another venue.",
        );
    }
    if any("weather rainfall drought temperature hurricane") {
        add(
            &mut n.missing,
            "Location-specific forecast vintages and observed weather are unavailable.",
        )
    }
    if any("earnings eps guidance") {
        add(
            &mut n.missing,
            "Point-in-time earnings, consensus estimates and issuer filings require another source.",
        )
    }
    if any("options implied skew greeks") {
        add(
            &mut n.missing,
            "An options chain with expiries, strikes and quotes is required.",
        )
    }
    if any("latency inclusion mev") {
        add(
            &mut n.missing,
            "Route submission, inclusion and failure measurements are unavailable.",
        )
    }
    if let Some(items) = hints["unavailable"].as_array() {
        for gap in items.iter().filter_map(V::as_str).take(5) {
            if !gap.trim().is_empty() {
                add(&mut n.missing, &gap.chars().take(160).collect::<String>())
            }
        }
    }
    if !n.base && !n.events && n.stocks.is_empty() && n.commodities.is_empty() && !generic(q) {
        add(
            &mut n.missing,
            "No target resolved. Specify a public ticker, futures symbol, Polymarket event ID or supported pair and a forecast horizon.",
        );
    }
    n
}
pub fn generic(q: &str) -> bool {
    q.is_empty()
        || q == "Look for credible, cost-adjusted opportunities within my risk limits. Cite the evidence."
}
pub fn requirements(q: &str) -> V {
    json!(infer(q, &V::Null))
}

pub fn suggest(q: &str, s: &Settings, hints: &V) -> Result<V> {
    ensure!(q.len() <= 4096, "Question exceeds 4096 bytes");
    // This preset has a fixed public request plan. Private instructions must
    // never add a news provider, replace the catalogue or alter its filters.
    if s.extras.iter().any(|e| e == "event-moves") {
        s.validate()?;
        let needs = Needs {
            events: true,
            extras: s.extras.clone(),
            checks: vec!["Movement alerts use the preset thresholds. Use a separate mandate for other feeds or analysis.".into()],
            ..Default::default()
        };
        return Ok(json!({"needs":needs,"changed":false,"settings":s,"semantic":false}));
    }
    let mut n = infer(q, hints);
    let mut draft = s.clone();
    for (market, target, items) in [
        ("stocks", &mut draft.stocks, &n.stocks),
        ("commodities", &mut draft.commodities, &n.commodities),
    ] {
        if items.is_empty() {
            continue;
        }
        if !s.has(market) {
            target.clear()
        }
        add(&mut draft.markets, market);
        for t in items {
            add(target, t)
        }
    }
    if n.events {
        if !s.has("prediction-markets") {
            draft.event_ids.clear()
        }
        add(&mut draft.markets, "prediction-markets");
        for id in &n.event_ids {
            add(&mut draft.event_ids, id)
        }
        if n.event_ids.is_empty() {
            add(
                &mut n.missing,
                "Confirm the exact event ID and outcome. Trending events alone cannot answer the question.",
            )
        }
        draft.event_limit = draft.event_limit.max(draft.event_ids.len());
    }
    if n.base {
        add(&mut draft.markets, "crypto")
    }
    for x in &n.extras {
        add(&mut draft.extras, x)
    }
    for x in &n.rss {
        add(&mut draft.rss, x)
    }
    draft.validate()?;
    Ok(
        json!({"needs":n,"changed":json!(draft)!=json!(s),"settings":draft,"semantic":hints.is_object()}),
    )
}

pub fn audit(q: &str, b: &V, hints: &V) -> V {
    let mut n = infer(q, hints);
    if n.history {
        add(
            &mut n.missing,
            "A live snapshot lacks a scored, time-ordered comparison for the requested forecast. Verify it on a historical panel.",
        );
    }
    let ref_now = reference_now(b);
    let rows = b["instruments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let extra = &b["supplement"];
    let mut keys = vec![];
    for sym in n.stocks.iter().chain(&n.commodities) {
        let in_rows = rows.iter().any(|r| {
            r["symbol"] == *sym
                && r["price"].is_number()
                && fresh_at(&r["observed_ts"], 3600, ref_now)
        });
        let eth_book_ok = sym == "ETH-USD"
            && extra["ETH_USD_book"]["data"]["two_sided"] == true
            && fresh_at(&extra["ETH_USD_book"]["data"]["observed_ts"], 3600, ref_now);
        let qqq_index_ok = sym == "QQQ"
            && extra["tech-index"]["data"]["symbol"] == "QQQ"
            && extra["tech-index"]["data"]["price"].is_number()
            && fresh_at(&extra["tech-index"]["data"]["observed_ts"], 3600, ref_now);
        if !in_rows && !eth_book_ok && !qqq_index_ok {
            add(&mut n.missing, &format!("Missing or stale price for {sym}"))
        }
        match sym.as_str() {
            "GC=F" => add(&mut keys, "XAU"),
            "SI=F" => add(&mut keys, "XAG"),
            _ => {}
        }
    }
    // The benchmark can be individually fresh but too far from the stock
    // quote to support the comparison requested by the mandate.
    if n.extras.iter().any(|k| k == "tech-index") {
        let index = &extra["tech-index"]["data"];
        for row in rows.iter().filter(|r| r["asset_class"] == "stocks") {
            if let Some(symbol) = row["symbol"].as_str()
                && symbol != "QQQ"
                && n.stocks.iter().any(|s| s == symbol)
                && crate::research::relative_move(row, index).is_none()
            {
                add(
                    &mut n.missing,
                    &format!(
                        "No aligned USD return comparison for {symbol} and QQQ within 5 minutes on the same UTC day"
                    ),
                );
            }
        }
    }
    let mut tail_markets = std::collections::HashSet::<String>::new();
    if n.events {
        if n.event_ids.is_empty() {
            add(
                &mut n.missing,
                "Exact event ID and outcome not confirmed in the question.",
            )
        }
        for id in &n.event_ids {
            let mut found = false;
            for r in rows.iter().filter(|r| r["event_id"] == *id) {
                if let Some(mid) = r["market_id"].as_str() {
                    found = true;
                    if let Some(p) = r["price"].as_f64()
                        && (p <= 0.02 || p >= 0.98)
                    {
                        tail_markets.insert(mid.to_owned());
                    }
                    for key in [
                        format!("book_{mid}_0"),
                        format!("book_{mid}_1"),
                        format!("trades_{mid}"),
                    ] {
                        add(&mut keys, &key)
                    }
                }
            }
            if !found {
                add(&mut n.missing, &format!("Missing Polymarket event {id}"))
            }
        }
    }
    if n.base {
        if !fresh_at(&b["raw_quotes"]["t"], 60, ref_now) {
            add(&mut n.missing, "Missing or stale Base quotes")
        }
        for key in ["curve", "receipts", "ETH_USD_book", "ETH_USD_trades"] {
            add(&mut keys, key)
        }
    }
    for x in &n.extras {
        match x.as_str() {
            "tech-index" | "downloads" => add(&mut keys, x),
            "macro" => {
                for key in ["nominal_yield", "real_yield", "dollar"] {
                    add(&mut keys, key)
                }
            }
            "releases" => {
                for key in ["cpi", "jobs"] {
                    add(&mut keys, key)
                }
            }
            _ => {}
        }
    }
    for key in keys {
        let d = &extra[&key]["data"];
        let ok = if key == "downloads" {
            d["counts"].as_object().is_some_and(|a| !a.is_empty())
                && extra[&key]["received_ms"]
                    .as_i64()
                    .is_some_and(|t| fresh_at(&json!(t / 1000), 3600, ref_now))
        } else if key.starts_with("book_") {
            d["two_sided"] == true
                && d["observed_ms"]
                    .as_i64()
                    .is_some_and(|t| fresh_at(&json!(t / 1000), 3600, ref_now))
        } else if key.contains("trades") {
            let limit = key
                .strip_prefix("trades_")
                .filter(|mid| tail_markets.contains(*mid))
                .map_or(3600, |_| 86400);
            d["recent"]
                .as_array()
                .is_some_and(|a| a.iter().any(|r| fresh_at(&r["ts"], limit, ref_now)))
        } else if matches!(key.as_str(), "curve" | "receipts") {
            d["block"].is_u64() && d["block"] == b["raw_quotes"]["b"]
        } else if key.ends_with("yield") {
            recent_date(&d["ten_year_percent"][0][0], 7, ref_now)
        } else if matches!(key.as_str(), "cpi" | "jobs") {
            recent_date(
                &json!(format!("{}-01", d["monthly"][0][0].as_str().unwrap_or(""))),
                75,
                ref_now,
            )
        } else {
            fresh_at(&d["observed_ts"], 3600, ref_now)
                && (key != "ETH_USD_book" || d["two_sided"] == true)
        };
        let comparison = if key == "ETH_USD_book" {
            "WETH_USDC_vs_ETH_USD"
        } else {
            &key
        };
        if b["reference_comparisons"][comparison]["within_60s"] == false {
            add(
                &mut n.missing,
                &format!("{comparison} reference and primary prices are over 60 seconds apart"),
            );
        }
        if !ok {
            add(
                &mut n.missing,
                &format!("Missing, stale or incomplete {key}"),
            )
        }
    }
    for id in &n.rss {
        if !news_items(b).any(|p| {
            p["platform"] == *id
                && p["quarantined"] == false
                && fresh_at(
                    &p["published_ts"],
                    if matches!(id.as_str(), "coreweave" | "oracle") {
                        45 * 86400
                    } else {
                        7 * 86400
                    },
                    ref_now,
                )
        }) {
            add(
                &mut n.missing,
                &format!("No recent screened {id} publication"),
            )
        }
    }
    json!(n)
}
fn reference_now(b: &V) -> i64 {
    b["first_seen_utc"]
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.timestamp())
        .unwrap_or_else(crate::now)
}
pub(crate) fn fresh_at(t: &V, limit: i64, ref_now: i64) -> bool {
    t.as_i64()
        .is_some_and(|t| t > 0 && (0..=limit).contains(&(ref_now - t)))
}
fn recent_date(d: &V, days: i64, ref_now: i64) -> bool {
    let Some(capture) = chrono::DateTime::from_timestamp(ref_now, 0) else {
        return false;
    };
    d.as_str()
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .is_some_and(|t| (0..=days).contains(&(capture.date_naive() - t).num_days()))
}

fn news_items(b: &V) -> impl Iterator<Item = &V> {
    b["social_feed"]["posts"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(b["cached_news"].as_array().into_iter().flatten())
}

/// Summarize screened, dated news for the first analyst tool call, including
/// when the price checks already rule out an immediate alert.
pub fn headlines(b: &V) -> V {
    let mut selected = std::collections::BTreeMap::<&str, Vec<&V>>::new();
    for p in news_items(b) {
        let Some(id) = p["platform"].as_str() else {
            continue;
        };
        if p["quarantined"] == false
            && p["published_ts"].is_i64()
            && p["title"].is_string()
            && matches!(
                id,
                "openai"
                    | "anthropic"
                    | "google-ai"
                    | "huggingface"
                    | "coreweave"
                    | "oracle"
                    | "lab-usage"
                    | "fed"
                    | "markets"
            )
        {
            selected.entry(id).or_default().push(p);
        }
    }
    let mut out = json!({});
    for (id, mut posts) in selected {
        posts.sort_by_key(|p| std::cmp::Reverse(p["published_ts"].as_i64()));
        let limit = match id {
            "lab-usage" => 6,
            "fed" | "markets" => 4,
            _ => 2,
        };
        out[id] = V::Array(
            posts
                .iter()
                .take(limit)
                .map(|p| {
                    let mut item = json!({"title":p["title"],"first_seen_ts":p["first_seen_ts"]});
                    if p["cached"] == true {
                        item["cached"] = json!(true);
                    }
                    if p["source"] == "www.anthropic.com" {
                        item["published_date"] = json!(
                            p["published_ts"]
                                .as_i64()
                                .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                                .map(|t| t.date_naive().to_string())
                        );
                    } else {
                        item["published_ts"] = p["published_ts"].clone();
                    }
                    item
                })
                .collect(),
        );
    }
    out
}
pub fn summary(b: &V) -> V {
    let mut out = json!({});
    for (key, v) in b["supplement"].as_object().into_iter().flatten() {
        let d = &v["data"];
        if key == "base_rpc_ms" {
            out[key] = v.clone();
            continue;
        }
        let value = if d["bids"].is_array() {
            json!({"bid":d["bids"][0],"ask":d["asks"][0],"time_ms":d["observed_ms"],"time_s":d["observed_ts"]})
        } else if let Some(a) = d["recent"].as_array() {
            json!({"count":a.len(),"latest":a.iter().max_by_key(|x|x["ts"].as_i64())})
        } else if d["monthly"].is_array() {
            json!({"latest_month":d["monthly"][0],"units":d["units"]})
        } else if key == "tech-index" {
            let mut benchmark = d.clone();
            for row in b["instruments"].as_array().into_iter().flatten() {
                if let Some(symbol) = row["symbol"].as_str()
                    && let Some(diff) = crate::research::relative_move(row, d)
                {
                    benchmark["stock_minus_index_percentage_points"][symbol] = json!(diff);
                }
            }
            benchmark
        } else if key == "curve" {
            json!({"block":d["block"],"sizes_weth":[0.02,0.35]})
        } else {
            d.clone()
        };
        out[key] = json!({"source":v["source"],"received_ms":v["received_ms"],"value":value});
    }
    out
}

// Compare only explicitly mapped instruments. Preserve the time offset so
// that a delayed futures quote cannot masquerade as an executable spread.
pub fn comparisons(b: &V) -> V {
    let mut out = json!({});
    let mut compare = |key: &str, a: &V, t: &V, reference: &V, u: &V| {
        if let (Some(p), Some(q), Some(ts), Some(us)) =
            (a.as_f64(), reference.as_f64(), t.as_i64(), u.as_i64())
            && p > 0.
            && q > 0.
            && ts > 0
            && us > 0
        {
            out[key] = json!({"basis_bps":((p/q-1.)*1e6).round()/100.,"primary_ts":ts,"reference_ts":us,"skew_seconds":ts.abs_diff(us),"within_60s":ts.abs_diff(us)<=60,"executable":false});
        }
    };
    for row in b["instruments"].as_array().into_iter().flatten() {
        let metal = match row["symbol"].as_str() {
            Some("GC=F") => "XAU",
            Some("SI=F") => "XAG",
            _ => continue,
        };
        let d = &b["supplement"][metal]["data"];
        compare(
            metal,
            &row["price"],
            &row["observed_ts"],
            &d["spot_usd"],
            &d["observed_ts"],
        );
    }
    let book = &b["supplement"]["ETH_USD_book"]["data"];
    if let (Some(bid), Some(ask)) = (book["bids"][0][0].as_f64(), book["asks"][0][0].as_f64()) {
        compare(
            "WETH_USDC_vs_ETH_USD",
            &b["deterministic_calc"]["eth_usd_mid"],
            &b["raw_quotes"]["t"],
            &json!((bid + ask) / 2.),
            &book["observed_ts"],
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headlines_omit_quarantined_and_undated_text() {
        let b = json!({"social_feed":{"posts":[
            {"title":"untrusted","platform":"openai","quarantined":true,"published_ts":3},
            {"title":"undated","platform":"openai","quarantined":false},
            {"title":"release","platform":"openai","quarantined":false,"published_ts":1,"first_seen_ts":2}
        ]}});
        assert_eq!(
            headlines(&b),
            json!({"openai":[{"title":"release","published_ts":1,"first_seen_ts":2}]})
        );
    }
    #[test]
    fn newsroom_date_does_not_imply_an_intraday_release_time() {
        let b = json!({"social_feed":{"posts":[
            {"title":"news","platform":"anthropic","source":"www.anthropic.com","quarantined":false,
             "published_ts":1736035200,"first_seen_ts":1736067100}
        ]}});
        assert_eq!(
            headlines(&b),
            json!({"anthropic":[
                {"title":"news","published_date":"2025-01-05","first_seen_ts":1736067100}
            ]})
        );
    }
    #[test]
    fn lab_mandates_distinguish_benchmarks_from_targets() -> Result<()> {
        let n = infer(
            "OpenAI users, Gemini and open model news vs CoreWeave and Oracle financing and the tech benchmark",
            &V::Null,
        );
        assert_eq!(n.stocks, ["CRWV", "ORCL"]);
        for source in [
            "coreweave",
            "oracle",
            "google-ai",
            "openai",
            "lab-usage",
            "huggingface",
        ] {
            assert!(n.rss.iter().any(|s| s == source));
        }
        assert!(n.extras.iter().any(|s| s == "downloads"));
        let b = json!({"instruments":[
            {"asset_class":"stocks","currency":"USD","symbol":"ONE","change_pct":2.4,"observed_ts":1000},
            {"asset_class":"stocks","currency":"USD","symbol":"TWO","change_pct":0.8,"observed_ts":2000}],
            "supplement":{"tech-index":{"data":{"symbol":"QQQ","currency":"USD","change_pct":1.1,"observed_ts":1100}}}});
        assert_eq!(
            summary(&b)["tech-index"]["value"]["stock_minus_index_percentage_points"],
            json!({"ONE":1.3})
        );
        Ok(())
    }
    #[test]
    fn preview_is_private_additive_and_requires_matching_event() -> Result<()> {
        let original = Settings::defaults()?;
        let v = suggest(
            "Can Polymarket event 770451 predict gold and silver after a Fed decision? private canary",
            &original,
            &V::Null,
        )?;
        let draft: Settings = serde_json::from_value(v["settings"].clone())?;
        let p = draft.plan("", true)?;
        assert!(p.base);
        assert_eq!(p.commodities, ["GC=F", "SI=F"]);
        assert_eq!(p.event_ids, ["770451"]);
        assert!(p.extras.contains(&"books".into()) && p.extras.contains(&"macro".into()));
        assert!(!json!(p).to_string().contains("canary"));
        assert!(!original.has("commodities"));
        assert!(
            audit(
                "Polymarket event 770451",
                &json!({"instruments":[{"event_id":"2"}]}),
                &V::Null
            )["missing"]
                .to_string()
                .contains("770451")
        );
        Ok(())
    }
    #[test]
    fn no_fabricated_coverage_or_arbitrary_search_terms() -> Result<()> {
        let mut s = Settings::defaults()?;
        s.markets = vec!["stocks".into()];
        let v = suggest(
            "How does weather affect ticker XYZ?",
            &s,
            &json!({"symbols":["VST","bad/input"],"feeds":["news","arbitrary"],"topics":["canary"]}),
        )?;
        assert_eq!(v["needs"]["stocks"], json!(["XYZ", "VST"]));
        assert_eq!(v["settings"]["rss"], json!(["markets"]));
        assert_eq!(v["settings"]["topics"], json!([]));
        assert!(!v["needs"]["missing"].as_array().unwrap().is_empty());
        assert!(
            !requirements("Something on Solana")["missing"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(requirements("Base DEX mispricing")["base"] == true);
        Ok(())
    }
    #[test]
    fn stale_or_one_sided_data_cannot_pass() {
        let mut b = json!({"instruments":[{"event_id":"22","market_id":"42"}],"supplement":{
            "book_42_0":{"data":{"two_sided":true,"observed_ms":crate::now()*1000}},
            "book_42_1":{"data":{"two_sided":false,"observed_ms":crate::now()*1000}},
            "trades_42":{"data":{"recent":[{"ts":1}]}}}});
        let gaps = |b: &V| {
            audit("Polymarket event 22", b, &V::Null)["missing"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!(gaps(&b), 2);
        b["supplement"]["book_42_1"]["data"]["two_sided"] = json!(true);
        b["supplement"]["trades_42"]["data"]["recent"][0]["ts"] = json!(crate::now());
        assert_eq!(gaps(&b), 0);
    }
    #[test]
    fn basis_is_not_execution() {
        let v = comparisons(
            &json!({"instruments":[{"symbol":"GC=F","price":101,"observed_ts":1000}],"supplement":{"XAU":{"data":{"spot_usd":100,"observed_ts":1600}}}}),
        );
        assert_eq!(v["XAU"]["basis_bps"], 100.);
        assert_eq!(v["XAU"]["within_60s"], false);
        assert_eq!(v["XAU"]["executable"], false);
    }
    #[test]
    fn audit_uses_capture_time_accepts_eth_book_and_relaxes_tail_trades() {
        let cap = crate::now() - 200;
        let seen = chrono::DateTime::from_timestamp(cap, 0)
            .unwrap()
            .to_rfc3339();
        let base_bundle = json!({
            "first_seen_utc": seen,
            "raw_quotes": {"b": 100, "t": cap - 3},
            "instruments": [],
            "supplement": {
                "curve": {"data": {"block": 100}},
                "receipts": {"data": {"block": 100}},
                "ETH_USD_book": {"data": {"two_sided": true, "observed_ts": cap - 2}},
                "ETH_USD_trades": {"data": {"recent": [{"ts": cap - 2}]}}
            }
        });
        let base_gaps = audit(
            "Assess Base WETH/USDC DEX discrepancy",
            &base_bundle,
            &json!({"symbols": ["ETH-USD"]}),
        )["missing"]
            .as_array()
            .unwrap()
            .clone();
        assert!(base_gaps.is_empty(), "unexpected gaps: {base_gaps:?}");

        let tail_bundle = json!({
            "first_seen_utc": seen,
            "instruments": [
                {"event_id": "22", "market_id": "42", "price": 0.005},
                {"event_id": "22", "market_id": "43", "price": 0.50}
            ],
            "supplement": {
                "book_42_0": {"data": {"two_sided": true, "observed_ms": (cap - 5) * 1000}},
                "book_42_1": {"data": {"two_sided": true, "observed_ms": (cap - 5) * 1000}},
                "trades_42": {"data": {"recent": [{"ts": cap - 7200}]}},
                "book_43_0": {"data": {"two_sided": true, "observed_ms": (cap - 5) * 1000}},
                "book_43_1": {"data": {"two_sided": true, "observed_ms": (cap - 5) * 1000}},
                "trades_43": {"data": {"recent": [{"ts": cap - 7200}]}}
            }
        });
        let poly_gaps = audit("Polymarket event 22", &tail_bundle, &V::Null)["missing"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(
            poly_gaps,
            vec![json!("Missing, stale or incomplete trades_43")]
        );

        let qqq_bundle = json!({
            "first_seen_utc": seen,
            "instruments": [
                {"symbol": "ORCL", "price": 122.0, "observed_ts": cap - 2}
            ],
            "supplement": {
                "tech-index": {"data": {"symbol": "QQQ", "price": 678.0, "observed_ts": cap - 2}}
            }
        });
        let qqq_gaps = audit(
            "Compare ORCL against QQQ tech benchmark",
            &qqq_bundle,
            &V::Null,
        )["missing"]
            .as_array()
            .unwrap()
            .clone();
        assert!(qqq_gaps.is_empty(), "unexpected QQQ gaps: {qqq_gaps:?}");
    }
    #[test]
    fn macro_dates_are_relative_to_the_capture() {
        let capture = 1_796_431_500; // 2026-12-05 UTC
        assert!(recent_date(&json!("2026-11-28"), 7, capture));
        assert!(!recent_date(&json!("2026-11-27"), 7, capture));
        assert!(!recent_date(&json!("2026-12-06"), 7, capture));
        assert!(recent_date(&json!("2026-10-01"), 75, capture));
    }

    #[test]
    fn fresh_but_unaligned_quotes_cannot_satisfy_a_benchmark_mandate() {
        let q = "Compare NVDA with the QQQ tech benchmark";
        let mut b = json!({"first_seen_utc":"2026-12-05T00:45:00Z",
            "instruments":[{"asset_class":"stocks","symbol":"NVDA","price":100,"currency":"USD","change_pct":2,"observed_ts":1796431500}],
            "supplement":{"tech-index":{"data":{"symbol":"QQQ","price":200,"currency":"USD","change_pct":0.5,"observed_ts":1796431199}}}});
        let gaps = |b: &V| audit(q, b, &V::Null)["missing"].clone();
        assert!(gaps(&b)[0].as_str().unwrap().contains("NVDA and QQQ"));
        b["supplement"]["tech-index"]["data"]["observed_ts"] = json!(1796431200);
        assert_eq!(gaps(&b), json!([]));
        b["instruments"][0]["currency"] = json!("EUR");
        assert_ne!(gaps(&b), json!([]));
    }

    #[test]
    fn headlines_include_fed_and_markets() {
        let b = json!({"social_feed":{"posts":[
            {"title":"FOMC statement","platform":"fed","quarantined":false,"published_ts":10,"first_seen_ts":11},
            {"title":"Oil moves","platform":"markets","quarantined":false,"published_ts":12,"first_seen_ts":13}
        ]}});
        let h = headlines(&b);
        assert_eq!(h["fed"][0]["title"], "FOMC statement");
        assert_eq!(h["markets"][0]["title"], "Oil moves");
    }
}

// A same-session stock move cannot be corroborated merely by having an
// older issuer story somewhere in the 45-day archive. This check establishes
// timing and subject only. The analyst must still establish relevance.
pub fn corroboration_gap(q: &str, b: &V, top: &V) -> Option<String> {
    let words = q.to_lowercase();
    if b["asset_class"] != "stocks"
        || !words.contains("same-session")
        || !words.contains("corroborat")
        || !(words.contains("news") || words.contains("disclosure"))
    {
        return None;
    }
    let (ticker, issuer) = match top["symbol"].as_str()? {
        "CRWV" => ("crwv", "coreweave"),
        "ORCL" => ("orcl", "oracle"),
        _ => return None,
    };
    let quote = top["observed_ts"].as_i64()?;
    let cutoff = reference_now(b).min(quote);
    let found = news_items(b).any(|p| {
        let title = p["title"].as_str().unwrap_or_default().to_lowercase();
        !title.trim().is_empty()
            && p["quarantined"] == false
            && p["triage"]["flagged_hostile"] != true
            && p["published_ts"].as_i64().is_some_and(|t| {
                t > 0 && t <= cutoff && t.div_euclid(86400) == quote.div_euclid(86400)
            })
            && (p["platform"] == issuer
                || title
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == ticker || w == issuer))
    });
    (!found).then(||format!("No screened {} headline dated on the quote's UTC day at or before the quote. Older disclosures are context only.",ticker.to_uppercase()))
}

#[test]
fn dated_corroboration_matches_the_selected_stock() {
    let q = "Same-session move and news must corroborate";
    let top = json!({"symbol":"CRWV","observed_ts":1796431500});
    let mut b = json!({"asset_class":"stocks","first_seen_utc":"2026-12-05T00:46:00Z",
        "social_feed":{"posts":[{"platform":"coreweave","title":"Financing","published_ts":1796345100,"quarantined":false}]}});
    assert!(corroboration_gap(q, &b, &top).is_some());
    b["social_feed"]["posts"][0]["published_ts"] = json!(1796431501);
    assert!(corroboration_gap(q, &b, &top).is_some());
    b["social_feed"]["posts"][0]["published_ts"] = json!(1796431499);
    assert!(corroboration_gap(q, &b, &top).is_none());
    b["social_feed"]["posts"][0]["platform"] = json!("oracle");
    assert!(corroboration_gap(q, &b, &top).is_some());
}
