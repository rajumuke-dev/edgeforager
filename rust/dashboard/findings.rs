//! Read-only explanations of saved decisions. Never re-score a past observation
//! with today's settings, or use the most recent scan as its source.
use super::{V, json, txt};
use std::{fs, io::Read, os::unix::fs::OpenOptionsExt, path::Path};

fn esc(s: &str) -> String {
    html_escape::encode_text(s).into_owned()
}
fn field(v: &V) -> String {
    esc(txt(v))
}

// Older cards lack venue, timestamp or trade leg details. Only supplement them
// from their own snapshot, which may already have expired under retention.
pub(super) fn snapshot(dir: &Path, card: &V) -> Option<V> {
    let id = card["snapshot_id"].as_str()?;
    if id.is_empty()
        || id.len() > 140
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || !dir.symlink_metadata().ok()?.is_dir()
    {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(format!("{id}.json")))
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > 12 * 1024 * 1024 {
        return None;
    }
    let b: V =
        serde_json::from_reader(std::io::BufReader::new(file.take(12 * 1024 * 1024))).ok()?;
    (b["snapshot_id"] == id
        && b["block"] == card["block"]
        && (card["source_mode"].is_null() || card["source_mode"] == b["source_mode"]))
        .then_some(b)
}

fn pool(id: &V) -> String {
    match id.as_str() {
        Some("U1" | "U5") => format!("Uniswap ({})", txt(id)),
        Some("P1" | "P5") => format!("PancakeSwap ({})", txt(id)),
        _ => field(id),
    }
}

fn signed(n: f64, precision: usize) -> String {
    if n < 0. {
        format!("−{:.*}", precision, -n)
    } else if n > 0. {
        format!("+{n:.precision$}")
    } else {
        format!("{:.precision$}", 0.)
    }
}

// Plot the three stored values on one signed scale. Net is recorded separately
// because the scorer rounds only after subtracting costs.
fn chart(a: &V) -> Option<String> {
    let gross = a["gross_edge_bps"].as_f64()?;
    let cost = a["modeled_cost_bps"].as_f64()?;
    let net = a["expected_edge_bps"].as_f64()?;
    if cost < 0. {
        return None;
    }
    let scale = gross.abs().max(cost).max(net.abs()).max(0.01);
    let heading = if a["score_basis"]
        .as_str()
        .is_some_and(|s| s.starts_with("Heuristic"))
    {
        "Heuristic ranking"
    } else {
        "Estimated edge"
    };
    let mut out = format!(
        r#"<figure class="edge-chart"><figcaption>{heading} <span>1 bp = 0.01%</span></figcaption>"#
    );
    for (label, value) in [
        ("Before costs", gross),
        ("Costs", -cost),
        ("After costs", net),
    ] {
        let width = value.abs() / scale * 50.;
        let side = if value < 0. { "loss" } else { "gain" };
        out.push_str(&format!(
            r#"<div class="edge-bar {side}"><span>{label}</span>
            <span class="track" aria-hidden="true"><i style="width:{width:.3}%"></i></span>
            <span>{} bp</span></div>"#,
            signed(value, 2)
        ));
    }
    out.push_str("</figure>");
    Some(out)
}

fn explanation(c: &V, base: bool) -> String {
    let a = &c["alpha_metrics"];
    let n = &c["authoritative_numbers"];
    let top = &a["ranked_universe"][0];
    let net = a["expected_edge_bps"].as_f64();
    let mut lines = Vec::new();
    if base {
        if let Some(block) = c["block"].as_u64() {
            lines.push(format!("Block {block}."));
        }
        if let Some(value) = n["net_usdc"].as_f64() {
            let size = n["matched_size_weth"]
                .as_f64()
                .map(|s| format!(" for {s:.2} WETH"))
                .unwrap_or_default();
            lines.push(format!(
                "Estimated net{size} after gas is {} USDC.",
                signed(value, 6)
            ));
        }
        if let (Some(gross), Some(net)) = (a["gross_edge_bps"].as_f64(), net) {
            let spread = if gross < 0. {
                "The sell quote was already below the buy quote before gas."
            } else if gross == 0. {
                "The quotes show no spread at this precision."
            } else if net <= 0. {
                "Gas used up the price gap between the two exchanges."
            } else {
                "The quoted price gap exceeded estimated gas costs."
            };
            lines.push(spread.into());
        }
    } else if a["direction"] == "EVENT_WATCH" {
        lines.push("The model uses news signals and event volume to flag markets to watch. Lower liquidity raises estimated costs.".into());
    } else if let Some(change) = top["change_pct"].as_f64() {
        let thesis = match txt(&a["direction"]) {
            "MOMENTUM_LONG" | "MOMENTUM_SHORT" => "The model assumes the move continues.",
            "MEAN_REVERSION_LONG" | "MEAN_REVERSION_SHORT" => {
                "The model assumes the move reverses."
            }
            "FLAT" => "There was no directional signal.",
            _ => "",
        };
        lines.push(format!(
            "{} moved {}% from the reference close. {thesis}",
            field(&top["symbol"]),
            signed(change, 3)
        ));
    }
    if c["rejected_by_validator"] == true || c["sandbox_checks_matched"] == false {
        lines.push("Validation failed. See the checks below.".into());
    } else if n["fits_portfolio"] == false && net.is_some_and(|v| v > 0.) {
        lines.push("The estimate failed the portfolio rules.".into());
    } else if a["conviction_tier"] == "NO_EDGE" && net.is_some_and(|v| v > 0.) {
        lines.push("The positive estimate fell short of the review criteria.".into());
    } else if !base && net.is_some_and(|v| v <= 0.) {
        lines.push("Estimated costs leave no positive edge.".into());
    } else if c["verdict"] == "EXPIRED" {
        lines.push("The quote expired before review.".into());
    } else if c["verdict"] == "INSUFFICIENT_EVIDENCE" {
        lines.push("There was too little evidence for a decision.".into());
    } else if net.is_some_and(|v| v > 0.) {
        if c["verdict"] == "REVIEW" {
            lines.push("Flagged for human review.".into());
        } else if c["verdict"] == "REJECT" {
            lines.push("The analyst rejected this estimate. See the objection below.".into());
        }
    }
    if lines.is_empty() {
        return field(&c["analyst_summary"]);
    }
    lines.join(" ")
}

fn figures(c: &V, b: &V, row: &V, base: bool) -> String {
    let a = &c["alpha_metrics"];
    let n = &c["authoritative_numbers"];
    if base {
        let mut facts = vec![];
        if let Some(size) = n["matched_size_weth"].as_f64() {
            facts.push(format!("{size:.2} WETH"));
            let leg = &b["deterministic_calc"]["sizes"][format!("{size:.2}")];
            if leg["size_weth"].as_f64() == Some(size)
                && leg["buy_pool"] == n["route"]["buy_pool"]
                && leg["sell_pool"] == n["route"]["sell_pool"]
                && leg["net_usdc"] == n["net_usdc"]
                && let (Some(buy), Some(sell), Some(gas)) = (
                    leg["buy_usdc"].as_f64(),
                    leg["sell_usdc"].as_f64(),
                    leg["gas_usdc"].as_f64(),
                )
            {
                if let Some(gap) = leg["spot_gap_bps"].as_f64() {
                    facts.push(format!(
                        "Marginal gap {gap:.2} bp · At size before gas {:.6} USDC",
                        sell - buy
                    ));
                }
                facts.push(format!(
                    "Buy for {buy:.6} USDC · Sell for {sell:.6} USDC · Gas {gas:.6} USDC"
                ));
            }
        }
        if let Some(block) = c["block"].as_u64() {
            facts.push(format!("Block {block}"));
        }
        return facts.join(" · ");
    }
    let top = &a["ranked_universe"][0];
    let mut facts = vec![];
    if a["direction"] == "EVENT_WATCH" {
        if let Some(price) = row["price"].as_f64() {
            let outcome = row["outcome_name"].as_str().unwrap_or("Outcome");
            facts.push(format!("{} price {:.2}%", esc(outcome), price * 100.));
        }
        if let Some(spread) = row["spread"].as_f64() {
            facts.push(format!(
                "Quoted spread {:.2} percentage points",
                100. * spread
            ));
        }
        if let Some(id) = top["market_id"].as_str() {
            facts.push(format!("Market {}", esc(id)));
        }
        for (label, key) in [("Volume", "volume_usd"), ("Liquidity", "liquidity_usd")] {
            if let Some(value) = row[key].as_f64() {
                facts.push(format!("{label} ${value:.2}"));
            }
        }
        if let Some(score) = a["catalyst_score"].as_f64() {
            facts.push(format!("News signal {score:.2} on a −1 to +1 scale"));
        }
    } else {
        if let Some(price) = top["price"].as_f64().filter(|p| *p > 0.) {
            let currency = top["currency"]
                .as_str()
                .or_else(|| row["currency"].as_str())
                .unwrap_or("");
            facts.push(format!("Quote {price} {}", esc(currency)));
        }
        if let Some(prev) = row["prev_close"].as_f64() {
            facts.push(format!("Reference close {prev}"));
        }
        if let (Some(low), Some(high)) =
            (row["range_5d_low"].as_f64(), row["range_5d_high"].as_f64())
        {
            facts.push(format!("5-day range {low}–{high}"));
        }
    }
    facts.join(" · ")
}

// Reuse the recorded test when available. Other Base cards can test how
// often positive gaps at their quoted size persisted before this observation.
pub(super) fn historical_test(c: &V) -> Option<V> {
    let n = &c["authoritative_numbers"];
    let route = &n["route"];
    let size = n["matched_size_weth"].as_f64()?;
    if !(n["mode"].is_null() || n["mode"] == "base-dex")
        || !(c["asset_class"].is_null() || c["asset_class"] == "crypto")
        || !matches!(size, 0.07 | 0.70)
        || !matches!(
            (route["buy_pool"].as_str()?, route["sell_pool"].as_str()?),
            ("U1" | "U5", "P1" | "P5") | ("P1" | "P5", "U1" | "U5")
        )
    {
        return None;
    }
    let saved = &c["validation"];
    if let Some(idea) = saved["case"]["idea"].as_object()
        && idea.get("size_weth").and_then(V::as_f64) == Some(size)
        && let (Some(from), Some(end)) = (saved["from"].as_i64(), saved["end"].as_i64())
        && from < end
    {
        return Some(json!({"idea":idea,"from":from,"end":end,"id":saved["id"]}));
    }
    let end = chrono::DateTime::parse_from_rfc3339(c["observed_utc"].as_str()?)
        .ok()?
        .timestamp();
    Some(json!({
        "idea":{"name":format!("Base price gaps · {size:.2} WETH"),"size_weth":size,
            "min_net_bps":0,"horizon_seconds":60},
        "from":end - 30 * 86400,"end":end
    }))
}

pub(super) fn render(c: &V, dir: &Path, history: &super::filters::History) -> String {
    let b = snapshot(dir, c).unwrap_or_default();
    let a = &c["alpha_metrics"];
    let n = &c["authoritative_numbers"];
    let top = &a["ranked_universe"][0];
    let row = b["instruments"]
        .as_array()
        .and_then(|rows| {
            rows.iter().find(|r| {
                top["symbol"].is_string()
                    && r["symbol"] == top["symbol"]
                    && r["price"] == top["price"]
            })
        })
        .unwrap_or(&V::Null);
    let base =
        n["mode"] == "base-dex" || n["route"].is_object() || a["direction"] == "CROSS_VENUE_ARB";
    let venue = top["venue"].as_str().or_else(|| row["venue"].as_str());
    let provider = if base {
        "Base · WETH/USDC pool quotes"
    } else {
        match venue {
            Some("equities-public") => "Yahoo Finance · Stocks and ETFs",
            Some("futures-energy") => "Yahoo Finance · Futures",
            Some("polymarket") => "Polymarket · Events",
            Some(other) => other,
            None => "Source unavailable",
        }
    };
    let source = c["source_mode"]
        .as_str()
        .or_else(|| b["source_mode"].as_str());
    let mode = match source {
        Some("live-openshell-a") => "Live snapshot",
        Some("pinned-openshell-a") => "Historical block",
        Some("archive") => "Archive replay",
        Some(s) => s,
        None => "Collection mode unknown",
    };
    let time = top["observed_ts"]
        .as_i64()
        .or_else(|| row["observed_ts"].as_i64())
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .or_else(|| {
            c["observed_utc"]
                .as_str()?
                .parse::<chrono::DateTime<chrono::Utc>>()
                .ok()
        })
        .map(|d| d.format("%e %b %Y, %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| field(&c["observed_utc"]));
    let title = if base && n["route"].is_object() {
        format!(
            "{} → {}",
            pool(&n["route"]["buy_pool"]),
            pool(&n["route"]["sell_pool"])
        )
    } else if top["symbol"].is_string() && top["name"] == top["symbol"] {
        field(&top["symbol"])
    } else {
        field(&a["instrument"])
    };
    let valid = c["verdict"] == "REVIEW"
        && c["rejected_by_validator"] == false
        && c["sandbox_checks_matched"] != false;
    let cls = if valid { "good" } else { "neutral" };
    let score = a["alpha_score"]
        .as_f64()
        .map(|s| format!("Score {s:.1} / 100"))
        .unwrap_or_else(|| "Unscored".into());
    let mut reason = explanation(c, base);
    if let Some(gap) = a["evidence_gaps"][0].as_str() {
        reason.push_str(&format!("<br><strong>Evidence gap</strong> · {}", esc(gap)));
    }
    let mut comparisons = String::new();
    let lines = super::comparison::lines(c, &b, dir, history);
    if !lines.is_empty() {
        comparisons
            .push_str(r#"<section class="recorded-comparisons"><h3>Recorded comparisons</h3>"#);
        for line in lines {
            comparisons.push_str(&format!("<p>{}</p>", esc(&line)));
        }
        comparisons.push_str("</section>");
    }
    let chart = chart(a)
        .unwrap_or_else(|| "<small>Cost breakdown unavailable for this snapshot.</small>".into());
    let facts = figures(c, &b, row, base);
    let mut evidence = String::new();
    let mut entry = |label: &str, value: String| {
        if !value.is_empty() && value != "—" {
            evidence.push_str(&format!("<dt>{label}</dt><dd>{value}</dd>"));
        }
    };
    entry("Quote details", facts);
    if let Some(mode) = source {
        let feed = match (base, venue, mode) {
            (true, _, "archive") => "Recorded Base pool quotes",
            (true, _, "live-openshell-a" | "pinned-openshell-a") => "Base RPC · mainnet.base.org",
            (_, Some("equities-public" | "futures-energy"), "live-openshell-a") => {
                "Yahoo Finance · query1.finance.yahoo.com"
            }
            (_, Some("polymarket"), "live-openshell-a") => "Polymarket · gamma-api.polymarket.com",
            _ => "",
        };
        entry("Price source", feed.into());
    }
    entry("Snapshot", field(&c["snapshot_id"]));
    if let Some(source) = b["social_feed"]["source"].as_str().filter(|s| *s != "none") {
        entry("News sources", esc(&source.replace('+', " · ")));
    }
    if !base
        && top["change_pct"].is_number()
        && matches!(venue, Some("equities-public" | "futures-energy"))
    {
        entry(
            "Model assumption",
            "Each percentage point of movement (relative to QQQ when shown) contributes 15 bp before costs, capped at 120 bp. This rule ranks findings. It does not forecast returns."
                .into(),
        );
    }
    let list = |values: &V| {
        values
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str)
            .map(esc)
            .collect::<Vec<_>>()
            .join("<br>")
    };
    let fit = match n["fits_portfolio"].as_bool() {
        Some(true) => "Passed",
        Some(false) => "Failed",
        None => "Unknown",
    };
    let why = list(&n["reasons"]);
    entry(
        "Portfolio checks",
        if why.is_empty() {
            fit.into()
        } else {
            format!("{fit} · {why}")
        },
    );
    let flags = list(&c["validator_flags"]);
    entry(
        "Validation",
        if !flags.is_empty() {
            flags
        } else if c["sandbox_checks_matched"] == false {
            "Sandbox and host checks disagree.".into()
        } else if c["rejected_by_validator"] == true {
            "Rejected by the validator.".into()
        } else if c["rejected_by_validator"] == false && c["validator_flags"] == json!([]) {
            "No flags recorded.".into()
        } else {
            "No validation record.".into()
        },
    );
    entry("Missing evidence", list(&a["evidence_gaps"]));
    if let Some(rel) = top["relative_change_pct"].as_f64() {
        entry("Relative to QQQ", format!("{rel:+.3} percentage points"));
    }
    if reason != field(&c["analyst_summary"]) {
        entry("Analyst summary", field(&c["analyst_summary"]));
    }
    entry("Strongest objection", field(&c["strongest_objection"]));
    entry("Next check", field(&c["next_check"]));
    let raw = json!({
        "snapshot_id":c["snapshot_id"], "source_mode":c["source_mode"], "block":c["block"],
        "alpha_metrics":a, "numbers":n, "validator_flags":c["validator_flags"], "runtime":c["runtime"]
    });
    let mandate = c["mandate_name"]
        .as_str()
        .map(|name| format!("{} · ", esc(name)))
        .unwrap_or_default();
    let key = crate::digest(c.get("card_id").unwrap_or(c).to_string());
    let test = historical_test(c)
        .map(|spec| format!(
            r#"<button type="button" class="historical-test" aria-haspopup="dialog" data-test-spec="{}">Test this finding against historical data</button>"#,
            html_escape::encode_double_quoted_attribute(&spec.to_string())
        ))
        .unwrap_or_default();
    let link = c["card_id"]
        .as_str()
        .filter(|id| super::reports::card_id(id))
        .map(|id| {
            format!(r##"<a class="report-link" href="#/reports/{id}">View decision report →</a>"##)
        })
        .unwrap_or_default();
    format!(
        r#"<article class="finding" data-key="{key}">
        <div class="line"><b>{title}</b><span class="tag {cls}">{}</span><span class="score">{score}</span></div>
        <small class="origin">{mandate}{} · {} · {time}</small>
        <div class="finding-body"><div><h3>Why this result?</h3><p>{reason}</p></div>{chart}</div>
        {comparisons}{test}{link}<details class="evidence"><summary>Evidence and checks</summary>
            <dl>{evidence}</dl>
            <details class="raw"><summary>Raw data (JSON)</summary><pre>{}</pre></details>
        </details>
    </article>"#,
        field(&c["verdict"]),
        esc(provider),
        esc(mode),
        esc(&format!("{raw:#}"))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_uses_the_matching_size_and_original_route() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let raw = serde_json::from_str(include_str!("../../config/replay/quotes.jsonl"))?;
        let calc = crate::research::snapshot(&raw, 0.07, None)?;
        let b = json!({"snapshot_id":"example","source_mode":"archive","block":calc["block"],"deterministic_calc":calc});
        fs::write(dir.path().join("example.json"), b.to_string())?;
        let mut c = json!({"snapshot_id":"example","block":calc["block"],"verdict":"REVIEW",
            "alpha_metrics":{"gross_edge_bps":7.17,"modeled_cost_bps":1.17,"expected_edge_bps":6.01},
            "authoritative_numbers":{"route":calc["route"],"matched_size_weth":0.07,"net_usdc":0.058577}});
        let html = render(&c, dir.path(), &Default::default());
        for fact in [
            "PancakeSwap (P1) → Uniswap (U5)",
            "Archive replay",
            "97.529156 USDC",
            "+0.058577 USDC",
            "−1.17 bp",
            "+6.01 bp",
            "Raw data (JSON)",
        ] {
            assert!(html.contains(fact), "{fact}");
        }
        assert!(!html.contains("975.878751"));
        c["authoritative_numbers"]["route"]["buy_pool"] = json!("P5");
        assert!(!render(&c, dir.path(), &Default::default()).contains("97.529156"));
        c["block"] = json!(42);
        assert!(snapshot(dir.path(), &c).is_none());
        c["snapshot_id"] = json!("../example");
        assert!(snapshot(dir.path(), &c).is_none());
        Ok(())
    }

    #[test]
    fn historical_tests_use_the_recorded_size_and_exclude_the_finding() {
        let mut c = json!({"asset_class":"crypto","observed_utc":"2026-12-01T00:00:00Z",
            "authoritative_numbers":{"mode":"base-dex","matched_size_weth":0.70,
                "route":{"buy_pool":"U5","sell_pool":"P1"}}});
        let spec = historical_test(&c).unwrap();
        assert_eq!(spec["idea"]["size_weth"], 0.70);
        assert_eq!(spec["idea"]["horizon_seconds"], 60);
        assert_eq!(spec["idea"]["min_net_bps"], 0);
        assert_eq!(spec["end"], 1796083200);
        assert_eq!(spec["from"], 1793491200);
        let html = render(&c, Path::new("missing"), &Default::default());
        assert!(html.contains("Test this finding against historical data"));
        let idea = json!({"name":"A \"quoted\" gap","size_weth":0.70,"min_net_bps":5,"horizon_seconds":120});
        c["validation"] = json!({"case":{"idea":idea},"from":100,"end":300,"id":"original"});
        assert_eq!(
            historical_test(&c),
            Some(json!({"idea":idea,"from":100,"end":300,"id":"original"}))
        );
        assert!(render(&c, Path::new("missing"), &Default::default()).contains("&quot;"));
        c["authoritative_numbers"]["matched_size_weth"] = json!(0.5);
        assert!(historical_test(&c).is_none());
        c["authoritative_numbers"]["matched_size_weth"] = json!(0.07);
        c["authoritative_numbers"]["route"]["sell_pool"] = json!("U1");
        assert!(historical_test(&c).is_none());
    }

    #[test]
    fn stock_explains_model_and_distinguishes_rejection_from_edge() {
        let c = json!({"verdict":"REJECT","source_mode":"live-openshell-a",
            "alpha_metrics":{"instrument":"Example <img>","direction":"MEAN_REVERSION_LONG",
                "ranked_universe":[{"venue":"equities-public","symbol":"ABC","price":20,"change_pct":-2.0}],
                "gross_edge_bps":30,"modeled_cost_bps":10,"expected_edge_bps":20},
            "analyst_summary":"<script>untrusted</script>", "validator_flags":["<bad>"],
            "rejected_by_validator":true});
        let html = render(&c, Path::new("missing"), &Default::default());
        for fact in [
            "Yahoo Finance",
            "−2.000%",
            "move reverses",
            "Validation failed",
            "+20.00 bp",
            "&lt;bad&gt;",
        ] {
            assert!(html.contains(fact), "{fact}");
        }
        assert!(!html.contains("<script>") && !html.contains("<img>"));
        assert!(!html.contains("<details open"));
        assert!(!html.contains("data-test-spec"));
    }

    #[test]
    fn missing_numbers_are_not_plotted_as_zero() {
        let c = json!({"analyst_summary":"Historical note","verdict":"EXPIRED"});
        let html = render(&c, Path::new("missing"), &Default::default());
        assert!(html.contains("Historical note"));
        assert!(html.contains("Source unavailable"));
        assert!(html.contains("Cost breakdown unavailable"));
        assert!(!html.contains("edge-bar"));
        let a = json!({"gross_edge_bps":0,"modeled_cost_bps":0,"expected_edge_bps":0});
        let bars = chart(&a).unwrap();
        assert_eq!(bars.matches("width:0.000%").count(), 3);
    }
}
