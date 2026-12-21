//! A bounded, point-in-time projection for local live analysis. Never mount the
//! host archive or send a guest query back to the collector.
use super::{market::round, replay::quote_history};
use anyhow::{Context, Result, ensure};
use clap::Parser;
#[cfg(test)]
use rusqlite::Connection;
use serde_json::{Value as V, json};
use std::{fs, path::Path};

fn timestamp(v: &V) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|d| d.timestamp())
}

fn quotes(end: i64, block: u64) -> Result<Vec<V>> {
    let mut out = Vec::new();
    for row in quote_history(end)?
        .into_iter()
        .rev()
        .filter(|r| r.quote.b < block)
        .take(16384)
    {
        let q = &row.quote;
        let mut v = json!({"ts":q.t,"seen":row.seen,"block":q.b,"follow_only":row.follow,"source":"base-dex"});
        for (i, key) in ["0.07", "0.70"].iter().enumerate() {
            let route = q.best(i);
            let leg = q.leg(route, i);
            v[key] = json!({"buy":leg["buy_pool"],"sell":leg["sell_pool"],"net_bps":round(q.bps(route,i),6),"before_gas_bps":leg["before_gas_bps"],"spot_gap_bps":leg["spot_gap_bps"]});
        }
        out.push(v);
    }
    Ok(out)
}

fn news(path: &Path, asset: &str, end: i64) -> Result<Vec<V>> {
    news_rows(path, asset, end, None)
}

// Local-only context between public RSS polls. Preserve original first-seen
// times, restrict by the active plan and never revive superseded versions.
pub(crate) fn cached_news(b: &V, rss: &[String]) -> Result<Vec<V>> {
    let end = timestamp(&b["observed_utc"])
        .context("Missing observation time")?
        .min(timestamp(&b["first_seen_utc"]).context("Missing import time")?);
    news_rows(
        &crate::state().join("news.sqlite3"),
        b["asset_class"].as_str().context("No asset class")?,
        end,
        Some(rss),
    )
}

fn news_rows(path: &Path, asset: &str, end: i64, rss: Option<&[String]>) -> Result<Vec<V>> {
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    let db = crate::db_open_readonly(path)?;
    // Select the last known version *before* screening, so that a withdrawal
    // cannot resurrect an earlier headline.
    let mut stmt = db.prepare(
        "SELECT n.version,n.seen,n.payload FROM news n
        WHERE n.asset=?1 AND n.seen>0 AND n.seen<?2 AND NOT EXISTS (
          SELECT 1 FROM news newer WHERE newer.asset=n.asset AND newer.source=n.source
          AND newer.item=n.item AND newer.version>n.version AND newer.seen<?2)
        ORDER BY n.seen DESC,n.version DESC LIMIT 512",
    )?;
    let mut rows = stmt.query((asset, end))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let seen: i64 = row.get(1)?;
        let v: V = serde_json::from_str(&row.get::<_, String>(2)?)?;
        if v["quarantined"] != false
            || v["triage"]["flagged_hostile"] == true
            || (asset == "crypto" && v["triage"]["flagged_hostile"] != false)
            || !v["published_ts"]
                .as_i64()
                .is_some_and(|t| t > 0 && t <= seen)
        {
            continue;
        }
        if let Some(selected) = rss {
            if !selected.iter().any(|p| v["platform"] == *p)
                || v["triage"]["flagged_hostile"] != false
            {
                continue;
            }
            let max_days = if matches!(v["platform"].as_str(), Some("coreweave" | "oracle")) {
                45
            } else {
                7
            };
            if v["published_ts"]
                .as_i64()
                .is_none_or(|t| t < end - max_days * 86400)
            {
                continue;
            }
            out.push(json!({"first_seen_ts":seen,"published_ts":v["published_ts"],"version":row.get::<_,i64>(0)?,
                "platform":v["platform"],"source":v["source"],"id":v["id"],"title":v["title"],"quarantined":false,"cached":true,"untrusted":true}));
            continue;
        }
        out.push(json!({"ts":seen,"published_ts":v["published_ts"],"version":row.get::<_,i64>(0)?,
            "source":v["source"],"id":v["id"],"title":v["title"],"excerpt":v["excerpt"],"untrusted":true}));
    }
    Ok(out)
}

fn samples(dir: &Path, asset: &str, end: i64, measurements: bool) -> Result<Vec<V>> {
    let mut paths = vec![];
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|s| s.ends_with(".json") && s.starts_with(&format!("{asset}-rust-")))
        {
            paths.push((entry.metadata()?.modified()?, entry.path()));
        }
    }
    paths.sort_unstable();
    let mut out = Vec::new();
    for (_, path) in paths.into_iter().rev().take(512) {
        let b = crate::read_json(path)?;
        let Some(seen) = timestamp(&b["first_seen_utc"]).filter(|t| *t > 0 && *t < end) else {
            continue;
        };
        if b["asset_class"] != asset
            || b["source_mode"] != "live-openshell-a"
            || b["request_descriptor"]["quotes_only"] != false
            || !timestamp(&b["observed_utc"]).is_some_and(|t| t > 0 && t <= seen)
        {
            continue;
        }
        if measurements {
            for (key, record) in b["supplement"].as_object().into_iter().flatten() {
                if record["cached"] == true
                    || !record["received_ms"]
                        .as_i64()
                        .is_some_and(|ms| ms > 0 && ms / 1000 <= seen)
                {
                    continue;
                }
                out.push(json!({"ts":seen,"source":record["source"],"key":key,"received_ms":record["received_ms"],"data":record["data"],"snapshot_id":b["snapshot_id"]}));
                if out.len() == 4096 {
                    return Ok(out);
                }
            }
            continue;
        }
        for r in b["instruments"].as_array().into_iter().flatten() {
            if !r["price"].is_number()
                || !r["symbol"].is_string()
                || (!r["observed_ts"].is_null()
                    && !r["observed_ts"]
                        .as_i64()
                        .is_some_and(|t| t > 0 && t <= seen))
            {
                continue;
            }
            out.push(json!({"ts":seen,"observed_ts":r["observed_ts"],"source":r["venue"],"symbol":r["symbol"],
                "price":r["price"],"currency":r["currency"],"outcome":r["outcome_name"],
                "market_id":r["market_id"],"outcomes":r["outcomes"],"spread":r["spread"],
                "end_ts":r["end_ts"],"metadata_updated_ts":r["metadata_updated_ts"],"rules_sha256":r["rules_sha256"],"snapshot_id":b["snapshot_id"]}));
            if out.len() == 4096 {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub(crate) fn build(b: &V, outcomes: &V) -> Result<V> {
    ensure!(
        b["source_mode"] == "live-openshell-a",
        "Expected live evidence"
    );
    let end = timestamp(&b["observed_utc"])
        .context("Missing observation cutoff")?
        .min(timestamp(&b["first_seen_utc"]).context("Missing import cutoff")?);
    let asset = b["asset_class"].as_str().context("Missing market")?;
    let mut settled_outcomes = Vec::new();
    for r in outcomes.as_array().into_iter().flatten() {
        if let Some(t) = timestamp(&r["settled_utc"]).filter(|t| *t < end) {
            let mut row = r.clone();
            row["ts"] = json!(t);
            row["source"] = json!("settlements");
            settled_outcomes.push(row);
        }
    }
    let mut view = json!({"before":end,"outcomes":settled_outcomes});
    let mut add = |name: &str, result: Result<Vec<V>>| match result {
        Ok(mut rows) => {
            rows.sort_by_key(|v| std::cmp::Reverse(v["ts"].as_i64()));
            view[name] = V::Array(rows)
        }
        Err(err) => eprintln!("Local {name} history unavailable: {err:#}"),
    };
    if let Some(block) = b["raw_quotes"]["b"].as_u64() {
        add("quotes", quotes(end, block));
    }
    if asset != "crypto" {
        add(
            "prices",
            samples(&crate::state().join("staged"), asset, end, false),
        );
    }
    if b["supplement"].is_object() {
        add(
            "measurements",
            samples(&crate::state().join("staged"), asset, end, true),
        );
    }
    add(
        "news",
        news(&crate::state().join("news.sqlite3"), asset, end),
    );
    Ok(view)
}

#[derive(Parser)]
#[command(name = "history")]
struct Search {
    #[arg(value_parser=["quotes","news","prices","measurements","outcomes"])]
    kind: String,
    #[arg(default_value = "")]
    term: String,
    #[arg(long)]
    source: Option<String>,
    #[arg(long)]
    since: Option<i64>,
    #[arg(long)]
    before: Option<i64>,
    #[arg(long)]
    scheduled_only: bool,
    #[arg(long, value_parser=["0.07","0.70"],requires="min_net_bps")]
    size: Option<String>,
    #[arg(long, requires = "size", allow_negative_numbers = true)]
    min_net_bps: Option<f64>,
    #[arg(long, default_value_t=5,value_parser=clap::value_parser!(u32).range(1..=10))]
    limit: u32,
}

pub(crate) fn search(view: &V, args: &[String]) -> Result<V> {
    let q = Search::try_parse_from(args)?;
    ensure!(q.term.len() <= 128, "Use a short literal search term");
    ensure!(
        q.kind == "quotes" || !(q.scheduled_only || q.size.is_some()),
        "Quote filters require quotes"
    );
    ensure!(
        q.min_net_bps.is_none_or(f64::is_finite),
        "Use a finite spread"
    );
    let term = q.term.to_lowercase();
    let cutoff = view["before"].as_i64().context("History unavailable")?;
    let end = q.before.unwrap_or(cutoff).min(cutoff);
    let start = q.since.unwrap_or(0);
    let rows = view[&q.kind]
        .as_array()
        .context("History unavailable for this market")?;
    let mut matches = 0usize;
    // The response is paged by recency. Preserve the distribution over the
    // entire filtered set so the newest two rows cannot stand in for all hits.
    let mut routes =
        std::collections::BTreeMap::<&str, std::collections::BTreeMap<String, usize>>::new();
    let mut hits = vec![];
    for row in rows {
        if row["ts"]
            .as_i64()
            .is_some_and(|t| (start..end).contains(&t))
            && (!q.scheduled_only || row["follow_only"] == false)
            && q.size
                .as_ref()
                .zip(q.min_net_bps)
                .is_none_or(|(key, min)| row[key]["net_bps"].as_f64().is_some_and(|bps| bps >= min))
            && q.source.as_ref().is_none_or(|s| row["source"] == *s)
            && (term.is_empty() || row.to_string().to_lowercase().contains(&term))
        {
            matches += 1;
            if q.kind == "quotes" {
                for size in ["0.07", "0.70"] {
                    if q.size.as_deref().is_some_and(|s| s != size) {
                        continue;
                    }
                    if let (Some(buy), Some(sell)) =
                        (row[size]["buy"].as_str(), row[size]["sell"].as_str())
                    {
                        *routes
                            .entry(size)
                            .or_default()
                            .entry(format!("{buy}->{sell}"))
                            .or_default() += 1;
                    }
                }
            }
            if hits.len() < q.limit as usize {
                hits.push(row);
            }
        }
    }
    let mut result = json!({"kind":q.kind,"untrusted":true,"before":end,"coverage_rows":rows.len(),
        "latest_ts":rows.first().map(|r|&r["ts"]),"earliest_ts":rows.last().map(|r|&r["ts"]),
        "matches":matches,"returned":hits.len(),"omitted":matches-hits.len(),"rows":hits,
        "coverage":"Newest matches only. Missing records are unknown."});
    if q.kind == "quotes" {
        result["best_route_counts_all_matches"] = json!(routes);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(view: &V, args: &[&str]) -> Result<V> {
        search(
            view,
            &std::iter::once("history")
                .chain(args.iter().copied())
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    }
    #[test]
    fn route_counts_cover_matching_quotes_beyond_the_display_limit() -> Result<()> {
        let view = json!({"before":100,"quotes":[
            {"ts":90,"0.07":{"buy":"P1","sell":"U1","net_bps":1.5},"follow_only":false},
            {"ts":80,"0.07":{"buy":"P1","sell":"U1","net_bps":0.4},"follow_only":false},
            {"ts":70,"0.07":{"buy":"U5","sell":"P1","net_bps":1.0},"follow_only":false},
            {"ts":60,"0.07":{"buy":"P5","sell":"U1","net_bps":-1.0},"follow_only":false}]});
        let v = query(
            &view,
            &[
                "quotes",
                "--size",
                "0.07",
                "--min-net-bps",
                "0",
                "--limit",
                "2",
            ],
        )?;
        assert_eq!(v["matches"], 3);
        assert_eq!(v["returned"], 2);
        assert_eq!(v["omitted"], 1);
        assert_eq!(
            v["best_route_counts_all_matches"],
            json!({"0.07":{"P1->U1":2,"U5->P1":1}})
        );
        Ok(())
    }

    #[test]
    fn scheduled_gaps_exclude_selective_followups() -> Result<()> {
        let view = json!({"before":100,"quotes":[
            {"ts":90,"0.07":{"net_bps":1.5},"follow_only":false},
            {"ts":80,"0.07":{"net_bps":3.0},"follow_only":true},
            {"ts":70,"0.07":{"net_bps":-1.0},"follow_only":false}]});
        let hits = query(
            &view,
            &[
                "quotes",
                "--scheduled-only",
                "--size",
                "0.07",
                "--min-net-bps",
                "0",
            ],
        )?;
        assert_eq!(hits["matches"], 1);
        assert_eq!(hits["rows"][0]["ts"], 90);
        assert!(query(&view, &["quotes", "--min-net-bps", "1"]).is_err());
        Ok(())
    }
    #[test]
    fn literal_search_is_bounded_by_the_host_cutoff() -> Result<()> {
        let v = json!({"before":120,"prices":[{"ts":120,"symbol":"XYZ","source":"x"},
            {"ts":119,"symbol":"XYZ","source":"y"},{"ts":102,"symbol":"XYZ","source":"x"},
            {"ts":98,"symbol":"ABC","source":"x"}]});
        let r = query(&v, &["prices", "xyz", "--limit", "1", "--before", "500"])?;
        assert_eq!(r["matches"], 2);
        assert_eq!(r["rows"].as_array().unwrap().len(), 1);
        assert_eq!(r["before"], 120);
        let r = query(&v, &["prices", "--source", "x", "--since", "100"])?;
        assert_eq!(r["rows"][0]["ts"], 102);
        assert_eq!(query(&v, &["prices", ".*"])?["matches"], 0);
        assert!(query(&v, &["prices", "--limit", "11"]).is_err());
        assert!(query(&v, &["../../private"]).is_err());
        assert!(query(&v, &["news"]).is_err());
        Ok(())
    }
    #[test]
    fn withdrawals_and_late_or_unscreened_text_stay_out() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("news.sqlite3");
        let db = Connection::open(&path)?;
        db.execute_batch("CREATE TABLE news(version INTEGER PRIMARY KEY,asset TEXT,source TEXT,item TEXT,seen INTEGER,payload TEXT);")?;
        for (id, seen, title, blocked, screened) in [
            ("1", 90, "first", false, true),
            ("1", 95, "update", false, true),
            ("2", 96, "no classifier", false, false),
            ("1", 100, "withdrawn", true, true),
            ("3", 101, "late", false, true),
        ] {
            let r = json!({"id":id,"source":"hn","published_ts":80,"title":title,"quarantined":blocked,
                "triage":if screened{json!({"flagged_hostile":false})}else{V::Null},"secret":"canary"});
            db.execute(
                "INSERT INTO news(asset,source,item,seen,payload) VALUES('crypto','hn',?,?,?)",
                (id, seen, r.to_string()),
            )?;
        }
        let visible = news(&path, "crypto", 100)?;
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0]["title"], "update");
        assert!(visible[0].get("secret").is_none());
        assert!(news(&path, "crypto", 101)?.is_empty());
        assert!(news(&path, "stocks", 110)?.is_empty());
        Ok(())
    }

    #[test]
    fn price_history_keeps_only_previous_public_fields() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        for (i, seen) in [93, 100, 101].into_iter().enumerate() {
            let ts = chrono::DateTime::from_timestamp(seen, 0)
                .unwrap()
                .to_rfc3339();
            crate::save_json(
                tmp.path().join(format!("stocks-rust-{i}.json")),
                &json!({"first_seen_utc":ts,"observed_utc":ts,"asset_class":"stocks","source_mode":"live-openshell-a",
                    "supplement":{"book":{"received_ms":92000,"data":{"spread":0.1}},
                    "future":{"received_ms":105000},"reused":{"received_ms":92000,"cached":true}},
                    "request_descriptor":{"quotes_only":false},"instruments":[
                    {"symbol":"XYZ","price":42,"venue":"x","observed_ts":90,"secret":"canary"},
                    {"symbol":"ABC","price":50,"observed_ts":120}]}),
            )?;
        }
        let history = samples(tmp.path(), "stocks", 100, true)?;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0]["key"], "book");
        let rows = samples(tmp.path(), "stocks", 100, false)?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["symbol"], "XYZ");
        assert!(rows[0].get("secret").is_none());
        Ok(())
    }
}

#[test]
fn quiet_poll_only_uses_selected_screened_pre_cutoff_headlines() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("news.sqlite3");
    let db = Connection::open(&path)?;
    db.execute_batch("CREATE TABLE news(version INTEGER PRIMARY KEY,asset TEXT,source TEXT,item TEXT,seen INTEGER,payload TEXT);")?;
    for (id, platform, seen, blocked) in [
        (1, "oracle", 91, false),
        (1, "oracle", 99, true),
        (2, "coreweave", 90, false),
        (3, "oracle", 95, false),
        (4, "oracle", 100, false),
    ] {
        let p = json!({"id":id,"platform":platform,"published_ts":80,"title":"news","quarantined":blocked,"triage":{"flagged_hostile":false}});
        db.execute(
            "INSERT INTO news(asset,source,item,seen,payload) VALUES('stocks','issuer',?,?,?)",
            (id, seen, p.to_string()),
        )?;
    }
    let items = news_rows(&path, "stocks", 100, Some(&["oracle".into()]))?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], 3);
    assert_eq!(items[0]["first_seen_ts"], 95);
    assert_eq!(items[0]["cached"], true);
    Ok(())
}
