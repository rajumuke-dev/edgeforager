// Price notifications are observations, never scoring inputs or trading cards.
use super::*;
mod context;
use crate::{
    control,
    mandates::{self, Mandate},
    now, read_json, save_json, state,
};
use std::collections::BTreeMap;

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Baseline {
    revision: String,
    epoch: i64,
    prices: BTreeMap<String, (i64, i64)>,
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 180
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}
fn label(s: &str) -> String {
    // Limit public labels to plain text without link syntax, handles or line breaks.
    let chars = s.chars().take(160).collect::<Vec<_>>();
    let text = chars
        .iter()
        .copied()
        .enumerate()
        .map(|(i, c)| {
            let numeric_separator = matches!(c, '.' | ':')
                && i > 0
                && chars[i - 1].is_ascii_digit()
                && chars.get(i + 1).is_some_and(char::is_ascii_digit);
            if numeric_separator || c.is_alphanumeric() || " ?!%,$'’()·+-".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect::<String>();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn time(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .unwrap()
        .format("%d %b %H:%M")
        .to_string()
}
fn cents(p: i64) -> String {
    let s = format!("{:.4}", p as f64 / 10000.);
    format!("{}¢", s.trim_end_matches('0').trim_end_matches('.'))
}
fn compare(base: &mut Baseline, prices: &Value, clock: i64, interval: i64) -> Result<Value> {
    // YES prices use millionths of one dollar. Include 10¢, exclude 90¢.
    const ALERT_BAND: std::ops::Range<i64> = 100_000..900_000;
    let mut moves = vec![];
    let mut counts = [0usize; 2];
    let mut compared = 0;
    let max_gap = interval * 2 + 300;
    base.prices
        .retain(|_, (_, t)| *t >= clock - max_gap && *t <= clock);
    for (key, v) in prices.as_object().context("Missing prices")? {
        let Some((venue, id)) = key.split_once(':') else {
            continue;
        };
        let Some(p) = v[0].as_i64().filter(|p| (1..=1_000_000).contains(p)) else {
            continue;
        };
        let Some(t) = v[1]
            .as_i64()
            .filter(|t| (clock - 1200..=clock + 5).contains(t))
        else {
            continue;
        };
        let slug = strval(&v[3]);
        if !identifier(id) {
            continue;
        }
        let (i, name, url) = match venue {
            "P" if id.bytes().all(|c| c.is_ascii_digit()) => {
                (0, "Polymarket", "https://polymarket.com/event/")
            }
            "K" => (1, "Kalshi", "https://kalshi.com/markets/"),
            _ => continue,
        };
        counts[i] += 1;
        let old = base.prices.get(key).copied();
        if old.is_some_and(|(_, prev)| prev >= t) {
            continue;
        }
        // Record every reading before filtering. A return to the band must
        // never be compared with a price from before the excursion.
        base.prices.insert(key.clone(), (p, t));
        let Some((before, prev)) = old else { continue };
        if !ALERT_BAND.contains(&before) || !ALERT_BAND.contains(&p) || t - prev > max_gap {
            continue;
        }
        compared += 1;
        let delta = p - before;
        if 100 * delta.abs() <= 15 * before {
            continue;
        }
        let pct = delta as f64 * 100. / before as f64;
        let link = if identifier(slug) && slug != "." && slug != ".." {
            format!("\n{url}{}", slug.to_ascii_lowercase())
        } else {
            String::new()
        };
        let line = format!(
            "{name} · {id} · {:+.2}%\n{}\nYES {} → {} · {} → {} UTC{link}",
            pct,
            label(strval(&v[2])),
            cents(before),
            cents(p),
            time(prev),
            time(t)
        );
        moves.push(json!({"contract":key,"before":before,"after":p,"previous_ts":prev,"observed_ts":t,"pct":pct,"line":line}));
    }
    moves.sort_by(|a, b| {
        number(&b["pct"])
            .unwrap()
            .abs()
            .total_cmp(&number(&a["pct"]).unwrap().abs())
    });
    Ok(
        json!({"polymarket":counts[0],"kalshi":counts[1],"compared":compared,"triggered":moves.len(),"moves":moves}),
    )
}
// Units are millionths on both axes. Size is shares, not dollar notional.
const SCALE: u128 = 1_000_000;
const FLOOR: u128 = 100 * SCALE * SCALE;
const BOOK_MAX_AGE: i64 = 120;

fn book_key(contract: &str, quote: &Value) -> Option<String> {
    let key = if contract.starts_with("P:") {
        format!("P:{}", quote[4].as_str()?)
    } else if contract.starts_with("K:") {
        contract.to_owned()
    } else {
        return None;
    };
    crate::feed::liquidity::valid(&key).then_some(key)
}

fn eligible(book: &Value, clock: i64) -> Option<bool> {
    let ts = book["ts"].as_i64()?;
    if !(clock - BOOK_MAX_AGE..=clock + 5).contains(&ts) {
        return None;
    }
    let min = book["min_size"].as_u64()?;
    if book.get("ask")?.is_null() {
        return Some(false);
    }
    let price = book["ask"][0].as_u64()?;
    let size = book["ask"][1].as_u64()?;
    if !(1..1_000_000).contains(&price) || size == 0 {
        return None;
    }
    Some(size >= min && u128::from(price) * u128::from(size) >= FLOOR)
}

fn both_sides(book: &Value, clock: i64) -> Option<bool> {
    let yes = eligible(&book["yes"], clock)?;
    let no = eligible(&book["no"], clock)?;
    if !yes || !no {
        return Some(false);
    }
    let sum = book["yes"]["ask"][0].as_u64()? + book["no"]["ask"][0].as_u64()?;
    (sum >= 1_000_000).then_some(true)
}

fn offer(label: &str, side: &Value) -> String {
    let price = side["ask"][0].as_u64().unwrap();
    let size = side["ask"][1].as_u64().unwrap();
    let available = u128::from(price) * u128::from(size) * 100 / (SCALE * SCALE);
    format!(
        "{label} {} (${}.{:02})",
        cents(price as i64),
        available / 100,
        available % 100
    )
}

fn screen_depth(
    stats: &mut Value,
    prices: &Value,
    load: impl FnOnce(&[String]) -> Result<Value>,
) -> Value {
    let mut candidates = stats["moves"].take();
    let keys = rows(&candidates)
        .iter()
        .filter_map(|item| {
            let id = strval(&item["contract"]);
            book_key(id, &prices[id])
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let depth = if keys.is_empty() {
        Value::Null
    } else {
        load(&keys).unwrap_or_else(|err| {
            eprintln!("Event depth unavailable: {err}");
            Value::Null
        })
    };
    let mut thin = 0;
    let mut unknown = 0;
    let clock = now();
    let mut passed = vec![];
    for item in candidates.as_array_mut().into_iter().flatten() {
        let id = strval(&item["contract"]);
        let book = book_key(id, &prices[id])
            .map(|key| &depth["books"][key])
            .unwrap_or(&Value::Null);
        match both_sides(book, clock) {
            Some(true) => {
                item["line"] = json!(format!(
                    "{}\nBest asks · {} · {} before fees",
                    strval(&item["line"]),
                    offer("YES", &book["yes"]),
                    offer("NO", &book["no"])
                ));
                item["depth"] = book.clone();
                passed.push(item.take());
            }
            Some(false) => thin += 1,
            None => unknown += 1,
        }
    }
    stats["price_moves"] = stats["triggered"].take();
    stats["thin"] = json!(thin);
    stats["depth_unavailable"] = json!(unknown);
    stats["triggered"] = json!(passed.len());
    if !depth.is_null() {
        stats["depth_receipt"] = depth["request_capture"].clone();
    }
    Value::Array(passed)
}

#[test]
fn best_offer_floor_is_inclusive_and_requires_fresh_evidence() {
    let book = |size: u64| json!({"ts":2000,"min_size":0,"ask":[400000,size]});
    assert_eq!(eligible(&book(250_000_000), 2000), Some(true));
    assert_eq!(eligible(&book(249_999_999), 2000), Some(false));
    assert_eq!(eligible(&book(100_000_000), 2000), Some(false));
    assert_eq!(eligible(&book(250_000_000), 2121), None);
    assert_eq!(
        eligible(&json!({"ts":2000,"min_size":0,"ask":null}), 2000),
        Some(false)
    );
    assert_eq!(eligible(&Value::Null, 2000), None);
    let side = |size: u64| json!({"ts":2000,"min_size":0,"ask":[500000,size]});
    let pair = |a, b| json!({"yes":side(a),"no":side(b)});
    assert_eq!(both_sides(&pair(200000000, 200000000), 2000), Some(true));
    assert_eq!(both_sides(&pair(199999999, 400000000), 2000), Some(false));
    assert_eq!(both_sides(&pair(400000000, 199999999), 2000), Some(false));
    assert_eq!(both_sides(&json!({"yes":side(400000000)}), 2000), None);
    assert_eq!(
        both_sides(&json!({"yes":book(300000000),"no":book(300000000)}), 2000),
        None
    );
}

fn batches(moves: &[Value]) -> Vec<String> {
    let mut out = vec![];
    for item in moves {
        let line = strval(&item["line"]);
        if out
            .last()
            .is_none_or(|s: &String| s.len() + line.len() + 2 > 3600)
        {
            out.push("EdgeForager · Price moves over 15%\nBoth YES prices from 10¢ to under 90¢ · Cause unverified".to_owned());
        }
        let message = out.last_mut().unwrap();
        message.push_str("\n\n");
        message.push_str(line);
    }
    out
}
fn current(m: &Mandate) -> Result<bool> {
    Ok(!crate::stopping()
        && control::enabled()?
        && mandates::current(&m.id, &m.revision())?.is_some())
}
pub(crate) fn check(m: &Mandate, b: &Value) -> Result<Value> {
    ensure!(
        b["source_mode"] == LIVE && b["asset_class"] == "prediction-markets",
        "Expected live event prices"
    );
    let clock = now();
    let root = state().join("event-moves").join(crate::digest(&m.id));
    let path = root.join("baseline.json");
    let mut base: Baseline = if path.try_exists()? {
        serde_json::from_value(read_json(&path)?)?
    } else {
        Baseline::default()
    };
    let epoch = control::epoch();
    if base.revision != m.revision() || base.epoch != epoch {
        base = Baseline {
            revision: m.revision(),
            epoch,
            ..Default::default()
        }
    }
    let mut stats = compare(&mut base, &b["prices"], clock, m.settings.interval as i64)?;
    if !current(m)? || epoch != control::epoch() {
        return Ok(json!({"paused":true}));
    }
    let mut moves = screen_depth(&mut stats, &b["prices"], crate::collection::event_depth);
    let clock = now();
    let partial = !rows(&b["feed_errors"]).is_empty()
        || stats["kalshi"] == 0
        || stats["polymarket"] == 0
        || (stats["price_moves"] != 0 && stats["depth_unavailable"] == stats["price_moves"]);
    if !current(m)? || epoch != control::epoch() {
        return Ok(json!({"paused":true}));
    }
    let mut receipts = vec![];
    let mut failed = false;
    let mut sent = 0;
    if !rows(&moves).is_empty() {
        let transition = crate::digest(moves.to_string());
        context::append(&mut moves, b);
        let file = root.join(format!("{}.json", strval(&b["snapshot_id"])));
        let mut record =
            json!({"snapshot_id":b["snapshot_id"],"moves":moves,"revision":base.revision});
        save_json(&file, &record)?;
        let messages = batches(rows(&moves));
        let n = notifications(&crate::profile()?["notifications"])?;
        let db = state().join("alerts.sqlite3");
        for (i, message) in messages.iter().enumerate() {
            if !current(m)?
                || epoch != control::epoch()
                || notifications(&crate::profile()?["notifications"])? != n
            {
                failed = true;
                break;
            }
            let private = n["scheduled_only"] == true;
            let quote_end = rows(&moves)
                .iter()
                .filter_map(|v| v["observed_ts"].as_i64())
                .min()
                .unwrap()
                + n["max_age_seconds"].as_i64().unwrap_or(0);
            let end = rows(&moves)
                .iter()
                .flat_map(|v| ["yes", "no"].map(|side| v["depth"][side]["ts"].as_i64().unwrap()))
                .min()
                .unwrap()
                .saturating_add(BOOK_MAX_AGE)
                .min(quote_end);
            let status = if n["mode"] == "local" || n["delivery"] == "muted" {
                "local"
            } else if !telegram::authorized(&n) {
                "unauthorized"
            } else if n["delivery"] == "daily" {
                // A digest counts distinct venue contracts across all batches and scans.
                let contracts = rows(&moves).iter().map(|item| strval(&item["contract"]));
                alerts::enqueue(&db, &n, contracts, clock)?
            } else {
                let text = if private {
                    "EdgeForager · Private reminder\nCheck prediction market movements on your dashboard."
                } else {
                    message.as_str()
                };
                // Individual scan transitions are distinct, including immediate reversals.
                let topic = format!("event-moves/{transition}/{i}");
                alerts::dispatch(&db, &n, &topic, clock, false, Some(end), || {
                    alerts::send_before(&n, text, Some(end))
                })?
            };
            if status == "sent" {
                sent += 1
            }
            if !matches!(status, "sent" | "local" | "digest-queued" | "duplicate") {
                failed = true
            }
            receipts.push(status);
            record["receipts"] = json!(receipts);
            save_json(&file, &record)?;
            if private || n["delivery"] == "daily" {
                break;
            }
        }
    }
    save_json(path, &serde_json::to_value(base)?)?;
    stats.as_object_mut().unwrap().remove("moves");
    stats["sent"] = json!(sent);
    stats["delivery"] = json!(receipts);
    let mut row = json!({"event_moves":stats,"verdict":"PRICE_CHECK"});
    if partial {
        row["status"] = json!("Missing prices");
    }
    if failed {
        row["error"] = json!("Price alert delivery failed");
    }
    Ok(row)
}
#[test]
fn boundaries_direction_reversals_and_baselines() -> Result<()> {
    let mut base = Baseline::default();
    let mut run = |t: i64, p: i64| {
        compare(
            &mut base,
            &json!({"K:X":[p,t,"ABC","series"],"P:1":[0,t,"abc","slug"]}),
            t,
            1200,
        )
    };
    assert_eq!(run(1000, 400000)?["triggered"], 0);
    assert_eq!(run(2200, 460000)?["triggered"], 0);
    assert_eq!(run(3400, 391000)?["triggered"], 0);
    assert_eq!(run(4600, 470000)?["triggered"], 1);
    assert_eq!(run(4600, 470000)?["triggered"], 0);
    assert_eq!(run(5800, 399499)?["triggered"], 1);
    assert_eq!(run(7000, 399499)?["triggered"], 0);
    assert_eq!(run(13000, 700000)?["triggered"], 0);
    Ok(())
}
#[test]
fn both_prices_must_be_in_band_on_each_venue() -> Result<()> {
    for key in ["P:12", "K:ABC"] {
        let mut base = Baseline::default();
        for (i, (price, compared, triggered)) in [
            (100_000, 0, 0),
            (115_000, 1, 0), // exactly +15%
            (130_000, 1, 0),
            (100_000, 1, 1), // 10% can be either endpoint
            (200_000, 1, 1),
            (99_999, 0, 0),
            (700_000, 0, 0), // no comparison across an excluded price
            (899_999, 1, 1),
            (700_000, 1, 1),
            (900_000, 0, 0),
            (700_000, 0, 0),
            (990_000, 0, 0),
            (10_000, 0, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let t = 1200 * (i as i64 + 1);
            let result = compare(&mut base, &json!({(key):[price,t,"",""]}), t, 1200)?;
            assert_eq!(result["compared"], compared, "{key} {price}");
            assert_eq!(result["triggered"], triggered, "{key} {price}");
        }
    }
    Ok(())
}
#[test]
fn independent_venues_and_safe_links() -> Result<()> {
    assert_eq!(
        label("Below $3.30? example.org"),
        "Below $3.30? example org"
    );
    let mut b = Baseline::default();
    compare(
        &mut b,
        &json!({"K:1":[400000,100,"",""],"P:1":[800000,100,"",""]}),
        100,
        1200,
    )?;
    let r = compare(
        &mut b,
        &json!({"K:1":[470000,1300,"Test\n@user","bad/url"],"P:1":[600000,1300,"Test","test"]}),
        1300,
        1200,
    )?;
    assert_eq!(r["triggered"], 2);
    assert_eq!(r["moves"][0]["pct"], -25.0);
    assert_eq!(r["moves"][1]["pct"], 17.5);
    let text = batches(rows(&r["moves"])).join("");
    assert!(text.contains("40¢ → 47¢") && !text.contains("bad/url") && !text.contains('@'));
    Ok(())
}
