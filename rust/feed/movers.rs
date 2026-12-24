// Paginate public catalogues without sending a watchlist, history or alert
// settings. A missing page is a coverage gap, never an empty price or a zero.
use super::*;
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;
type Quotes = BTreeMap<String, V>;

// Kalshi nested event markets are not filtered by the parent status.
fn relevant(e: &V) -> bool {
    static TOPIC: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)\b(AI|artificial intelligence|LLMs?|OpenAI|ChatGPT|GPT|Claude|Anthropic|Gemini|Grok|DeepSeek|Llama|Qwen|Mistral|xAI|LMArena|DeepMind|central bank|Fed|FOMC|interest rates?|GDP|CPI|PCE|inflation|payrolls?|unemployment|recession|tariffs?|election|presidential|congress|senate|prime minister)\b").unwrap()
    });
    matches!(
        e["category"].as_str(),
        Some(
            "Politics"
                | "Elections"
                | "Economics"
                | "Economy"
                | "Geopolitics"
                | "World"
                | "Government"
                | "International Politics"
        )
    ) || TOPIC.is_match(e["title"].as_str().unwrap_or_default())
}

fn add(
    out: &mut Quotes,
    key: String,
    title: &str,
    slug: &str,
    ts: i64,
    token: Option<&str>,
    market: &V,
) {
    let price = if key.starts_with("K:") {
        &market["last_price_dollars"]
    } else {
        &market["lastTradePrice"]
    };
    let Some(p) = probability(price).filter(|p| *p > 0.) else {
        return;
    };
    // Integer millionths avoid binary rounding at the exact 15% boundary.
    let units = (p * 1_000_000.).round() as i64;
    if units > 0 && key.len() <= 140 {
        out.entry(key).or_insert_with(|| {
            json!([
                units,
                ts,
                title.chars().take(160).collect::<String>(),
                slug.chars().take(180).collect::<String>(),
                token,
                timestamp(&market["close_time"]).or_else(|| timestamp(&market["endDate"])),
                market["rules_primary"]
                    .as_str()
                    .or_else(|| market["description"].as_str())
                    .unwrap_or("")
                    .chars()
                    .take(240)
                    .collect::<String>()
            ])
        });
    }
}
fn kalshi(events: &[V], out: &mut Quotes, ts: i64) {
    for e in events.iter().filter(|e| relevant(e)) {
        for m in e["markets"].as_array().into_iter().flatten() {
            if m["status"] != "active"
                || m["market_type"] != "binary"
                || timestamp(&m["close_time"]).is_none_or(|end| end <= ts)
                || numeric(&m["volume_fp"]) == Some(0.)
            {
                continue;
            }
            let Some(id) = m["ticker"].as_str() else {
                continue;
            };
            let title = e["title"].as_str().unwrap_or_default();
            let side = m["yes_sub_title"].as_str().unwrap_or_default();
            let text = if side.is_empty() || title.contains(side) {
                title.to_string()
            } else {
                format!("{title} · {side}")
            };
            add(
                out,
                format!("K:{id}"),
                &text,
                e["series_ticker"].as_str().unwrap_or_default(),
                ts,
                None,
                m,
            );
        }
    }
}
fn poly(markets: &[V], out: &mut Quotes, ts: i64) {
    for m in markets {
        if m["active"] != true
            || m["closed"] != false
            || m["archived"] == true
            || m["acceptingOrders"] != true
            || timestamp(&m["endDate"]).is_none_or(|end| end <= ts)
            || numeric(&m["volumeNum"]) == Some(0.)
            || !array(&m["outcomes"]).is_some_and(|v| v.len() == 2 && v[0] == "Yes" && v[1] == "No")
        {
            continue;
        }
        let Some(id) = digits(&m["id"], 24) else {
            continue;
        };
        let tokens = array(&m["clobTokenIds"]);
        let pair = tokens
            .as_ref()
            .filter(|a| a.len() == 2 && a[0] != a[1])
            .and_then(|a| Some(format!("{}:{}", digits(&a[0], 80)?, digits(&a[1], 80)?)));
        add(
            out,
            format!("P:{id}"),
            m["question"].as_str().unwrap_or_default(),
            m["events"][0]["slug"].as_str().unwrap_or_default(),
            ts,
            pair.as_deref(),
            m,
        );
    }
}
pub(super) fn fetch(
    config: &EventClient<'_>,
    host: &'static str,
    path: &str,
    writes: &mut Vec<Vec<u8>>,
) -> Result<V> {
    let req = request(host, path, None);
    // All Kalshi pages and batches share one public rate budget. Space the
    // starts, even when requests overlap, and back off together on a 429.
    use std::{sync::Mutex, time::Instant};
    static NEXT: LazyLock<Mutex<Instant>> = LazyLock::new(|| Mutex::new(Instant::now()));
    for attempt in 0..4 {
        ensure!((config.current)(), "Watch changed");
        if host == "external-api.kalshi.com" {
            let mut next = NEXT.lock().unwrap();
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            ensure!((config.current)(), "Watch changed");
            *next = Instant::now() + Duration::from_millis(550);
        }
        let mut sent = vec![];
        let result = exchange_bounded(&config.tls, host, &req, &mut sent, 16 * 1024 * 1024);
        if !sent.is_empty() {
            writes.push(sent)
        }
        match result {
            Ok(bytes) => return Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.to_string().contains("Some(429)") && attempt < 3 => {
                let backoff = Duration::from_secs(2 << attempt);
                if host == "external-api.kalshi.com" {
                    *NEXT.lock().unwrap() = Instant::now() + backoff;
                } else {
                    std::thread::sleep(backoff);
                }
            }
            Err(_) if attempt == 0 => std::thread::sleep(Duration::from_millis(800)),
            Err(e) => return Err(e),
        }
    }
    anyhow::bail!("Catalogue retry limit")
}
fn kalshi_batch(
    config: &EventClient<'_>,
    ids: &[String],
    start: i64,
    writes: &mut Vec<Vec<u8>>,
    out: &mut Quotes,
) -> Result<()> {
    ensure!(now() - start < 240, "Catalogue deadline");
    let path = format!(
        "/trade-api/v2/events?status=open&limit=200&with_nested_markets=true&tickers={}",
        ids.join(",")
    );
    let page = match fetch(config, "external-api.kalshi.com", &path, writes) {
        Ok(page) => page,
        Err(err)
            if (config.current)()
                && ids.len() > 8
                && now() - start < 230
                && !err.to_string().contains("Some(429)") =>
        {
            // Large fields and long tickers can exceed a provider response or URL limit.
            eprintln!("Splitting Kalshi batch: {err}");
            let (left, right) = ids.split_at(ids.len() / 2);
            let a = kalshi_batch(config, left, start, writes, out);
            let b = kalshi_batch(config, right, start, writes, out);
            return a.and(b);
        }
        Err(e) => return Err(e),
    };
    let events = page["events"].as_array().context("Missing Kalshi events")?;
    ensure!(
        page["cursor"] == ""
            && events
                .iter()
                .all(|e| ids.iter().any(|id| e["event_ticker"] == *id) && e["markets"].is_array()),
        "Unexpected events"
    );
    kalshi(events, out, now());
    Ok(())
}

fn pages(
    config: &EventClient<'_>,
    tag: u32,
    start: i64,
    writes: &mut Vec<Vec<u8>>,
    out: &mut Quotes,
) -> Result<()> {
    let mut cursor = String::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut seen = HashSet::new();
    for _ in 0..500 {
        ensure!(now() - start < 240, "Catalogue deadline");
        let (host, mut path, field, param, next) = if tag == 0 {
            (
                "external-api.kalshi.com",
                "/trade-api/v2/events?status=open&limit=200".to_string(),
                "events",
                "cursor",
                "cursor",
            )
        } else {
            (
                "gamma-api.polymarket.com",
                format!("/markets/keyset?active=true&closed=false&limit=100&tag_id={tag}"),
                "markets",
                "after_cursor",
                "next_cursor",
            )
        };
        if !cursor.is_empty() {
            path.push_str(&format!("&{param}={}", encode(&cursor)))
        }
        let page = fetch(config, host, &path, writes)?;
        let rows = page[field].as_array().context("Invalid catalogue page")?;
        if tag == 0 {
            for e in rows.iter().filter(|e| relevant(e)) {
                let ticker = e["event_ticker"].as_str().context("Missing event ticker")?;
                ensure!(
                    !ticker.is_empty()
                        && ticker.len() <= 100
                        && ticker
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c)),
                    "Unexpected event ticker"
                );
                ids.insert(ticker.to_owned());
            }
        } else {
            poly(rows, out, now())
        }
        if page[next].is_null() || page[next] == "" {
            if tag == 0 {
                let ids = ids.into_iter().collect::<Vec<_>>();
                let batches = ids
                    .par_chunks(100)
                    .map(|chunk| {
                        let mut log = vec![];
                        let mut quotes = Quotes::new();
                        let r = kalshi_batch(config, chunk, start, &mut log, &mut quotes);
                        (log, quotes, r)
                    })
                    .collect::<Vec<_>>();
                let mut failures = Vec::new();
                for (log, q, r) in batches {
                    writes.extend(log);
                    out.extend(q);
                    if let Err(e) = r {
                        eprintln!("Kalshi batch unavailable: {e}");
                        failures.push(e.to_string());
                    }
                }
                ensure!(
                    failures.is_empty(),
                    "Partial Kalshi coverage, {} failed groups, first error {}",
                    failures.len(),
                    failures[0]
                );
            }
            return Ok(());
        }
        cursor = page[next].as_str().context("Invalid cursor")?.to_owned();
        ensure!(
            cursor.len() <= 2048 && seen.insert(cursor.clone()),
            "Invalid pagination"
        );
    }
    anyhow::bail!("Catalogue page limit")
}
// Fixed topic searches only. The venue, specific contracts, prices and which
// alerts qualified are never used to construct news requests.
fn headlines(config: &EventClient<'_>) -> (Vec<Vec<u8>>, Vec<V>) {
    let mut writes = vec![];
    let mut news = vec![];
    for topic in [
        "election OR senate OR presidential OR governor",
        "geopolitics OR ceasefire OR sanctions OR tariffs OR diplomacy",
        "OpenAI OR Anthropic OR Gemini OR DeepSeek OR OpenRouter",
        "inflation OR payrolls OR GDP OR \"Federal Reserve\" OR \"interest rates\"",
        "\"gas prices\" OR \"diesel prices\" OR \"gasoline prices\"",
    ] {
        let path = format!(
            "/rss/search?q={}&hl=en-US&gl=US&ceid=US:en",
            encode(&format!("({topic}) when:1d"))
        );
        let host = "news.google.com";
        let mut sent = vec![];
        if !(config.current)() {
            break;
        }
        let result = exchange(&config.tls, host, &request(host, &path, None), &mut sent)
            .and_then(|bytes| rss("event-news", &bytes));
        if !sent.is_empty() {
            writes.push(sent);
        }
        match result {
            Ok(items) => news.extend(items),
            Err(err) => {
                eprintln!("Optional event news unavailable: {err}");
                break;
            }
        }
    }
    (writes, news)
}

pub(super) fn collect(config: &EventClient<'_>, id: &str, include_news: bool) -> Result<V> {
    let start = now();
    // Kalshi, then Polymarket politics, AI, economy, geopolitics, elections,
    // global elections, AI (alternate tag), macro and Fed. Merge overlaps by ID.
    let (results, (mut writes, news)) = rayon::ThreadPoolBuilder::new()
        .num_threads(6)
        .build()?
        .install(|| {
            rayon::join(
                || {
                    [0, 2, 439, 100328, 100265, 144, 1597, 835, 102973, 159]
                        .into_par_iter()
                        .map(|tag| {
                            let mut writes = vec![];
                            let mut quotes = Quotes::new();
                            let result = pages(config, tag, start, &mut writes, &mut quotes);
                            (tag, writes, quotes, result)
                        })
                        .collect::<Vec<_>>()
                },
                || {
                    if include_news {
                        headlines(config)
                    } else {
                        Default::default()
                    }
                },
            )
        });
    let mut prices = Quotes::new();
    let mut errors = vec![];
    for (tag, w, q, r) in results {
        writes.extend(w);
        if let Err(err) = r {
            eprintln!("Catalogue {tag}: {err}");
            errors.push(if tag == 0 {
                format!("Kalshi {err}")
            } else {
                format!("Polymarket tag {tag} {err}")
            });
        }
        for (key, v) in q {
            prices.entry(key).or_insert(v);
        }
    }
    for (prefix, name) in [("P:", "Polymarket"), ("K:", "Kalshi")] {
        if !prices.keys().any(|s| s.starts_with(prefix)) {
            errors.push(format!("{name} has no prices"));
        }
    }
    let sent = writes.concat();
    Ok(
        json!({"asset_class":"prediction-markets","prices":prices,"news":news,"errors":errors,"started":start,"collected_ts":now(),
        "request_capture":{"source":"rustls.write_all","capture_id":id,"captured_bytes":sent.len(),"request_count":writes.len(),"request_sha256":digest(sent)}}),
    )
}
#[test]
fn only_live_traded_yes_contracts() {
    let mut out = Quotes::new();
    let mut m = json!({"active":true,"closed":false,"id":"17","clobTokenIds":["111","222"],"acceptingOrders":true,"endDate":"2030-01-01T00:00:00Z","outcomes":"[\"Yes\",\"No\"]","lastTradePrice":0.4});
    poly(&[m.clone(), m.clone()], &mut out, 5);
    m["closed"] = json!(true);
    m["id"] = json!("18");
    poly(&[m], &mut out, 5);
    assert_eq!(out["P:17"][0], 400000);
    assert_eq!(out["P:17"][4], "111:222");
    let mut e = json!({"category":"Elections","markets":[{"ticker":"Y","close_time":"2030-01-01T00:00:00Z","market_type":"binary","status":"active","last_price_dollars":"0.2000"}]});
    kalshi(&[e.clone()], &mut out, 5);
    assert_eq!(out["K:Y"][0], 200000);
    e["category"] = json!("Sports");
    assert!(!relevant(&e));
    e["title"] = json!("Best AI model in 2027?");
    assert!(relevant(&e));
    assert_eq!(out.len(), 2);
}

#[test]
fn news_keeps_source_time_and_article_without_rss_markup() -> Result<()> {
    let items = rss(
        "event-news",
        br#"<rss><channel><item>
        <title>Senate election &amp; turnout - AP News</title>
        <link>https://news.google.com/rss/articles/abc?oc=5</link>
        <pubDate>Mon, 15 Dec 2025 18:30:00 GMT</pubDate>
        <source url="https://apnews.com">AP News</source>
        <description>Untrusted markup</description></item></channel></rss>"#,
    )?;
    assert_eq!(items[0]["title"], "Senate election & turnout");
    assert_eq!(items[0]["source"], "https://apnews.com");
    assert_eq!(
        items[0]["link"],
        "https://news.google.com/rss/articles/abc?oc=5"
    );
    assert!(items[0]["published"].is_i64());
    Ok(())
}
