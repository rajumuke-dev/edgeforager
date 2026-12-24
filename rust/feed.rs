//! Public network worker. Fixed destinations, no redirects, bounded reads.
//! Hash the exact buffers passed to TLS, in plan order even for parallel GETs.
mod evidence;
pub(crate) mod liquidity;
mod movers;
use crate::{
    base, digest, now,
    plan::{Plan, RSS},
};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{Value as V, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
    time::Duration,
};
const MAX: usize = 4_194_304;
pub const BASE: &str = "mainnet.base.org";
#[cfg(not(target_os = "linux"))]
fn tls() -> Result<Arc<ClientConfig>> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Ok(Arc::new(
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ))
}

#[cfg(target_os = "linux")]
fn tls() -> Result<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    let file = std::fs::File::open(
        std::env::var("SSL_CERT_FILE")
            .unwrap_or_else(|_| "/etc/ssl/certs/ca-certificates.crt".into()),
    )?;
    for cert in rustls_pemfile::certs(&mut BufReader::new(file)) {
        roots.add(cert?)?;
    }
    Ok(Arc::new(
        ClientConfig::builder_with_provider(
            Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
        )
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth(),
    ))
}
fn request(host: &str, path: &str, body: Option<String>) -> Vec<u8> {
    let (method, headers, content) = if let Some(s) = body {
        (
            "POST",
            format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                s.len()
            ),
            s,
        )
    } else {
        ("GET", String::new(), String::new())
    };
    format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Mozilla/5.0 EdgeForager/0.2\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n{headers}\r\n{content}").into_bytes()
}
pub fn base_request(block: Option<u64>) -> Vec<u8> {
    request(BASE, "/", Some(base::body(block)))
}
fn connect_with_timeout(host: &str, port: u16, timeout: Duration) -> Result<TcpStream> {
    let deadline = std::time::Instant::now() + timeout;
    let mut last_err = None;
    for addr in (host, port).to_socket_addrs()? {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&addr, remaining) {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err
        .map(anyhow::Error::from)
        .unwrap_or_else(|| anyhow::anyhow!("Timed out connecting to {host}:{port}")))
}
fn exchange(
    config: &Arc<ClientConfig>,
    host: &'static str,
    req: &[u8],
    written: &mut Vec<u8>,
) -> Result<Vec<u8>> {
    exchange_bounded(config, host, req, written, MAX)
}
fn exchange_bounded(
    config: &Arc<ClientConfig>,
    host: &'static str,
    req: &[u8],
    written: &mut Vec<u8>,
    limit: usize,
) -> Result<Vec<u8>> {
    let socket = connect_with_timeout(host, 443, Duration::from_secs(10))?;
    let timeout = Some(Duration::from_secs(15));
    socket.set_read_timeout(timeout)?;
    socket.set_write_timeout(timeout)?;
    let mut stream = StreamOwned::new(
        ClientConnection::new(config.clone(), host.try_into()?)?,
        socket,
    );
    stream.write_all(req)?;
    stream.flush()?;
    written.extend_from_slice(req);
    let mut input = BufReader::new(stream.take((limit + 32768) as u64));
    let mut bytes = vec![];
    while !bytes.ends_with(b"\r\n\r\n") {
        ensure!(
            input.read_until(b'\n', &mut bytes)? > 0 && bytes.len() <= 32768,
            "Incomplete or oversized HTTP headers"
        );
    }
    let mut headers = [httparse::EMPTY_HEADER; 80];
    let mut reply = httparse::Response::new(&mut headers);
    ensure!(
        reply.parse(&bytes)?.is_complete() && reply.code == Some(200),
        "Feed HTTP {:?}",
        reply.code
    );
    let header = |key: &str| {
        reply
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(key))
            .map(|h| h.value)
    };
    let mut out = vec![];
    if header("transfer-encoding")
        .and_then(|v| std::str::from_utf8(v).ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("chunked"))
    {
        chunked_transfer::Decoder::new(input)
            .take(limit as u64 + 1)
            .read_to_end(&mut out)?;
        ensure!(out.len() <= limit, "Oversized HTTP body");
    } else if let Some(raw_len) = header("content-length") {
        let len = std::str::from_utf8(raw_len)?.trim().parse::<usize>()?;
        ensure!(len <= limit, "Oversized HTTP body");
        out.resize(len, 0);
        input.read_exact(&mut out)?;
    } else {
        input.take(limit as u64 + 1).read_to_end(&mut out)?;
        ensure!(out.len() <= limit, "Oversized HTTP body");
    }
    Ok(out)
}
enum Job<'a> {
    Price(&'static str, &'a str),
    Events,
    Search(&'a str),
    Status,
    Rss(&'a str),
}
fn encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}
impl Job<'_> {
    fn endpoint(&self, p: &Plan) -> Result<(&'static str, String)> {
        Ok(match self {
            Self::Price(_, sym) => (
                "query1.finance.yahoo.com",
                format!("/v8/finance/chart/{}?range=5d&interval=1d", encode(sym)),
            ),
            Self::Events => (
                "gamma-api.polymarket.com",
                format!(
                    "/events?active=true&closed=false&limit={}{}",
                    p.event_limit,
                    p.event_ids
                        .iter()
                        .map(|id| format!("&id={id}"))
                        .collect::<String>()
                ),
            ),
            Self::Search(q) => (
                "hn.algolia.com",
                format!(
                    "/api/v1/search_by_date?tags=story&query={}&hitsPerPage=4",
                    encode(q)
                ),
            ),
            Self::Status => ("status.base.org", "/api/v2/summary.json".into()),
            Self::Rss(id) => {
                let url = RSS
                    .iter()
                    .find(|r| r.0 == *id)
                    .map(|r| r.1)
                    .with_context(|| format!("Unknown RSS feed {id}"))?;
                let (host, path) = url
                    .strip_prefix("https://")
                    .and_then(|s| s.split_once('/'))
                    .with_context(|| format!("Invalid RSS URL for {id}"))?;
                (host, format!("/{path}"))
            }
        })
    }
}
fn array(v: &V) -> Option<Vec<V>> {
    if let Some(text) = v.as_str() {
        serde_json::from_str(text).ok()
    } else {
        v.as_array().cloned()
    }
}
fn numeric(v: &V) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
}
fn probability(v: &V) -> Option<f64> {
    numeric(v).filter(|n| (0.0..=1.0).contains(n))
}
fn timestamp(v: &V) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|t| t.timestamp())
}
fn digits(v: &V, max: usize) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= max && s.bytes().all(|c| c.is_ascii_digit()))
}

// Keep both token identities together. The top-of-book fields are for the
// primary outcome. updatedAt is metadata time, never a trade timestamp.
fn contract(event: &str, m: &V) -> Option<V> {
    let market = digits(&m["id"], 24)?;
    let condition = m["conditionId"].as_str().filter(|s| {
        s.len() == 66
            && s.strip_prefix("0x")
                .is_some_and(|v| v.bytes().all(|b| b.is_ascii_hexdigit()))
    });
    let prices = array(&m["outcomePrices"])?;
    let labels = array(&m["outcomes"])?;
    let tokens = array(&m["clobTokenIds"])?;
    if prices.len() != 2 || labels.len() != 2 || tokens.len() != 2 || tokens[0] == tokens[1] {
        return None;
    }
    let names = labels
        .iter()
        .map(|v| match v.as_str() {
            Some("Up" | "Down" | "Yes" | "No") => v.clone(),
            _ => V::Null,
        })
        .collect::<Vec<_>>();
    let outcomes = (0..2)
        .map(|i| {
            Some(
                json!({"index":i,"name":names[i],"price":probability(&prices[i])?,
        "token":digits(&tokens[i],80)?}),
            )
        })
        .collect::<Option<Vec<_>>>()?;
    let (bid, ask) = (probability(&m["bestBid"]), probability(&m["bestAsk"]));
    let spread = bid
        .zip(ask)
        .filter(|(a, b)| a <= b)
        .map(|(a, b)| round(b - a, 1e8));
    let expiry = timestamp(&m["endDate"])?;
    if expiry <= now() {
        return None;
    }
    Some(
        json!({"asset_class":"prediction-markets","venue":"polymarket","symbol":format!("POLY-{event}-{market}"),
        "name":"Prediction market","condition_id":condition,"event_id":event,"market_id":market,
        "outcome_id":outcomes[0]["token"],"outcome_name":names[0],"price":outcomes[0]["price"],"outcomes":outcomes,
        "prev_close":null,"change_pct":null,"volume_usd":numeric(&m["volumeNum"]),"liquidity_usd":numeric(&m["liquidityNum"]),
        "currency":"PROB","observed_ts":null,"metadata_updated_ts":timestamp(&m["updatedAt"]),
        "end_ts":expiry,"best_bid":bid,"best_ask":ask,"spread":spread,"last_trade":probability(&m["lastTradePrice"]),
        "rules_sha256":m["description"].as_str().map(digest)}),
    )
}

fn events(v: &V, p: &Plan, prices: &mut Vec<V>, posts: &mut Vec<V>) -> Result<()> {
    let mut found = std::collections::HashSet::new();
    let mut skipped = 0;
    for ev in v
        .as_array()
        .context("Invalid events")?
        .iter()
        .take(p.event_limit)
    {
        let Some(id) = digits(&ev["id"], 18) else {
            continue;
        };
        if !p.event_ids.is_empty() && !p.event_ids.iter().any(|i| i == id) {
            continue;
        }
        for m in ev["markets"].as_array().into_iter().flatten() {
            if m["active"] != true
                || m["closed"] != false
                || m["archived"] == true
                || m["acceptingOrders"] != true
            {
                continue;
            }
            // Bound the snapshot and leave room for 48 discussion and 24 RSS posts.
            if found.len() >= 32 {
                skipped += 1;
                continue;
            }
            let Some(row) = contract(id, m) else {
                skipped += 1;
                continue;
            };
            let Some(symbol) = row["symbol"].as_str() else {
                skipped += 1;
                continue;
            };
            if !found.insert(symbol.to_owned()) {
                skipped += 1;
                continue;
            }
            posts.push(json!({"id":symbol.to_lowercase(),"platform":"polymarket","title":m["question"],
                "excerpt":m["description"],"created_utc":timestamp(&m["createdAt"]).or_else(||timestamp(&ev["createdAt"]))}));
            prices.push(row);
        }
    }
    ensure!(
        !found.is_empty()
            && skipped == 0
            && p.event_ids
                .iter()
                .all(|id| prices.iter().any(|r| r["event_id"] == *id)),
        "Partial prediction feed. {} contracts accepted, {skipped} invalid, expired or over limit. Check event IDs.",
        found.len()
    );
    Ok(())
}
fn round(n: f64, m: f64) -> f64 {
    (n * m).round_ties_even() / m
}
fn price(ac: &str, sym: &str, v: &V) -> Result<V> {
    let row = &v["chart"]["result"][0];
    let m = &row["meta"];
    let price = m["regularMarketPrice"].as_f64().context("Missing price")?;
    let observed = m["regularMarketTime"]
        .as_i64()
        .filter(|t| *t > 0 && *t <= now())
        .context("Invalid market time")?;
    let bars = row["indicators"]["quote"][0]["close"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let aligned = row["timestamp"].as_array().is_some_and(|times| {
        let [.., prior, last] = times.as_slice() else {
            return false;
        };
        let (Some(prior), Some(last)) = (prior.as_i64(), last.as_i64()) else {
            return false;
        };
        times.len() == bars.len()
            && prior > 0
            && prior < last
            && (0..86400).contains(&(observed - last))
    });
    // Overnight Yahoo can leave the quoted session's close null. Its regular
    // price still belongs to that bar. Never shift the previous close back
    // another day or use chartPreviousClose (the start of the five-day range).
    let use_quote = ac == "stocks"
        && m["dataGranularity"] == "1d"
        && aligned
        && bars.last().is_some_and(V::is_null);
    let prev = m["previousClose"]
        .as_f64()
        .or_else(|| m["regularMarketPreviousClose"].as_f64())
        .or_else(|| match bars {
            [.., prior, last] if aligned && (last.as_f64().is_some() || use_quote) => {
                prior.as_f64()
            }
            _ => None,
        })
        .context("Missing previous daily close")?;
    ensure!(
        price > 0.
            && prev > 0.
            && m["symbol"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(sym)),
        "Wrong instrument or price"
    );
    let closes: Vec<_> = bars
        .iter()
        .filter_map(V::as_f64)
        .chain(use_quote.then_some(price))
        .collect();
    let venue = if ac == "stocks" {
        "equities-public"
    } else {
        "futures-energy"
    };
    Ok(
        json!({"asset_class":ac,"venue":venue,"symbol":sym,"name":sym,"price":round(price,1e4),"prev_close":round(prev,1e4),"change_pct":round((price-prev)*100./prev,1e3),"range_5d_low":closes.iter().copied().reduce(f64::min).unwrap_or(price),"range_5d_high":closes.iter().copied().reduce(f64::max).unwrap_or(price),"currency":m["currency"],"observed_ts":observed,
         "day_volume":m["regularMarketVolume"].as_u64(),"day_low":m["regularMarketDayLow"].as_f64(),"day_high":m["regularMarketDayHigh"].as_f64()}),
    )
}
// Read the newsroom's initial article list, never execute scripts or follow
// links. Next.js can split its serialized data across several script tags.
fn anthropic_news(bytes: &[u8]) -> Result<Vec<V>> {
    let mut data = String::new();
    for script in std::str::from_utf8(bytes)?
        .split("self.__next_f.push(")
        .skip(1)
    {
        let Some(Ok((1, chunk))) = serde_json::Deserializer::from_str(script)
            .into_iter::<(u8, String)>()
            .next()
        else {
            continue;
        };
        data.push_str(&chunk);
    }
    let (_, page) = data
        .split_once(r#""initialPage":"#)
        .context("Missing newsroom page")?;
    let page = serde_json::Deserializer::from_str(page)
        .into_iter::<V>()
        .next()
        .context("Missing newsroom data")??;
    let mut posts = vec![];
    let mut seen = std::collections::HashSet::new();
    for row in page["posts"]
        .as_array()
        .context("Missing newsroom articles")?
        .iter()
        .take(100)
    {
        let (Some(id), Some(title), Some(day)) = (
            row["_id"]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 128),
            row["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            row["publishedOn"]
                .as_str()
                .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()),
        ) else {
            continue;
        };
        // Day precision only. The host separately records actual first sight.
        let time = day.and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
        if row["_type"] != "article" || !(1..=now()).contains(&time) || !seen.insert(id) {
            continue;
        }
        posts.push(json!({"id":digest(format!("anthropic/{id}")), "platform":"anthropic",
            "title": title.chars().take(300).collect::<String>(), "excerpt":"Anthropic newsroom (publication day only)", "created_utc": time}));
    }
    ensure!(!posts.is_empty(), "No dated newsroom articles");
    posts.sort_by_key(|p| std::cmp::Reverse(p["created_utc"].as_i64()));
    posts.truncate(4);
    Ok(posts)
}

fn rss(id: &str, bytes: &[u8]) -> Result<Vec<V>> {
    if id == "anthropic" {
        return anthropic_news(bytes);
    }
    let doc = roxmltree::Document::parse_with_options(
        std::str::from_utf8(bytes)?,
        roxmltree::ParsingOptions {
            nodes_limit: if id == "openai" { 60000 } else { 30000 },
            ..Default::default()
        },
    )?;
    let mut posts = vec![];
    for node in doc
        .descendants()
        .filter(|n| n.has_tag_name("item") || n.has_tag_name("entry"))
        .take(match id {
            "lab-usage" | "event-news" => 100,
            "openai" | "google-ai" | "huggingface" | "coreweave" | "oracle" => 4,
            _ => 12,
        })
    {
        let get = |key: &str| {
            node.children()
                .find(|n| n.has_tag_name(key))
                .and_then(|n| n.text())
                .unwrap_or("")
        };
        if id == "lab-usage" {
            static COUNT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(
                r"(?i)\b(?:[0-9][0-9,.]*\s*(?:trillion|billion|million|[bmt])?\s*(?:(?:monthly|daily|weekly|active)\s+){0,2}(?:users|tokens)|(?:(?:weekly|daily|monthly)\s+)?active users.{0,30}[0-9][0-9,.]*\s*(?:trillion|billion|million|[bmt]))\b"
            ).unwrap()
            });
            static LAB: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(
                r"(?i)\b(openai|chatgpt|anthropic|claude|deepmind|gemini|deepseek|mistral|qwen|llama|grok|xai|openrouter)\b").unwrap()
            });
            if !LAB.is_match(get("title")) || !COUNT.is_match(get("title")) {
                continue;
            }
        }
        let guid = [get("id"), get("guid"), get("link"), get("title")]
            .into_iter()
            .find(|s| !s.is_empty())
            .context("RSS item without identity")?;
        let time = chrono::DateTime::parse_from_rfc2822(get("pubDate"))
            .ok()
            .map(|d| d.timestamp())
            .or_else(|| {
                chrono::DateTime::parse_from_rfc3339(get("published"))
                    .ok()
                    .map(|d| d.timestamp())
            });
        if id == "event-news" {
            let source = node
                .children()
                .find(|n| n.has_tag_name("source"))
                .and_then(|n| n.attribute("url"))
                .unwrap_or("");
            let title = get("title")
                .strip_suffix(&format!(" - {}", get("source")))
                .unwrap_or(get("title"));
            if title.len() <= 500 && source.len() <= 100 && get("link").len() <= 700 {
                posts.push(
                    json!({"title":title,"source":source,"published":time,"link":get("link")}),
                );
            }
            continue;
        }
        let excerpt = if id == "lab-usage" {
            if !time.is_some_and(|t| t > 0 && t <= now()) {
                continue;
            }
            get("source")
        } else if node.has_tag_name("entry") {
            get("content")
        } else {
            get("description")
        };
        let key = digest(guid);
        posts.push(json!({"id":key,"platform":id,"title":get("title"),"excerpt":excerpt.chars().take(1200).collect::<String>(),"created_utc":time}));
    }
    if id == "lab-usage" {
        posts.sort_by_key(|p| std::cmp::Reverse(p["created_utc"].as_i64()));
        posts.truncate(6);
    }
    Ok(posts)
}
fn parse(
    job: &Job,
    p: &Plan,
    bytes: &[u8],
    prices: &mut Vec<V>,
    posts: &mut Vec<V>,
    status: &mut V,
) -> Result<()> {
    if let Job::Rss(id) = job {
        posts.extend(rss(id, bytes)?);
        return Ok(());
    }
    let v: V = serde_json::from_slice(bytes)?;
    match job {
        Job::Price(ac, sym) => prices.push(price(ac, sym, &v)?),
        Job::Search(_) => {
            for hit in v["hits"]
                .as_array()
                .context("Missing stories")?
                .iter()
                .take(4)
            {
                let Some(id) = hit["objectID"]
                    .as_str()
                    .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                else {
                    continue;
                };
                posts.push(json!({"id":format!("hn-{id}"),"platform":"hackernews","channel":format!("hn/{}",p.asset()),"title":hit["title"],"excerpt":hit["story_text"].as_str().or(hit["url"].as_str()),"created_utc":hit["created_at_i"],"score":hit["points"],"num_comments":hit["num_comments"]}));
            }
        }
        Job::Events => events(&v, p, prices, posts)?,
        Job::Status => {
            let mut s = v["status"]["description"]
                .as_str()
                .context("Missing Base status")?
                .to_owned();
            for i in v["incidents"].as_array().into_iter().flatten().take(3) {
                s.push_str(". ");
                s.push_str(i["name"].as_str().unwrap_or(""))
            }
            *status = json!(s)
        }
        Job::Rss(_) => unreachable!(),
    }
    Ok(())
}
// Desktop scans can span hundreds of paginated requests. Recheck the saved
// revision before each request, including retries, headlines and order books.
// The isolated worker has no access to the desktop profile.
pub(crate) struct EventClient<'a> {
    tls: Arc<ClientConfig>,
    current: &'a (dyn Fn() -> bool + Sync),
}

impl<'a> EventClient<'a> {
    pub(crate) fn new(current: &'a (dyn Fn() -> bool + Sync)) -> Result<Self> {
        Ok(Self {
            tls: tls()?,
            current,
        })
    }

    pub(crate) fn catalogue(&self, p: &Plan, id: &str) -> Result<V> {
        p.validate()?;
        ensure!(p.event_moves(), "Expected a movement watch");
        movers::collect(self, id, p.event_news())
    }

    pub(crate) fn depth(&self, keys: &[String], id: &str) -> Result<V> {
        liquidity::worker(self, keys, id)
    }
}

pub fn worker(p: &Plan, id: &str, spot_only: bool) -> Result<V> {
    if p.event_moves() && !spot_only {
        return EventClient::new(&|| true)?.catalogue(p, id);
    }
    p.validate()?;
    let config = tls()?;
    let mut jobs = vec![];
    for (ac, symbols) in [("stocks", &p.stocks), ("commodities", &p.commodities)] {
        for sym in symbols {
            jobs.push(Job::Price(ac, sym))
        }
    }
    if p.event_limit > 0 {
        jobs.push(Job::Events)
    }
    for t in &p.topics {
        jobs.push(Job::Search(t))
    }
    for r in &p.rss {
        jobs.push(Job::Rss(r))
    }
    if p.base_status {
        jobs.push(Job::Status)
    }
    if spot_only {
        ensure!(
            p.asset() == "commodities"
                && p.extras == ["reference"]
                && p.commodities
                    .iter()
                    .all(|s| matches!(s.as_str(), "GC=F" | "SI=F"))
                && p.rss.is_empty()
                && p.topics.is_empty(),
            "Invalid metals plan"
        );
        // evidence::collect requests only the approved XAU/XAG spot symbols.
        jobs.clear();
    }
    let results: Vec<_> = rayon::ThreadPoolBuilder::new()
        .num_threads(5)
        .build()?
        .install(|| {
            jobs.par_iter()
                .map(|j| {
                    let mut written = vec![];
                    match j.endpoint(p) {
                        Ok((host, path)) => {
                            let response =
                                exchange(&config, host, &request(host, &path, None), &mut written);
                            (host, written, response)
                        }
                        Err(err) => ("unknown", written, Err(err)),
                    }
                })
                .collect()
        });
    let (mut prices, mut posts, mut status, mut errors, mut writes) =
        (vec![], vec![], V::Null, vec![], vec![]);
    for (job, (host, buf, r)) in jobs.iter().zip(results) {
        if !buf.is_empty() {
            writes.push(buf)
        }
        if let Err(e) =
            r.and_then(|bytes| parse(job, p, &bytes, &mut prices, &mut posts, &mut status))
        {
            eprintln!("{host}: {e}");
            errors.push(match job {
                Job::Price(_, sym) => format!("{host}/{sym}"),
                Job::Events => format!("{host}: {e}"),
                Job::Rss(id) => format!(
                    "{host}/{id}: {}",
                    if e.to_string().starts_with("Feed HTTP") {
                        e.to_string()
                    } else {
                        "feed unavailable".into()
                    }
                ),
                _ => host.to_string(),
            })
        }
    }
    let mut extra = evidence::collect(&config, p, &prices, &mut writes, &mut errors)?;
    let mut raw = V::Null;
    if p.base {
        let mut buf = vec![];
        let start = std::time::Instant::now();
        let bytes = exchange(&config, BASE, &base_request(p.pinned), &mut buf)?;
        let latency_ms = start.elapsed().as_millis();
        raw = base::decode(&serde_json::from_slice(&bytes)?, p.pinned)?;
        writes.push(buf);
        if p.extras.iter().any(|s| s == "execution") {
            extra["base_rpc_ms"] = json!(latency_ms);
            evidence::execution(&config, &raw, &mut extra, &mut writes, &mut errors)?;
        }
    }
    let sent = writes.concat();
    let mut capture = json!({"source":"rustls.write_all","capture_id":id,"captured_bytes":sent.len(),"request_count":writes.len(),"request_sha256":digest(sent)});
    if p.base {
        capture["endpoint"] = json!("https://mainnet.base.org/");
        capture["body_sha256"] = json!(digest(base::body(p.pinned)))
    }
    Ok(
        json!({"asset_class":p.asset(),"instruments":prices,"supplement":extra,"posts":posts,"status":status,"quotes":raw,"errors":errors,"collected_ts":now(),"request_capture":capture}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn use_session_close_not_start_of_chart() {
        let mut v = json!({"chart":{"result":[{"timestamp":[100,86500,172900],
            "meta":{"symbol":"XYZ","chartPreviousClose":50,"regularMarketTime":172930,"regularMarketPrice":101},
            "indicators":{"quote":[{"close":[90,100,101]}]}}]}});
        let row = price("stocks", "XYZ", &v).unwrap();
        assert_eq!(row["prev_close"], 100.);
        assert_eq!(row["change_pct"], 1.);
        v["chart"]["result"][0]["indicators"]["quote"][0]["close"][1] = V::Null;
        assert!(price("stocks", "XYZ", &v).is_err());
    }

    fn overnight_chart(sym: &str, price: f64) -> V {
        // The provider has rolled its calendar forward but the quote still
        // belongs to the last regular session. Use synthetic prices and dates.
        json!({"chart":{"result":[{"timestamp":[100,86500,172900],
            "meta":{"symbol":sym,"chartPreviousClose":50,"regularMarketTime":196300,
                "regularMarketPrice":price,"dataGranularity":"1d"},
            "indicators":{"quote":[{"close":[90,100,null]}]}}]}})
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn overnight_stock_and_benchmark_keep_their_session_and_freshness() -> Result<()> {
        let mut plan = Plan::base_only(None);
        plan.base = false;
        plan.stocks = vec!["CRWV".into(), "ORCL".into()];
        plan.extras = vec!["tech-index".into()];
        let a = price("stocks", "CRWV", &overnight_chart("CRWV", 105.))?;
        let b = price("stocks", "ORCL", &overnight_chart("ORCL", 85.))?;
        let q = price("stocks", "QQQ", &overnight_chart("QQQ", 99.))?;
        for row in [&a, &b, &q] {
            assert_eq!(row["prev_close"], 100.);
            assert_eq!(row["observed_ts"], 196300);
        }
        assert_eq!(a["change_pct"], 5.);
        assert_eq!(b["change_pct"], -15.);
        assert_eq!(q["change_pct"], -1.);
        assert_eq!(a["range_5d_high"], 105.);
        assert_eq!(b["range_5d_low"], 85.);
        let bundle = json!({"instruments":[a,b],"supplement":{"tech-index":{"data":q}}});
        assert!(crate::scan::prices::gap(&plan, &bundle, 196310).is_none());
        let gap = crate::scan::prices::gap(&plan, &bundle, 220000).unwrap();
        assert_eq!(gap["status"], "Waiting for market");
        assert_eq!(gap["stale"], json!(["CRWV", "ORCL", "QQQ"]));
        Ok(())
    }

    #[test]
    fn null_close_never_bridges_a_missing_previous_session_or_bad_chart() {
        for (pointer, value) in [
            ("/timestamp", json!([100, 86500])),
            ("/timestamp", json!([100, 172900, 172900])),
            ("/timestamp", json!([100, 86500, 196301])),
            ("/timestamp", json!([100, 86500, 109900])),
            ("/meta/regularMarketPrice", V::Null),
            ("/meta/regularMarketTime", V::Null),
            ("/meta/dataGranularity", json!("1h")),
            ("/indicators/quote/0/close/1", V::Null),
            ("/indicators/quote/0/close/1", json!(0)),
            ("/indicators/quote/0/close/2", json!("bad")),
        ] {
            let mut v = overnight_chart("XYZ", 105.);
            *v["chart"]["result"][0].pointer_mut(pointer).unwrap() = value;
            assert!(price("stocks", "XYZ", &v).is_err(), "{pointer}");
        }
        let mut v = overnight_chart("XYZ", 105.);
        assert!(price("commodities", "XYZ", &v).is_err());
        v["chart"]["result"][0]["meta"]["previousClose"] = json!(103.);
        assert_eq!(price("stocks", "XYZ", &v).unwrap()["prev_close"], 103.);
    }

    #[test]
    fn keep_sibling_contracts_and_both_tokens() {
        let mut plan = Plan::base_only(None);
        plan.event_limit = 1;
        plan.event_ids = vec!["123".into()];
        let mut m = json!({"id":"11","active":true,"closed":false,"acceptingOrders":true,
            "outcomes":"[\"Yes\",\"No\"]","clobTokenIds":["100","101"],
            "bestBid":0.42,"bestAsk":0.47,"volumeNum":20,"outcomePrices":["0.45","0.55"],
            "endDate":"2099-01-01T00:00:00Z","updatedAt":"2025-01-01T00:00:00Z"});
        let mut closed = m.clone();
        closed["closed"] = json!(true);
        let mut other = m.clone();
        other["id"] = json!("12");
        other["clobTokenIds"] = json!(["102", "103"]);
        let mut rows = vec![];
        let mut posts = vec![];
        events(
            &json!([{"id":"123","volume":1000,"markets":[closed,m,other]}]),
            &plan,
            &mut rows,
            &mut posts,
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(posts[1]["id"], "poly-123-12");
        assert_eq!(rows[1]["outcomes"][1]["token"], "103");
        assert_eq!(rows[1]["volume_usd"], 20.);
        assert_eq!(rows[0]["spread"], 0.05);
        assert!(rows[0]["observed_ts"].is_null());
        assert!(rows[0]["metadata_updated_ts"].is_i64());
        m["outcomePrices"] = json!(["0.5", "NaN"]);
        assert!(contract("123", &m).is_none());
        assert!(
            events(
                &json!([{"id":"123","markets":[m,other]}]),
                &plan,
                &mut vec![],
                &mut vec![]
            )
            .is_err()
        );
    }

    #[test]
    fn newsroom_uses_dated_articles_from_the_publisher_only() -> Result<()> {
        assert!(RSS.contains(&("anthropic", "https://www.anthropic.com/news")));
        let article =
            |id: &str, day: &str| json!({"_id":id,"_type":"article","title":id,"publishedOn":day});
        let page = json!({"initialPage":{"posts":[
            article("old", "2025-01-01"), article("invalid", "2025-02-29"),
            article("future", "2999-01-01"), article("new", "2025-01-05"),
            article("new", "2025-01-05"), article("second", "2025-01-04"),
            article("third", "2025-01-03"), article("fourth", "2025-01-02")
        ]}});
        let script = |s: &str| format!("<script>self.__next_f.push({})</script>", json!([1, s]));
        let text = page.to_string();
        let html = script(&text[..12]) + &script(&text[12..]);
        let posts = rss("anthropic", html.as_bytes())?;
        assert_eq!(posts.len(), 4);
        assert_eq!(posts[0]["title"], "new");
        assert_eq!(posts[3]["title"], "fourth");
        assert_eq!(posts[0]["created_utc"], 1736035200);
        Ok(())
    }
    #[test]
    fn changed_or_empty_newsroom_is_reported_as_unavailable() {
        assert!(rss("anthropic", b"<html>Try later</html>").is_err());
        assert!(
            rss(
                "anthropic",
                br#"<script>self.__next_f.push([1,"{\"initialPage\":{\"posts\":[]}}"])</script>"#
            )
            .is_err()
        );
    }
    #[test]
    fn lab_usage_requires_a_lab_count_and_date() -> Result<()> {
        let feed=br#"<rss><channel>
        <item><title>WeChat reaches 2 billion users</title><pubDate>Mon, 15 Dec 2025 11:00:00 GMT</pubDate></item>
        <item><title>OpenAI water usage</title><pubDate>Mon, 15 Dec 2025 11:00:00 GMT</pubDate></item>
        <item><title>Claude serves 5 million users</title></item>
        <item><title>OpenAI cites 10 million weekly users</title><pubDate>Mon, 15 Dec 2025 10:00:00 GMT</pubDate></item>
        <item><title>Gemini serves 2 trillion tokens per day</title><pubDate>Mon, 15 Dec 2025 12:00:00 GMT</pubDate></item>
        </channel></rss>"#;
        let posts = rss("lab-usage", feed)?;
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0]["title"], "Gemini serves 2 trillion tokens per day");
        Ok(())
    }
    #[test]
    fn read_rss() {
        let p=rss("hn",br#"<rss><channel><item><title>Hi &amp; bye</title><pubDate>Mon, 15 Dec 2025 18:30:00 GMT</pubDate></item></channel></rss>"#).unwrap();
        assert_eq!(p[0]["title"], "Hi & bye");
        assert!(p[0]["created_utc"].is_i64())
    }
    #[test]
    fn path() {
        assert_eq!(encode("NG=F"), "NG%3DF");
        assert_eq!(encode("oil & gas"), "oil+%26+gas")
    }
    #[test]
    fn unknown_rss_endpoint_returns_error() {
        let plan = Plan::base_only(None);
        assert!(Job::Rss("nonexistent-feed").endpoint(&plan).is_err());
    }
}
