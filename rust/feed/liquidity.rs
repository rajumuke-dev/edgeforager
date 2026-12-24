// Public, read-only top of book. No portfolio limits or private text.
use super::*;

pub(crate) fn valid(key: &str) -> bool {
    match key.split_once(':') {
        Some(("P", pair)) => pair.split_once(':').is_some_and(|(yes, no)| {
            yes != no
                && [yes, no].iter().all(|token| {
                    !token.is_empty()
                        && token.len() <= 80
                        && token.bytes().all(|b| b.is_ascii_digit())
                })
        }),
        Some(("K", ticker)) => {
            !ticker.is_empty()
                && ticker.len() <= 140
                && ticker.as_bytes()[0].is_ascii_alphanumeric()
                && ticker
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        }
        _ => false,
    }
}

// Parse decimal strings without rounding an undersized order up to the floor.
fn micros(v: &V) -> Result<u64> {
    let s = v.as_str().context("Missing decimal")?;
    let (whole, part) = s.split_once('.').unwrap_or((s, ""));
    let part = part.trim_end_matches('0');
    ensure!(
        !whole.is_empty()
            && part.len() <= 6
            && whole
                .bytes()
                .chain(part.bytes())
                .all(|b| b.is_ascii_digit()),
        "Invalid book number"
    );
    let units = format!("{whole}{part:0<6}").parse::<u64>()?;
    ensure!(units > 0, "Zero level");
    Ok(units)
}

fn quote(side: &str, book: &V, received: i64) -> Result<V> {
    let (levels, observed, min_size) = if let Some(token) = side.strip_prefix("P:") {
        ensure!(book["asset_id"] == token, "Wrong order book");
        let ts = digits(&book["timestamp"], 16)
            .context("Missing book time")?
            .parse::<i64>()?
            / 1000;
        ensure!((received - 120..=received + 5).contains(&ts), "Stale book");
        (&book["asks"], ts, micros(&book["min_order_size"])?)
    } else {
        // Each side is offered at one minus the opposite bid, with the same quantity.
        (
            &book["orderbook_fp"][if side == "YES" {
                "no_dollars"
            } else {
                "yes_dollars"
            }],
            received,
            0,
        )
    };
    let mut best = None;
    for row in levels.as_array().context("Missing offer side")? {
        let (price, size) = if side.starts_with("P:") {
            (micros(&row["price"])?, micros(&row["size"])?)
        } else {
            (
                1_000_000u64
                    .checked_sub(micros(&row[0])?)
                    .context("Invalid complementary bid")?,
                micros(&row[1])?,
            )
        };
        ensure!((1..1_000_000).contains(&price), "Invalid offer");
        if best.is_none_or(|(p, _)| price < p) {
            best = Some((price, size))
        }
    }
    Ok(json!({"ask":best,"ts":observed,"min_size":min_size}))
}

fn get_pair(config: &EventClient<'_>, key: &str, writes: &mut Vec<Vec<u8>>) -> Result<V> {
    let (yes, no) = if let Some(pair) = key.strip_prefix("P:") {
        let (y, n) = pair.split_once(':').context("Missing outcome token")?;
        let mut load = |id: &str| {
            movers::fetch(
                config,
                "clob.polymarket.com",
                &format!("/book?token_id={id}"),
                writes,
            )
        };
        let y_book = load(y)?;
        let n_book = load(n)?;
        ensure!(
            y_book["market"].is_string() && y_book["market"] == n_book["market"],
            "Unrelated books"
        );
        (
            quote(&format!("P:{y}"), &y_book, now())?,
            quote(&format!("P:{n}"), &n_book, now())?,
        )
    } else {
        let book = movers::fetch(
            config,
            "external-api.kalshi.com",
            &format!("/trade-api/v2/markets/{}/orderbook?depth=1", &key[2..]),
            writes,
        )?;
        let t = now();
        (quote("YES", &book, t)?, quote("NO", &book, t)?)
    };
    Ok(json!({"yes":yes,"no":no}))
}

pub(super) fn worker(config: &EventClient<'_>, keys: &[String], id: &str) -> Result<V> {
    ensure!(
        !keys.is_empty() && keys.len() <= 512 && keys.iter().all(|k| valid(k)),
        "Invalid book list"
    );
    let start = now();
    let results = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()?
        .install(|| {
            keys.par_iter()
                .map(|key| {
                    let mut writes = vec![];
                    let result = if now() - start < 85 {
                        get_pair(config, key, &mut writes)
                    } else {
                        Err(anyhow::anyhow!("Book collection deadline"))
                    };
                    (key, writes, result)
                })
                .collect::<Vec<_>>()
        });
    let mut books = json!({});
    let mut writes = vec![];
    for (key, buf, result) in results {
        writes.extend(buf);
        match result {
            Ok(v) => books[key] = v,
            Err(e) => eprintln!("Public book unavailable: {e}"),
        }
    }
    let sent = writes.concat();
    Ok(
        json!({"books":books,"collected_ts":now(),"request_capture":{"source":"rustls.write_all","capture_id":id,"captured_bytes":sent.len(),"request_count":writes.len(),"request_sha256":digest(sent)}}),
    )
}

#[test]
fn order_books_are_sorted_by_executable_yes_price() -> Result<()> {
    let p = json!({"asset_id":"123","timestamp":"1000000","min_order_size":"5","asks":[{"price":"0.80","size":"4000"},{"price":"0.40","size":"249.9999"}]});
    assert_eq!(quote("P:123", &p, 1000)?["ask"], json!([400000, 249999900]));
    assert!(quote("P:456", &p, 1000).is_err());
    assert!(quote("P:123", &p, 1121).is_err());
    let k = json!({"orderbook_fp":{"no_dollars":[["0.20","850"],["0.6000","250.00"]],"yes_dollars":[["0.39","1"]]}});
    assert_eq!(quote("YES", &k, 1000)?["ask"], json!([400000, 250000000]));
    assert!(quote("YES", &json!({"orderbook_fp":{"no_dollars":[]}}), 1000)?["ask"].is_null());
    assert!(quote("YES", &json!({}), 1000).is_err());
    assert_eq!(quote("NO", &k, 1000)?["ask"], json!([610000, 1000000]));
    assert!(valid("P:123:456") && !valid("P:123:123"));
    assert!(!valid("K:../bad") && !valid("P:123&x=y"));
    Ok(())
}

#[test]
fn micros_never_rounds_extra_precision_up() -> Result<()> {
    assert_eq!(micros(&json!("0.000001"))?, 1);
    assert_eq!(micros(&json!("0.4000000"))?, 400000);
    assert!(micros(&json!("0.4000001")).is_err());
    assert!(micros(&json!("0.000000")).is_err());
    Ok(())
}
