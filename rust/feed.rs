//! Public network worker. Fixed destinations, no redirects, bounded reads.
//! Hash the exact buffers passed to TLS, in plan order even for parallel GETs.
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
    net::TcpStream,
    sync::Arc,
    time::Duration,
};
const MAX: usize = 4_194_304;
pub const BASE: &str = "mainnet.base.org";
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
    format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Mozilla/5.0 EdgeForager/0.2\r\nAccept: */*\r\nConnection: close\r\n{headers}\r\n{content}").into_bytes()
}
pub fn base_request(block: Option<u64>) -> Vec<u8> {
    request(BASE, "/", Some(base::body(block)))
}
fn exchange(
    config: &Arc<ClientConfig>,
    host: &'static str,
    req: &[u8],
    written: &mut Vec<u8>,
) -> Result<Vec<u8>> {
    let socket = TcpStream::connect((host, 443))?;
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
    let mut input = BufReader::new(stream.take((MAX + 32768) as u64));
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
    if header("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case(b"chunked")) {
        chunked_transfer::Decoder::new(input)
            .take(MAX as u64 + 1)
            .read_to_end(&mut out)?;
        ensure!(out.len() <= MAX, "Oversized HTTP body");
    } else {
        let len =
            std::str::from_utf8(header("content-length").context("Missing response length")?)?
                .parse::<usize>()?;
        ensure!(len <= MAX, "Oversized HTTP body");
        out.resize(len, 0);
        input.read_exact(&mut out)?;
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
    fn endpoint(&self, p: &Plan) -> (&'static str, String) {
        match self {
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
                let (host, path) = RSS.iter().find(|r| r.0 == *id).unwrap().1[8..]
                    .split_once('/')
                    .unwrap();
                (host, format!("/{path}"))
            }
        }
    }
}
fn first(v: &V) -> V {
    if let Some(s) = v.as_str() {
        serde_json::from_str::<V>(s).unwrap_or_default()[0].clone()
    } else {
        v[0].clone()
    }
}
fn round(n: f64, m: f64) -> f64 {
    (n * m).round_ties_even() / m
}
fn price(ac: &str, sym: &str, v: &V) -> Result<V> {
    let row = &v["chart"]["result"][0];
    let m = &row["meta"];
    let price = m["regularMarketPrice"].as_f64().context("Missing price")?;
    let prev = m["chartPreviousClose"].as_f64().unwrap_or(price);
    ensure!(
        price > 0.
            && prev > 0.
            && m["symbol"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(sym)),
        "Wrong instrument or price"
    );
    let closes: Vec<_> = row["indicators"]["quote"][0]["close"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(V::as_f64)
        .collect();
    let venue = if ac == "stocks" {
        "equities-public"
    } else {
        "futures-energy"
    };
    Ok(
        json!({"asset_class":ac,"venue":venue,"symbol":sym,"name":sym,"price":round(price,1e4),"prev_close":round(prev,1e4),"change_pct":round((price-prev)*100./prev,1e3),"range_5d_low":closes.iter().copied().reduce(f64::min).unwrap_or(price),"range_5d_high":closes.iter().copied().reduce(f64::max).unwrap_or(price),"currency":m["currency"],"observed_ts":m["regularMarketTime"]}),
    )
}
fn rss(id: &str, bytes: &[u8]) -> Result<Vec<V>> {
    let doc = roxmltree::Document::parse_with_options(
        std::str::from_utf8(bytes)?,
        roxmltree::ParsingOptions {
            nodes_limit: 30000,
            ..Default::default()
        },
    )?;
    let mut posts = vec![];
    for node in doc
        .descendants()
        .filter(|n| n.has_tag_name("item"))
        .take(12)
    {
        let get = |key: &str| {
            node.children()
                .find(|n| n.has_tag_name(key))
                .and_then(|n| n.text())
                .unwrap_or("")
        };
        let guid = [get("guid"), get("link"), get("title")]
            .into_iter()
            .find(|s| !s.is_empty())
            .context("RSS item without identity")?;
        let time = chrono::DateTime::parse_from_rfc2822(get("pubDate"))
            .ok()
            .map(|d| d.timestamp());
        posts.push(json!({"id":digest(guid),"platform":id,"title":get("title"),"excerpt":get("description"),"created_utc":time}));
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
        Job::Events => {
            for ev in v
                .as_array()
                .context("Invalid events")?
                .iter()
                .take(p.event_limit)
            {
                let id = ev["id"].as_str().unwrap_or("");
                if id.is_empty()
                    || !id.bytes().all(|b| b.is_ascii_digit())
                    || (!p.event_ids.is_empty() && !p.event_ids.iter().any(|i| i == id))
                {
                    continue;
                }
                let m = &ev["markets"][0];
                let px = first(&m["outcomePrices"]);
                let px = px
                    .as_f64()
                    .or_else(|| px.as_str()?.parse().ok())
                    .filter(|n| (0.0..=1.0).contains(n));
                prices.push(json!({"asset_class":"prediction-markets","venue":"polymarket","symbol":format!("POLY-{id}"),"name":"Prediction market","market_id":m["id"],"outcome_id":first(&m["clobTokenIds"]),"outcome_name":first(&m["outcomes"]),"price":px,"prev_close":null,"change_pct":0,"volume_usd":ev["volume"].as_f64().unwrap_or(0.),"liquidity_usd":ev["liquidity"].as_f64().unwrap_or(0.),"currency":"PROB","observed_ts":null}));
                let time = ev["createdAt"]
                    .as_str()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.timestamp());
                posts.push(json!({"id":format!("poly-{id}"),"platform":"polymarket","title":ev["title"],"excerpt":ev["description"],"created_utc":time,"num_comments":ev["commentCount"]}));
            }
        }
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
pub fn worker(p: &Plan, id: &str) -> Result<V> {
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
    let results: Vec<_> = rayon::ThreadPoolBuilder::new()
        .num_threads(5)
        .build()?
        .install(|| {
            jobs.par_iter()
                .map(|j| {
                    let (host, path) = j.endpoint(p);
                    let mut written = vec![];
                    let response =
                        exchange(&config, host, &request(host, &path, None), &mut written);
                    (host, written, response)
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
            errors.push(host)
        }
    }
    let mut raw = V::Null;
    if p.base {
        let mut buf = vec![];
        let bytes = exchange(&config, BASE, &base_request(p.pinned), &mut buf)?;
        raw = base::decode(&serde_json::from_slice(&bytes)?, p.pinned)?;
        writes.push(buf);
    }
    let sent = writes.concat();
    let mut capture = json!({"source":"rustls.write_all","capture_id":id,"captured_bytes":sent.len(),"request_count":writes.len(),"request_sha256":digest(sent)});
    if p.base {
        capture["endpoint"] = json!("https://mainnet.base.org/");
        capture["body_sha256"] = json!(digest(base::body(p.pinned)))
    }
    Ok(
        json!({"asset_class":p.asset(),"instruments":prices,"posts":posts,"status":status,"quotes":raw,"errors":errors,"collected_ts":now(),"request_capture":capture}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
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
}
