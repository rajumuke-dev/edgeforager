//! Optional public measurements. Selectors come from the public plan or
//! validated numeric provider IDs only. Never persist wallet or order IDs.
use super::*;
use std::time::Instant;

enum Source<'a> {
    Downloads,
    TechIndex,
    Bls(&'static str),
    Yield(bool),
    Dollar,
    Metal(&'a str),
    Book(&'a V, usize),
    Tape(&'a V),
    Coinbase(bool),
    Curve(&'a V),
    Receipts(u64),
}
impl Source<'_> {
    fn request(&self) -> Result<(&'static str, String, Option<String>)> {
        let (host, path) = match self {
            Self::Downloads => ("huggingface.co","/api/models?pipeline_tag=text-generation&sort=downloads&direction=-1&limit=8&expand=downloads".into()),
            Self::TechIndex => ("query1.finance.yahoo.com","/v8/finance/chart/QQQ?range=5d&interval=1d".into()),
            Self::Bls(id) => ("api.bls.gov", format!("/publicAPI/v1/timeseries/data/{id}")),
            Self::Yield(real) => {
                let kind = if *real { "real_" } else { "" };
                let year = chrono::Utc::now().format("%Y").to_string();
                let path = "/resource-center/data-chart-center/interest-rates/pages/xml";
                let series = format!("daily_treasury_{kind}yield_curve");
                (
                    "home.treasury.gov",
                    format!("{path}?data={series}&field_tdr_date_value={year}"),
                )
            }
            Self::Dollar => (
                "query1.finance.yahoo.com",
                "/v8/finance/chart/DX-Y.NYB?range=5d&interval=1d".into(),
            ),
            Self::Metal(s) => ("api.gold-api.com", format!("/price/{s}")),
            Self::Book(m, i) => {
                let token = m["outcomes"][*i]["token"]
                    .as_str()
                    .context("Missing Polymarket outcome token")?;
                ("clob.polymarket.com", format!("/book?token_id={token}"))
            }
            Self::Tape(m) => {
                let id = m["condition_id"]
                    .as_str()
                    .context("Missing Polymarket condition ID")?;
                (
                    "data-api.polymarket.com",
                    format!("/v2/trades?conditionId={id}&limit=10"),
                )
            }
            Self::Coinbase(book) => {
                let path = if *book {
                    "book?level=2"
                } else {
                    "trades?limit=10"
                };
                (
                    "api.exchange.coinbase.com",
                    format!("/products/ETH-USD/{path}"),
                )
            }
            Self::Curve(q) => {
                let body = base::curve_body(q["b"].as_u64().context("Missing Base block")?);
                return Ok((BASE, "/".into(), Some(body)));
            }
            Self::Receipts(b) => {
                let body = json!({"jsonrpc":"2.0","method":"eth_getBlockReceipts",
                    "id":1,"params":[format!("0x{b:x}")]});
                return Ok((BASE, "/".into(), Some(body.to_string())));
            }
        };
        Ok((host, path, None))
    }
    fn key(&self) -> String {
        match self {
            Self::Downloads => "downloads",
            Self::TechIndex => "tech-index",
            Self::Bls("CUUR0000SA0") => "cpi",
            Self::Bls(_) => "jobs",
            Self::Yield(true) => "real_yield",
            Self::Yield(false) => "nominal_yield",
            Self::Dollar => "dollar",
            Self::Metal(s) => s,
            Self::Book(m, i) => {
                return format!("book_{}_{i}", m["market_id"].as_str().unwrap_or("unknown"));
            }
            Self::Tape(m) => {
                return format!("trades_{}", m["market_id"].as_str().unwrap_or("unknown"));
            }
            Self::Coinbase(true) => "ETH_USD_book",
            Self::Coinbase(false) => "ETH_USD_trades",
            Self::Curve(_) => "curve",
            Self::Receipts(_) => "receipts",
        }
        .to_owned()
    }
    fn parse(&self, bytes: &[u8]) -> Result<V> {
        if let Self::Yield(real) = self {
            return yields(bytes, *real);
        }
        let v: V = serde_json::from_slice(bytes)?;
        match self {
            Self::Yield(_) => unreachable!(),
            Self::TechIndex => price("stocks", "QQQ", &v),
            Self::Downloads => {
                let mut counts = std::collections::BTreeMap::new();
                for item in v
                    .as_array()
                    .context("Expected a model list")?
                    .iter()
                    .take(8)
                {
                    let id = item["id"].as_str().context("Missing public model name")?;
                    let n = item["downloads"]
                        .as_u64()
                        .context("Missing download count")?;
                    ensure!(
                        !id.is_empty()
                            && id.len() <= 160
                            && id
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-._/".contains(&b))
                            && counts.insert(id, n).is_none(),
                        "Invalid or duplicate model name"
                    );
                }
                ensure!(!counts.is_empty(), "Empty download list");
                Ok(
                    json!({"metric":"Top text-generation model downloads over 30 days, not users or token consumption","counts":counts,"untrusted":true}),
                )
            }
            Self::Bls(id) => {
                let series = &v["Results"]["series"][0];
                ensure!(
                    v["status"] == "REQUEST_SUCCEEDED" && series["seriesID"] == *id,
                    "Invalid BLS response"
                );
                let mut points = vec![];
                for r in series["data"].as_array().context("Missing observations")? {
                    if r["period"] == "M13" || r["value"] == "-" {
                        continue;
                    }
                    let day = chrono::NaiveDate::parse_from_str(
                        &format!(
                            "{}-{}-01",
                            r["year"].as_str().unwrap_or(""),
                            r["period"].as_str().unwrap_or("").trim_start_matches('M')
                        ),
                        "%Y-%m-%d",
                    )?;
                    ensure!(day <= chrono::Utc::now().date_naive(), "Future BLS month");
                    points.push((day, positive(&r["value"])?));
                }
                points.sort_by_key(|(d, _)| std::cmp::Reverse(*d));
                ensure!(
                    points.len() >= 2 && points.windows(2).all(|w| w[0].0 != w[1].0),
                    "Missing or repeated BLS month"
                );
                Ok(
                    json!({"series":id,"units":if self.key()=="cpi"{"CPI-U index, unadjusted"}else{"nonfarm payrolls, thousands, seasonally adjusted"},"monthly":points.iter().take(13).map(|(d,x)|json!([d.format("%Y-%m").to_string(),x])).collect::<Vec<_>>(),"publication_time":null}),
                )
            }
            Self::Dollar => {
                let m = &v["chart"]["result"][0]["meta"];
                ensure!(
                    m["symbol"] == "DX-Y.NYB" && m["instrumentType"] == "INDEX",
                    "Wrong dollar index"
                );
                let t = m["regularMarketTime"]
                    .as_i64()
                    .filter(|t| *t > 0 && *t <= now())
                    .context("Dollar index timestamp")?;
                Ok(
                    json!({"symbol":m["symbol"],"observed_ts":t,"price":positive(&m["regularMarketPrice"])?}),
                )
            }
            Self::Metal(s) => {
                ensure!(
                    v["symbol"] == *s && v["currency"] == "USD",
                    "Wrong spot symbol"
                );
                let t = timestamp(&v["updatedAt"]).context("Missing metal time")?;
                ensure!(t > 0 && t <= now(), "Invalid metal time");
                Ok(
                    json!({"spot_usd":positive(&v["price"])?,"observed_ts":t,"basis":"spot, not a futures settlement"}),
                )
            }
            Self::Book(m, i) => {
                ensure!(
                    v["asset_id"] == m["outcomes"][*i]["token"] && v["market"] == m["condition_id"],
                    "Wrong book"
                );
                let ms = digits(&v["timestamp"], 16)
                    .context("Missing book time")?
                    .parse::<i64>()?;
                ensure!(ms > 0 && ms / 1000 <= now(), "Invalid book time");
                let mut d = depth(&v, true)?;
                d["observed_ms"] = json!(ms);
                d["outcome_id"] = v["asset_id"].clone();
                Ok(d)
            }
            Self::Coinbase(true) => {
                let mut d = depth(&v, false)?;
                let t = timestamp(&v["time"]).context("No reference time")?;
                ensure!(
                    t > 0 && t <= now() && v["auction_mode"] != true,
                    "Invalid reference"
                );
                d["observed_ts"] = json!(t);
                Ok(d)
            }
            Self::Tape(m) => trades(&v["data"], Some(m)),
            Self::Coinbase(false) => trades(&v, None),
            Self::Receipts(b) => receipts(&v["result"], *b),
            Self::Curve(q) => {
                let extra = base::decode(&v, q["b"].as_u64())?;
                ensure!(
                    extra["t"] == q["t"]
                        && extra["base"] == q["base"]
                        && base::POOLS.iter().all(|(k, _)| extra[k][0] == q[k][0]),
                    "Pool state changed"
                );
                let mut result = json!({});
                for (pool, _) in base::POOLS {
                    let a = &extra[pool];
                    result[pool] =
                        json!({"0.02":{"buy":a[1],"sell":a[2]},"0.35":{"buy":a[3],"sell":a[4]}});
                }
                Ok(
                    json!({"block":q["b"],"units":"micro-USDC before gas per indicated WETH size","pools":result}),
                )
            }
        }
    }
}
fn positive(v: &V) -> Result<f64> {
    numeric(v)
        .filter(|p| *p > 0.)
        .context("Invalid size or price")
}
fn yields(bytes: &[u8], real: bool) -> Result<V> {
    let doc = roxmltree::Document::parse(std::str::from_utf8(bytes)?)?;
    let mut rows = std::collections::BTreeMap::new();
    for n in doc.descendants().filter(|n| n.has_tag_name("properties")) {
        let get = |key: &str| {
            n.children()
                .find(|x| x.has_tag_name(key))
                .and_then(|x| x.text())
        };
        let day = chrono::NaiveDate::parse_from_str(
            get("NEW_DATE")
                .context("No rate date")?
                .get(..10)
                .context("Bad date")?,
            "%Y-%m-%d",
        )?;
        let Some(value) = get(if real { "TC_10YEAR" } else { "BC_10YEAR" }) else {
            continue;
        };
        let rate = value.parse::<f64>()?;
        ensure!(
            rate.is_finite()
                && day <= chrono::Utc::now().date_naive()
                && rows.insert(day, rate).is_none(),
            "Invalid yield"
        );
    }
    ensure!(!rows.is_empty(), "No Treasury observations");
    Ok(
        json!({"ten_year_percent":rows.iter().rev().take(5).map(|(d,r)|json!([d.to_string(),r])).collect::<Vec<_>>() }),
    )
}

fn depth(v: &V, event: bool) -> Result<V> {
    let side = |key: &str, descending: bool| -> Result<Vec<[f64; 2]>> {
        let mut rows = vec![];
        for x in v[key].as_array().context("Missing side")? {
            let (p, s) = if event {
                (positive(&x["price"])?, positive(&x["size"])?)
            } else {
                (positive(&x[0])?, positive(&x[1])?)
            };
            ensure!(!event || p <= 1., "Invalid probability");
            rows.push([p, s]);
        }
        rows.sort_by(|a, b| a[0].total_cmp(&b[0]));
        if descending {
            rows.reverse()
        }
        rows.truncate(10);
        Ok(rows)
    };
    let bids = side("bids", true)?;
    let asks = side("asks", false)?;
    let spread = bids.first().zip(asks.first()).map(|(b, a)| a[0] - b[0]);
    ensure!(spread.is_none_or(|s| s >= 0.), "Crossed book");
    Ok(json!({"bids":bids,"asks":asks,"spread":spread,"two_sided":spread.is_some()}))
}
fn trades(v: &V, m: Option<&V>) -> Result<V> {
    let mut rows = vec![];
    for r in v.as_array().context("Missing trades")?.iter().take(10) {
        let (time, idx) = if let Some(m) = m {
            let i = r["outcome_index"]
                .as_u64()
                .filter(|i| *i <= 1)
                .context("Outcome")? as usize;
            ensure!(
                r["condition_id"] == m["condition_id"]
                    && r["token_id"] == m["outcomes"][i]["token"]
                    && probability(&r["price"]).is_some(),
                "Wrong trade"
            );
            (r["timestamp"].as_i64(), Some(i))
        } else {
            (timestamp(&r["time"]), None)
        };
        let t = time
            .filter(|t| *t > 0 && *t <= now())
            .context("Trade time")?;
        rows.push(json!({"ts":t,"outcome":idx,"price":positive(&r["price"])?,"size":positive(&r["size"])?}));
    }
    Ok(json!({"recent":rows}))
}
fn receipts(v: &V, b: u64) -> Result<V> {
    let rows = v
        .as_array()
        .filter(|v| !v.is_empty())
        .context("Empty block")?;
    let hash = rows[0]["blockHash"]
        .as_str()
        .filter(|s| {
            s.len() == 66
                && s.strip_prefix("0x")
                    .is_some_and(|v| v.bytes().all(|c| c.is_ascii_hexdigit()))
        })
        .context("Missing block hash")?;
    let mut failed = 0;
    let mut indices = std::collections::HashSet::new();
    for r in rows {
        ensure!(
            r["blockNumber"] == format!("0x{b:x}")
                && r["blockHash"] == hash
                && matches!(r["status"].as_str(), Some("0x0" | "0x1")),
            "Receipt mismatch"
        );
        let index = usize::from_str_radix(
            r["transactionIndex"]
                .as_str()
                .and_then(|s| s.strip_prefix("0x"))
                .context("Missing transaction index")?,
            16,
        )?;
        ensure!(
            index < rows.len() && indices.insert(index),
            "Inconsistent receipt set"
        );
        failed += usize::from(r["status"] == "0x0");
    }
    Ok(
        json!({"block":b,"hash":hash,"transactions":rows.len(),"failed":failed,"scope":"Entire block. Route-specific failures and inclusion latency unknown."}),
    )
}
fn run(
    config: &Arc<ClientConfig>,
    jobs: Vec<Source>,
    out: &mut V,
    writes: &mut Vec<Vec<u8>>,
    errors: &mut Vec<String>,
) -> Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    let results: Vec<_> = rayon::ThreadPoolBuilder::new()
        .num_threads(5)
        .build()?
        .install(|| {
            jobs.par_iter()
                .map(|job| {
                    let mut buf = vec![];
                    let start = Instant::now();
                    let (host, data) = match job.request() {
                        Ok((host, path, body)) => (
                            host,
                            exchange(config, host, &request(host, &path, body), &mut buf),
                        ),
                        Err(err) => ("unknown", Err(err)),
                    };
                    let (ms, received) = (
                        start.elapsed().as_millis(),
                        chrono::Utc::now().timestamp_millis(),
                    );
                    let parsed = data.and_then(|v| job.parse(&v));
                    (job.key(), host, ms, received, buf, parsed)
                })
                .collect()
        });
    for (key, host, ms, received, buf, r) in results {
        if !buf.is_empty() {
            writes.push(buf)
        }
        match r {
            Ok(v) => out[&key] = json!({"source":host,"received_ms":received,"rpc_ms":ms,"data":v}),
            Err(e) => {
                eprintln!("{key}: {e}");
                errors.push(format!("{host}/{key}"))
            }
        }
    }
    Ok(())
}
pub(super) fn collect(
    config: &Arc<ClientConfig>,
    p: &Plan,
    prices: &[V],
    writes: &mut Vec<Vec<u8>>,
    errors: &mut Vec<String>,
) -> Result<V> {
    let mut out = json!({});
    let mut jobs = vec![];
    for extra in &p.extras {
        match extra.as_str() {
            "downloads" => jobs.push(Source::Downloads),
            "tech-index" => jobs.push(Source::TechIndex),
            "releases" => jobs.extend([Source::Bls("CUUR0000SA0"), Source::Bls("CES0000000001")]),
            "macro" => jobs.extend([Source::Yield(true), Source::Yield(false), Source::Dollar]),
            "books" => {
                let markets: Vec<_> = prices
                    .iter()
                    .filter(|r| r["venue"] == "polymarket")
                    .collect();
                if markets.is_empty() || markets.len() > 8 {
                    errors.push("Polymarket depth covers up to eight markets".into())
                }
                for m in markets.into_iter().take(8) {
                    if m["condition_id"].is_null() {
                        errors.push("Missing Polymarket condition ID".into());
                        continue;
                    }
                    jobs.extend([Source::Book(m, 0), Source::Book(m, 1), Source::Tape(m)]);
                }
            }
            "reference" => {
                if p.base {
                    jobs.extend([Source::Coinbase(true), Source::Coinbase(false)])
                }
                for (sym, code) in [("GC=F", "XAU"), ("SI=F", "XAG")] {
                    if p.commodities.iter().any(|s| s == sym) {
                        jobs.push(Source::Metal(code))
                    }
                }
            }
            _ => {}
        }
    }
    run(config, jobs, &mut out, writes, errors)?;
    Ok(out)
}
pub(super) fn execution(
    config: &Arc<ClientConfig>,
    raw: &V,
    out: &mut V,
    writes: &mut Vec<Vec<u8>>,
    errors: &mut Vec<String>,
) -> Result<()> {
    run(
        config,
        vec![
            Source::Curve(raw),
            Source::Receipts(raw["b"].as_u64().context("Missing block")?),
        ],
        out,
        writes,
        errors,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn downloads_are_bounded_public_counts() -> Result<()> {
        let d = Source::Downloads
            .parse(br#"[{"id":"lab/one","downloads":123,"other":"do not persist"}]"#)?;
        assert_eq!(d["counts"], json!({"lab/one":123}));
        assert!(!d.to_string().contains("do not persist"));
        assert!(
            Source::Downloads
                .parse(br#"[{"id":"example","downloads":-3}]"#)
                .is_err()
        );
        assert!(
            Source::Downloads
                .parse(br#"[{"id":"example","downloads":2},{"id":"example","downloads":1}]"#)
                .is_err()
        );
        Ok(())
    }
    #[test]
    fn reject_crossed_books_and_sort_depth() -> Result<()> {
        let mut data = json!({"bids":[["1","3"],["2","5"]],"asks":[["4","6"],["3","2"]]});
        let d = depth(&data, false)?;
        assert_eq!(d["spread"], 1.);
        assert_eq!(d["bids"][0][0], 2.);
        data["asks"][0][0] = json!("1.5");
        assert!(depth(&data, false).is_err());
        Ok(())
    }
    #[test]
    fn bls_missing_observation_is_not_zero() -> Result<()> {
        let src = Source::Bls("CUUR0000SA0");
        let data=br#"{"status":"REQUEST_SUCCEEDED","Results":{"series":[{"seriesID":"CUUR0000SA0","data":[{"year":"2025","period":"M09","value":"320"},{"year":"2025","period":"M10","value":"-"},{"year":"2025","period":"M11","value":"321"}]}]}}"#;
        let d = src.parse(data)?;
        assert_eq!(d["monthly"], json!([["2025-11", 321.], ["2025-09", 320.]]));
        assert!(Source::Bls("CES0000000001").parse(data).is_err());
        Ok(())
    }
    #[test]
    fn no_wallet_data_or_cross_block_receipts() -> Result<()> {
        let r = json!({"transactionIndex":"0x0","blockHash":format!("0x{}","a".repeat(64)),"blockNumber":"0x8","status":"0x0","from":"secret"});
        assert!(receipts(&json!([r]), 9).is_err());
        assert!(receipts(&json!([r, r]), 8).is_err());
        let d = receipts(&json!([r]), 8)?;
        assert_eq!(d["failed"], 1);
        assert!(!d.to_string().contains("secret"));
        Ok(())
    }
    #[test]
    fn no_unrelated_trades_or_actors() -> Result<()> {
        let m = json!({"condition_id":"c","outcomes":[{"token":"one"},{"token":"two"}]});
        let mut v = json!([{"token_id":"two","outcome_index":0,"condition_id":"c","timestamp":10,"price":"0.1","size":100,"address":"secret"}]);
        assert!(trades(&v, Some(&m)).is_err());
        v[0]["outcome_index"] = json!(1);
        assert!(!trades(&v, Some(&m))?.to_string().contains("secret"));
        Ok(())
    }
}
