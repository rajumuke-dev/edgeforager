//! Shared, venue-specific price comparison and depth checks for both dashboards.
pub(crate) mod context;
use crate::{now, number, rows, strval};
use anyhow::{Context, Result};
use chrono::DateTime;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(serde::Serialize, serde::Deserialize, Default)]
pub(crate) struct Baseline {
    pub(crate) revision: String,
    pub(crate) epoch: i64,
    pub(crate) prices: BTreeMap<String, (i64, i64)>,
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 180
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}
pub(crate) fn label(s: &str) -> String {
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
pub(crate) fn compare(
    base: &mut Baseline,
    prices: &Value,
    clock: i64,
    interval: i64,
) -> Result<Value> {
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
pub(crate) const BOOK_MAX_AGE: i64 = 120;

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

pub(crate) fn screen_depth(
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
fn compare_scales_to_thousands_of_contracts_and_sorts_by_magnitude() -> Result<()> {
    let mut base = Baseline::default();
    let mut first_batch = serde_json::Map::new();
    let mut second_batch = serde_json::Map::new();
    let t0 = 1_800_000_000_i64;
    let t1 = t0 + 600;
    for i in 0..1000_i64 {
        let p_key = format!("P:{}", 10_000 + i);
        let k_key = format!("K:CONT-{i}");
        first_batch.insert(
            p_key.clone(),
            json!([
                400_000,
                t0,
                format!("Poly contract {i}"),
                format!("poly-{i}")
            ]),
        );
        first_batch.insert(
            k_key.clone(),
            json!([
                500_000,
                t0,
                format!("Kalshi contract {i}"),
                format!("kalshi-{i}")
            ]),
        );
        // Trigger a move on every 10th contract with varying magnitudes.
        let p_next = if i % 10 == 0 {
            470_000 + (i % 200) * 1000
        } else {
            405_000
        };
        let k_next = if i % 20 == 0 { 400_000 } else { 505_000 };
        second_batch.insert(
            p_key,
            json!([
                p_next,
                t1,
                format!("Poly contract {i}"),
                format!("poly-{i}")
            ]),
        );
        second_batch.insert(
            k_key,
            json!([
                k_next,
                t1,
                format!("Kalshi contract {i}"),
                format!("kalshi-{i}")
            ]),
        );
    }
    let seed = compare(&mut base, &Value::Object(first_batch), t0, 600)?;
    assert_eq!(seed["polymarket"], 1000);
    assert_eq!(seed["kalshi"], 1000);
    assert_eq!(seed["triggered"], 0);

    let started = std::time::Instant::now();
    let result = compare(&mut base, &Value::Object(second_batch), t1, 600)?;
    let elapsed = started.elapsed();

    assert_eq!(result["compared"], 2000);
    assert_eq!(result["triggered"], 150);
    let moves = result["moves"].as_array().unwrap();
    assert_eq!(moves.len(), 150);
    // Verify descending absolute percentage move ordering.
    for pair in moves.windows(2) {
        let a = number(&pair[0]["pct"]).unwrap().abs();
        let b = number(&pair[1]["pct"]).unwrap().abs();
        assert!(a >= b, "moves not sorted by |pct|: {a} < {b}");
    }
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "comparing 2000 contracts took {elapsed:?}"
    );
    Ok(())
}
