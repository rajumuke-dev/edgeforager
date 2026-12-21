//! Display-only comparisons of recorded quotes. No new feed requests or scoring.
use super::{V, filters, findings};
use chrono::{DateTime, Utc};
use std::path::Path;

fn captured(b: &V) -> Option<DateTime<Utc>> {
    b["first_seen_utc"].as_str()?.parse().ok()
}

fn prices(b: &V) -> impl Iterator<Item = &V> {
    b["instruments"].as_array().into_iter().flatten()
}

// Use the two sides of the actual order book, never the metadata price or a trade.
fn midpoint(b: &V, market: &V) -> Option<(f64, DateTime<Utc>)> {
    if market["outcome_name"] != "Yes" || !market["outcome_id"].is_string() {
        return None;
    }
    let id = market["market_id"].as_str()?;
    let d = &b["supplement"][format!("book_{id}_0")]["data"];
    let at = DateTime::from_timestamp_millis(d["observed_ms"].as_i64()?)?;
    let age = captured(b)?.signed_duration_since(at).num_milliseconds();
    let bid = d["bids"][0][0].as_f64()?;
    let ask = d["asks"][0][0].as_f64()?;
    if d["outcome_id"] != market["outcome_id"]
        || d["two_sided"] != true
        || !(0..=3_600_000).contains(&age)
        || !(0. < bid && bid <= ask && ask < 1.)
    {
        return None;
    }
    Some(((bid + ask) * 50., at))
}

fn books(current: &V, prior: &V) -> Vec<String> {
    prices(current)
        .filter(|r| r["asset_class"] == "prediction-markets")
        .filter_map(|r| {
            let (mid, time) = midpoint(current, r)?;
            if !(2.0..=98.0).contains(&mid) {
                return None;
            }
            let before = prices(prior)
                .find(|old| {
                    [
                        "event_id",
                        "market_id",
                        "condition_id",
                        "outcome_id",
                        "rules_sha256",
                    ]
                    .iter()
                    .all(|k| r[*k].as_str().is_some_and(|s| !s.is_empty()) && r[*k] == old[*k])
                })
                .and_then(|old| midpoint(prior, old))
                .filter(|(_, t)| *t < time);
            let change = match before {
                Some((old, t)) => {
                    format!("{:+.2} pp since {}", mid - old, t.format("%d %b %H:%M UTC"))
                }
                None => "no comparable earlier book".into(),
            };
            let label = r["name"].as_str()?.chars().take(150).collect::<String>();
            Some(format!(
                "{label} Yes midpoint {mid:.2}% at {} UTC ({change}).",
                time.format("%d %b %H:%M")
            ))
        })
        .take(4)
        .collect()
}

pub(super) fn lines(card: &V, b: &V, dir: &Path, history: &filters::History) -> Vec<String> {
    let mut lines = Vec::new();
    let tech = &b["supplement"]["tech-index"]["data"];
    let mut benchmark = false;
    let moves: Vec<_> = prices(b)
        .filter(|r| matches!(r["asset_class"].as_str(), Some("stocks" | "commodities")))
        .filter_map(|r| {
            let ticker = r["symbol"].as_str()?;
            let change = r["change_pct"].as_f64()?;
            let mut s = format!("{ticker} {change:+.3}%");
            if let Some(t) = r["observed_ts"]
                .as_i64()
                .and_then(|t| DateTime::from_timestamp(t, 0))
            {
                s.push_str(&format!(" at {} UTC", t.format("%d %b %H:%M")));
            }
            if ticker != "QQQ"
                && let Some(diff) = crate::research::relative_move(r, tech)
            {
                benchmark = true;
                s.push_str(&format!(" ({diff:+.3} pp vs QQQ)"));
            }
            Some(s)
        })
        .take(8)
        .collect();
    if moves.is_empty() {
        return lines;
    }
    lines.push(format!("From reference close · {}", moves.join(" · ")));
    if benchmark && let Some(v) = tech["change_pct"].as_f64() {
        lines.push(format!(
            "QQQ {v:+.3}% from reference close. Differences are in percentage points."
        ));
    }
    if prices(b).any(|r| r["asset_class"] == "prediction-markets") {
        let prior = dir
            .parent()
            .and_then(|root| history.previous(root, card))
            .and_then(|old| findings::snapshot(dir, &old))
            .filter(|prev| captured(prev).zip(captured(b)).is_some_and(|(x, y)| x < y))
            .unwrap_or_default();
        let events = books(b, &prior);
        if !events.is_empty() {
            lines.extend(events);
        } else {
            lines.push("No comparable two-sided Yes book in the 2%–98% range.".into());
        }
    }
    if let (Some(value), Some(at)) = (
        b["supplement"]["dollar"]["data"]["price"].as_f64(),
        b["supplement"]["dollar"]["data"]["observed_ts"]
            .as_i64()
            .and_then(|t| DateTime::from_timestamp(t, 0)),
    ) {
        lines.push(format!(
            "Dollar index {value:.3} at {} UTC.",
            at.format("%d %b %H:%M")
        ));
    }
    for (key, label) in [("nominal_yield", "Nominal"), ("real_yield", "Real")] {
        let last = &b["supplement"][key]["data"]["ten_year_percent"][0];
        if let (Some(date), Some(v)) = (last[0].as_str(), last[1].as_f64()) {
            lines.push(format!("{label} 10Y Treasury {v:.2}% on {date}."));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(time: &str, bid: f64) -> V {
        let t = time.parse::<DateTime<Utc>>().unwrap().timestamp_millis();
        json!({"first_seen_utc":time,
            "instruments":[{"asset_class":"commodities","symbol":"CL=F","change_pct":0.75},
                {"asset_class":"prediction-markets","market_id":"1","event_id":"2","condition_id":"abc",
                "outcome_id":"token","rules_sha256":"rule","outcome_name":"Yes","name":"<img>","price":0.98}],
            "supplement":{"book_1_0":{"data":{"outcome_id":"token","observed_ms":t-1000,"two_sided":true,
                "bids":[[bid,20]],"asks":[[bid+0.02,30]]}}}})
    }
    #[test]
    fn book_changes_require_matching_terms_and_time_order() {
        let mut a = sample("2026-12-05T12:01:00Z", 0.25);
        let mut b = sample("2026-12-05T12:21:00Z", 0.26);
        assert!(books(&b, &a)[0].contains("27.00%"));
        assert!(books(&b, &a)[0].contains("+1.00 pp"));
        assert!(books(&a, &b)[0].contains("no comparable"));
        for key in [
            "event_id",
            "market_id",
            "condition_id",
            "outcome_id",
            "rules_sha256",
        ] {
            let mut other = a.clone();
            other["instruments"][1][key] = json!("changed");
            assert!(books(&b, &other)[0].contains("no comparable"));
        }
        a["supplement"]["book_1_0"]["data"]["observed_ms"] = json!(0);
        assert!(books(&b, &a)[0].contains("no comparable"));
        b["supplement"]["book_1_0"]["data"]["two_sided"] = json!(false);
        assert!(books(&b, &a).is_empty());
    }
    #[test]
    fn prior_card_must_be_known_at_capture_and_in_scope() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut card = json!({"mandate_id":"same","mandate_revision":"v1","strategy_id":"watch",
            "first_seen_utc":"2026-12-05T12:21:00Z","source_mode":"live-openshell-a",
            "snapshot_id":"latest","block":12,"asset_class":"all"});
        for (id, field, value, time) in [
            ("card-good", "mandate_id", "same", "12:05"),
            ("card-different", "mandate_id", "other", "12:10"),
            ("card-old", "mandate_revision", "v0", "12:11"),
            ("card-exp", "strategy_id", "other", "12:12"),
            ("card-future", "mandate_id", "same", "12:22"),
        ] {
            let mut c = card.clone();
            c["card_id"] = json!(id);
            c["snapshot_id"] = json!(id);
            c[field] = json!(value);
            c["created_utc"] = json!(format!("2026-12-05T{time}:00Z"));
            crate::save_json(root.join(format!("cards/{id}.json")), &c)?;
        }
        let history = filters::History::default();
        assert_eq!(
            history.previous(root, &card).unwrap()["card_id"],
            "card-good"
        );
        card["source_mode"] = json!("archive");
        assert!(history.previous(root, &card).is_none());
        let mut b = sample("2026-12-05T12:21:00Z", 0.25);
        b["block"] = json!(12);
        b["source_mode"] = json!("archive");
        b["snapshot_id"] = json!("latest");
        crate::save_json(root.join("staged/latest.json"), &b)?;
        let html = findings::render(&card, &root.join("staged"), &history);
        assert!(html.contains("&lt;img&gt;") && !html.contains("<img>"));
        Ok(())
    }
    #[test]
    fn both_stock_returns_and_dated_yields_are_visible() {
        let b = json!({"instruments":[
            {"asset_class":"stocks","symbol":"AAA","currency":"USD","observed_ts":100,"change_pct":2.0},
            {"asset_class":"stocks","symbol":"BBB","currency":"USD","observed_ts":105,"change_pct":-0.2}],
            "supplement":{"tech-index":{"data":{"symbol":"QQQ","currency":"USD","observed_ts":105,"change_pct":0.25}},
                "nominal_yield":{"data":{"ten_year_percent":[["2026-12-01",4.2]]}}}});
        let view = lines(&V::Null, &b, Path::new("missing"), &Default::default()).join(" ");
        for part in [
            "AAA +2.000%",
            "+1.750 pp",
            "BBB -0.200%",
            "-0.450 pp",
            "4.20% on 2026-12-01",
        ] {
            assert!(view.contains(part), "{part}");
        }
    }
}
