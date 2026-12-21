//! Time-bounded replay of public Base quotes and versioned public news.
use super::market::{Quote, round, size_index};
use anyhow::{Result, ensure};
use chrono::DateTime;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
use unicode_casefold::UnicodeCaseFold;

pub(super) fn timestamp(text: &str) -> Result<i64, String> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .filter(|v| v.timestamp() > 0 && v.timestamp_subsec_nanos() == 0)
        .map(|v| v.timestamp())
        .ok_or_else(|| "Expected a whole-second ISO 8601 timestamp with zone".into())
}

#[derive(clap::Args)]
pub(super) struct Window {
    /// Exclusive cutoff, e.g. 2026-12-05T00:47:00Z
    #[arg(long,value_parser=timestamp)]
    pub as_of: Option<i64>,
    /// Start of a separate evaluation period
    #[arg(long,value_parser=timestamp)]
    pub holdout_from: Option<i64>,
}
impl Window {
    pub fn bounds(&self) -> Result<(i64, i64)> {
        let now = crate::now();
        let end = self.as_of.unwrap_or(now);
        ensure!(
            end <= now && self.holdout_from.is_none_or(|start| start < end),
            "Holdout must start before cutoff and cutoff cannot be in the future"
        );
        Ok((self.holdout_from.unwrap_or(end), end))
    }
}

#[derive(clap::Args)]
pub struct BacktestArgs {
    /// Bounded JSON idea. Repeat for a batch.
    #[arg(long, required = true)]
    idea: Vec<PathBuf>,
    /// Run natively, in sequence (rust) or in parallel (parallel).
    #[arg(long,value_parser=["rust","parallel"],default_value="rust")]
    engine: String,
    /// Marginal cross-venue gap for the unfiltered diagnostic only (basis points).
    #[arg(long, default_value_t = 5.)]
    spot_threshold_bps: f64,
    #[command(flatten)]
    window: Window,
}

#[derive(Clone, Debug)]
pub(super) struct Observation {
    pub quote: Quote,
    pub seen: i64,
    pub follow: bool,
}

type Rows = BTreeMap<u64, Observation>;
fn merge(rows: &mut Rows, row: Observation) -> Result<()> {
    let b = row.quote.b;
    if let Some(old) = rows.get(&b) {
        ensure!(
            old.quote == row.quote,
            "Conflicting Base observations at block {b}"
        );
        // A recheck cannot backdate the first scheduled observation.
        if (old.follow, old.seen) <= (row.follow, row.seen) {
            return Ok(());
        }
    }
    rows.insert(b, row);
    Ok(())
}

fn live(bundle: &V, end: i64) -> Option<Observation> {
    let desc = &bundle["request_descriptor"];
    let count = bundle["request_capture"]["request_count"].as_u64()?;
    if count == 0
        || bundle["source_mode"] != "live-openshell-a"
        || !matches!(
            (bundle["asset_class"].as_str(), bundle["venue"].as_str()),
            (Some("crypto"), Some("base-dex")) | (Some("all"), Some("all"))
        )
        || desc["asset_class"] != bundle["asset_class"]
        || desc["has_base_dex"] != true
        || desc["source_mode"] != bundle["source_mode"]
        || desc["block_or_ts"] != bundle["block"]
    {
        return None;
    }
    let seen = DateTime::parse_from_rfc3339(bundle["first_seen_utc"].as_str()?)
        .ok()?
        .timestamp();
    let observed = timestamp(bundle["observed_utc"].as_str()?).ok()?;
    if observed > seen || seen >= end {
        return None;
    }
    let quote = Quote::parse(&bundle["raw_quotes"]).ok()?;
    if quote.t != observed || bundle["block"].as_u64() != Some(quote.b) {
        return None;
    }
    // Old receipts predate the role flag. Treat solitary RPCs as follow-ups.
    let follow = match desc.get("quotes_only") {
        Some(v) => v.as_bool()?,
        None => count == 1,
    };
    // Configurable native scans can turn every secondary feed off. A lone
    // RPC in an older capture, however, cannot establish a primary signal.
    if count == 1
        && !follow
        && (bundle["request_capture"]["source"] != "rustls.write_all"
            || !desc["plan_sha256"]
                .as_str()
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())))
    {
        return None;
    }
    Some(Observation {
        quote,
        seen,
        follow,
    })
}

const GRID: [&str; 4] = [
    "maker-study/older/older.jsonl",
    "probability/archive/prior.jsonl",
    "earlier.jsonl",
    "quotes.jsonl",
];
const FOLLOW: [&str; 2] = ["earlier-follow.jsonl", "follow.jsonl"];

#[derive(Deserialize)]
struct RawQuote {
    b: u64,
    t: i64,
    base: u64,
    l1: u64,
    #[serde(rename = "U1")]
    u1: [u128; 5],
    #[serde(rename = "U5")]
    u5: [u128; 5],
    #[serde(rename = "P1")]
    p1: [u128; 5],
    #[serde(rename = "P5")]
    p5: [u128; 5],
}

fn observations(archive: &Path, staged: &Path, end: i64) -> Result<Vec<Observation>> {
    let mut rows = Rows::new();
    for name in GRID.into_iter().chain(FOLLOW) {
        let path = archive.join(name);
        if !path.is_file() || path.is_symlink() {
            continue;
        }
        let follow = FOLLOW.contains(&name);
        let mut reader = BufReader::new(File::open(path)?);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let raw: RawQuote = serde_json::from_str(trimmed)?;
            ensure!(raw.t > 0, "Invalid Base observation time");
            if raw.t >= end {
                continue;
            }
            let quote = Quote::from_parts(
                raw.b,
                raw.t,
                raw.base,
                raw.l1,
                [raw.u1, raw.u5, raw.p1, raw.p5],
            )?;
            merge(
                &mut rows,
                Observation {
                    seen: quote.t,
                    quote,
                    follow,
                },
            )?;
        }
    }
    let mut captures = Rows::new();
    if staged.is_dir() {
        for entry in fs::read_dir(staged)? {
            let entry = entry?;
            let path = entry.path();
            if !entry.file_type()?.is_file() || path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            // An in-progress or unrelated capture provides no evidence.
            if let Some(row) = crate::read_json(path).ok().and_then(|v| live(&v, end))
                && !rows.contains_key(&row.quote.b)
            {
                merge(&mut captures, row)?;
            }
        }
    }
    rows.append(&mut captures);
    let mut out: Vec<_> = rows.into_values().collect();
    out.retain(|v| v.seen - v.quote.t <= 15);
    ensure!(
        out.windows(2).all(|w| w[0].quote.t <= w[1].quote.t),
        "Quote time goes backwards as block height increases"
    );
    Ok(out)
}

fn news_archive(path: &Path, end: i64) -> Result<Vec<V>> {
    if !path.is_file() {
        return Ok(vec![]);
    }
    let db = crate::db_open_readonly(path)?;
    let mut stmt = db.prepare(
        "SELECT version,seen,payload FROM news
        WHERE asset='crypto' AND seen>0 AND seen<? ORDER BY seen,version",
    )?;
    let mut cursor = stmt.query([end])?;
    let mut records = vec![];
    while let Some(row) = cursor.next()? {
        let mut item: V = serde_json::from_str(&row.get::<_, String>(2)?)?;
        ensure!(item.is_object(), "Unknown news archive format");
        item["version"] = json!(row.get::<_, i64>(0)?);
        item["first_seen_ts"] = json!(row.get::<_, i64>(1)?);
        records.push(item);
    }
    Ok(records)
}

fn text(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= max
        && !s
            .chars()
            .any(|c| c.is_control() || (c != ' ' && c.is_whitespace()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Idea {
    pub name: String,
    #[serde(default = "small")]
    pub(super) size_weth: f64,
    #[serde(default)]
    pub(super) min_net_bps: f64,
    #[serde(default)]
    pub(super) news_terms: Vec<String>,
    #[serde(default = "hour")]
    pub(super) lookback_seconds: i64,
    #[serde(default = "minute")]
    pub(super) horizon_seconds: i64,
}
fn small() -> f64 {
    0.07
}
fn hour() -> i64 {
    3600
}
fn minute() -> i64 {
    60
}
impl Idea {
    pub fn parse(s: &str) -> Result<Self> {
        let idea: Self = serde_json::from_str(s)?;
        idea.checked(86400)
    }
    pub(super) fn checked(self, max_horizon: i64) -> Result<Self> {
        let mut idea = self;
        ensure!(text(&idea.name, 96), "Expected short idea name");
        size_index(idea.size_weth)?;
        ensure!(
            (-1e4..=1e4).contains(&idea.min_net_bps),
            "Invalid min_net_bps"
        );
        ensure!(
            (1..=604800).contains(&idea.lookback_seconds)
                && (1..=max_horizon).contains(&idea.horizon_seconds),
            "Invalid idea time window"
        );
        ensure!(
            idea.news_terms.len() <= 8 && idea.news_terms.iter().all(|s| text(s, 64)),
            "Expected up to eight literal news terms"
        );
        idea.name = idea.name.trim().to_owned();
        for term in std::mem::take(&mut idea.news_terms) {
            let term = term.trim().to_owned();
            if !idea.news_terms.contains(&term) {
                idea.news_terms.push(term);
            }
        }
        Ok(idea)
    }
}

// Map each revision to (first_seen, superseded], also enforcing publication
// and article age. A withdrawal closes the preceding interval without adding
// any text. Conflicting observations of one version are treated as withdrawn.
pub(super) fn windows(rows: &[Observation], news: &[V], idea: &Idea) -> Vec<(i64, i64)> {
    let n = rows.len();
    let Some(last) = rows.last().map(|r| r.quote.t) else {
        return vec![];
    };
    if news.is_empty() {
        return vec![(0, 0); n];
    }
    type History<'a> = BTreeMap<(i64, i64), Option<&'a V>>;
    let mut stories: HashMap<(&str, &str), History> = HashMap::new();
    for row in news {
        let Some(seen) = row["first_seen_ts"]
            .as_i64()
            .filter(|s| *s > 0 && *s < last)
        else {
            continue;
        };
        let (Some(source), Some(id)) = (row["source"].as_str(), row["id"].as_str()) else {
            continue;
        };
        if !text(source, 256) || !text(id, 256) {
            continue;
        }
        let version = row
            .get("version")
            .map_or(Some(0), V::as_i64)
            .filter(|&v| v >= 0);
        let value = version.map(|_| row);
        stories
            .entry((source, id))
            .or_default()
            .entry((seen, version.unwrap_or_default()))
            .and_modify(|old| {
                if *old != value {
                    *old = None
                }
            })
            .or_insert(value);
    }
    let terms: Vec<String> = idea
        .news_terms
        .iter()
        .map(|s| s.as_str().case_fold().collect())
        .collect();
    let mut counts = vec![(0, 0); n + 1];
    for revisions in stories.into_values() {
        let mut until = last;
        for ((seen, _), row) in revisions.into_iter().rev() {
            let end = std::mem::replace(&mut until, seen);
            let Some(row) = row.filter(|v| v["quarantined"] == false) else {
                continue;
            };
            let Some(published) = row["published_ts"]
                .as_i64()
                .filter(|&t| (1..=253402300799).contains(&t))
            else {
                continue;
            };
            let start = rows.partition_point(|v| v.quote.t <= seen.max(published));
            let stop =
                rows.partition_point(|v| v.quote.t <= end.min(published + idea.lookback_seconds));
            if start >= stop {
                continue;
            }
            let field = |key: &str| row.get(key).map_or(Some(""), V::as_str);
            let (Some(title), Some(excerpt)) = (field("title"), field("excerpt")) else {
                continue;
            };
            if terms.is_empty() {
                let non_empty = title.chars().take(1000).any(|c| !c.is_whitespace())
                    || excerpt.chars().take(4000).any(|c| !c.is_whitespace());
                if !non_empty {
                    continue;
                }
                counts[start].0 += 1;
                counts[stop].0 -= 1;
                continue;
            }
            let body: String = title
                .chars()
                .take(1000)
                .chain(['\n'])
                .chain(excerpt.chars().take(4000))
                .case_fold()
                .collect();
            if body.trim().is_empty() {
                continue;
            }
            counts[start].0 += 1;
            counts[stop].0 -= 1;
            if terms.iter().any(|s| body.contains(s)) {
                counts[start].1 += 1;
                counts[stop].1 -= 1;
            }
        }
    }
    counts.pop();
    for i in 1..n {
        counts[i].0 += counts[i - 1].0;
        counts[i].1 += counts[i - 1].1;
    }
    counts
}

#[derive(Default)]
struct Summary {
    signals: usize,
    observed: usize,
    positive: usize,
    sum: f64,
    correction: f64,
    min: Option<i64>,
    max: Option<i64>,
}
impl Summary {
    fn add(&mut self, outcome: Option<(i64, f64)>) {
        self.signals += 1;
        if let Some((elapsed, bps)) = outcome {
            self.observed += 1;
            self.positive += usize::from(bps > 0.);
            self.min = Some(self.min.map_or(elapsed, |t| t.min(elapsed)));
            self.max = Some(self.max.map_or(elapsed, |t| t.max(elapsed)));
            // Compensate cancellation when adding positive and negative spreads.
            let total = self.sum + bps;
            self.correction += if self.sum.abs() >= bps.abs() {
                (self.sum - total) + bps
            } else {
                (bps - total) + self.sum
            };
            self.sum = total;
        }
    }
    fn json(&self) -> V {
        json!({"signals":self.signals,"observed":self.observed,"positive":self.positive,
            "missing":self.signals-self.observed,
            "positive_fraction":(self.observed>0).then(||self.positive as f64/self.observed as f64),
            "mean_net_bps":(self.observed>0).then(||round((self.sum+self.correction)/self.observed as f64,6)),
            "min_elapsed_seconds":self.min,"max_elapsed_seconds":self.max})
    }
}

pub(super) struct History {
    pub rows: Vec<Observation>,
    pub news: Vec<V>,
    pub end: i64,
}
pub(super) fn quote_history(end: i64) -> Result<Vec<Observation>> {
    let repo = crate::root();
    let full = repo.join("../dex-lab");
    let archive = if GRID.iter().all(|name| full.join(name).is_file()) {
        full
    } else {
        repo.join("config/replay")
    };
    observations(&archive, &crate::state().join("staged"), end)
}
impl History {
    pub fn load(start: i64, end: i64) -> Result<Self> {
        let mut rows = quote_history(end)?;
        if start < end {
            rows.retain(|r| r.quote.t >= start);
        }
        let news = news_archive(&crate::state().join("news.sqlite3"), end)?;
        Ok(Self { rows, news, end })
    }
    // Share the exact eligibility window with the discovery coverage planner.
    pub(super) fn follow_up(&self, row: &Observation, horizon: i64) -> Option<&Observation> {
        let target = row.quote.t + horizon;
        let i = self
            .rows
            .partition_point(|r| r.quote.t < target.max(row.seen + 1));
        self.rows
            .get(i)
            .filter(|r| r.quote.t <= target + 15.min(horizon / 10))
    }
    pub fn test(&self, idea: &Idea) -> Result<V> {
        self.test_at_spread(idea, 5.)
    }
    fn test_at_spread(&self, idea: &Idea, threshold: f64) -> Result<V> {
        ensure!(
            threshold.is_finite() && threshold >= 0.,
            "Expected a finite nonnegative spot threshold"
        );
        let index = size_index(idea.size_weth)?;
        let horizon = idea.horizon_seconds;
        let lag = 15.min(horizon / 10);
        let (mut observations, mut with_news, mut matched) = (0, 0, 0);
        let (
            mut spot_count,
            mut spot_seen,
            mut spot_above,
            mut spot_sized,
            mut gross_count,
            mut gross_follow,
            mut gross_positive,
            mut net_count,
            mut stressed,
        ) = (0, 0, 0, 0, 0, 0, 0, 0, 0);
        let (mut base, mut covered, mut chosen) =
            (Summary::default(), Summary::default(), Summary::default());
        for (row, (active, matches)) in self.rows.iter().zip(windows(&self.rows, &self.news, idea))
        {
            if row.follow {
                continue;
            }
            observations += 1;
            with_news += i32::from(active > 0);
            matched += i32::from(matches > 0);
            let q = &row.quote;
            let route = q.best(index);
            let edge = q.bps(route, index);
            // Separate unconditional coverage from any private filters and news.
            let spot = q.widest_spot();
            let spot_above_thresh = q.spot_bps(spot) > threshold;
            let gross_pos = q.gross_bps(route, index) > 0.;
            let qualifies = !(edge < idea.min_net_bps || (edge == 0. && idea.min_net_bps == 0.));
            let later = if spot_above_thresh || gross_pos || qualifies {
                self.follow_up(row, horizon)
            } else {
                None
            };
            if spot_above_thresh {
                spot_count += 1;
                spot_sized += usize::from(q.gross_bps(spot, index) > 0.);
                if let Some(later) = later {
                    spot_seen += 1;
                    spot_above += usize::from(later.quote.spot_bps(spot) > threshold);
                }
            }
            if gross_pos {
                gross_count += 1;
                if let Some(later) = later {
                    gross_follow += 1;
                    gross_positive += usize::from(later.quote.gross_bps(route, index) > 0.);
                }
            }
            net_count += usize::from(edge > 0.);
            stressed += usize::from(edge > 1.);
            if !qualifies {
                continue;
            }
            let selected = idea.news_terms.is_empty() || matches > 0;
            let outcome = later.map(|later| (later.quote.t - q.t, later.quote.bps(route, index)));
            base.add(outcome);
            if active > 0 {
                covered.add(outcome);
            }
            if selected {
                chosen.add(outcome);
            }
        }
        let status = if observations == 0 {
            "insufficient_market_history"
        } else if !idea.news_terms.is_empty()
            && (with_news == 0 || (base.signals > 0 && covered.signals == 0))
        {
            "insufficient_news_history"
        } else if base.signals == 0 {
            "no_market_signals"
        } else if chosen.signals == 0 {
            "no_matching_news"
        } else if chosen.observed == 0 {
            "missing_outcomes"
        } else {
            "exploratory"
        };
        Ok(
            json!({"status":status,"exploratory":true,"measurement":"same_route_net_quote_after_costs",
            "unfiltered_grid":{"spot_threshold_bps":threshold,"spot_above_threshold":spot_count,
            "same_spot_route_positive_at_size_before_gas":spot_sized,
            "same_spot_route_rechecks":{"observed":spot_seen,"missing":spot_count-spot_seen,"above_threshold":spot_above},
            "before_gas_positive":gross_count,"before_gas_rechecks":{"observed":gross_follow,
            "missing":gross_count-gross_follow,"positive":gross_positive},
            "net_positive":net_count,"net_above_1bp":stressed,
            "scope":"All scheduled observations. Widest marginal cross-venue price ignores fees and size. Best sized quote includes pool fees and impact. Recheck holds that route and size fixed. Net subtracts modeled gas. No fills or profit estimates."},
            "conclusion":if chosen.observed==0 {"No comparable rechecks."} else if chosen.positive==0 {"No positive net rechecks among observed selected quotes. Missing outcomes remain unknown."} else {"Some selected quotes remained positive after modeled costs. Execution and profit are unverified."},
            "idea":idea,"as_of_ts":self.end,"horizon_seconds":horizon,"max_lag_seconds":lag,"observations":observations,
            "news_coverage":{"observations_with_news":with_news,"observations_matching_terms":matched},
            "baseline":base.json(),"covered_baseline":covered.json(),"strategy":chosen.json()}),
        )
    }
}

pub fn backtest(args: BacktestArgs) -> Result<()> {
    let (start, end) = args.window.bounds()?;
    let ideas = args
        .idea
        .iter()
        .map(|path| Idea::parse(&fs::read_to_string(path)?))
        .collect::<Result<Vec<_>>>()?;
    let history = History::load(start, end)?;
    let mut out: Vec<_> = if args.engine == "parallel" {
        ideas
            .par_iter()
            .map(|idea| history.test_at_spread(idea, args.spot_threshold_bps))
            .collect::<Result<_>>()?
    } else {
        ideas
            .iter()
            .map(|idea| history.test_at_spread(idea, args.spot_threshold_bps))
            .collect::<Result<_>>()?
    };
    let result = if out.len() == 1 {
        out.pop().unwrap()
    } else {
        V::Array(out)
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: i64 = 1796431500;
    fn history(end: i64) -> History {
        let dir = tempfile::tempdir().unwrap();
        let rows = observations(&crate::root().join("config/replay"), dir.path(), end).unwrap();
        History {
            rows,
            news: vec![],
            end,
        }
    }
    fn article() -> V {
        json!({"id":"one","source":"fixture","version":1,"published_ts":T-4,"first_seen_ts":T-3,
            "title":"Ethereum research","excerpt":"Test of publication timing","quarantined":false})
    }
    #[test]
    fn cutoff_is_exclusive_and_holdout_keeps_route() {
        let idea = Idea::parse(r#"{"name":"small"}"#).unwrap();
        let first = history(T);
        assert_eq!(
            first.test(&idea).unwrap()["status"],
            "insufficient_market_history"
        );
        let no_outcome = history(T + 60);
        assert_eq!(
            no_outcome.test(&idea).unwrap()["status"],
            "missing_outcomes"
        );
        let report = history(T + 61).test(&idea).unwrap();
        assert_eq!(report["observations"], 1);
        assert_eq!(report["unfiltered_grid"]["spot_above_threshold"], 1);
        assert_eq!(
            history(T + 61).test_at_spread(&idea, 1e6).unwrap()["unfiltered_grid"]["spot_above_threshold"],
            0
        );
        assert!(history(T + 61).test_at_spread(&idea, f64::NAN).is_err());
        assert_eq!(report["unfiltered_grid"]["before_gas_positive"], 1);
        assert_eq!(
            report["unfiltered_grid"]["before_gas_rechecks"]["positive"],
            0
        );
        assert_eq!(
            report["unfiltered_grid"]["before_gas_rechecks"]["observed"],
            1
        );
        assert_eq!(
            no_outcome.test(&idea).unwrap()["unfiltered_grid"]["before_gas_rechecks"]["missing"],
            1
        );
        assert_eq!(report["strategy"]["signals"], 1);
        assert_eq!(report["strategy"]["positive"], 0);
        assert_eq!(report["strategy"]["min_elapsed_seconds"], 60);
        assert_eq!(report["strategy"]["mean_net_bps"], -12.359858);
        assert_eq!(report["strategy"], report["baseline"]);
    }
    #[test]
    fn publication_and_receipt_must_precede_quote() {
        let mut data = history(T + 61);
        let idea = Idea::parse(r#"{"name":"news","news_terms":["ethereum"]}"#).unwrap();
        data.news = vec![article()];
        assert_eq!(data.test(&idea).unwrap()["strategy"]["signals"], 1);
        for key in ["published_ts", "first_seen_ts"] {
            data.news = vec![article()];
            for late in [V::Null, json!(T), json!(T + 1), json!(false), json!(0)] {
                data.news[0][key] = late;
                assert_eq!(
                    data.test(&idea).unwrap()["status"],
                    "insufficient_news_history"
                );
            }
        }
    }
    #[test]
    fn news_revisions_do_not_rewrite_history() {
        let mut data = history(T + 61);
        let idea = Idea::parse(r#"{"name":"news","news_terms":["ethereum"]}"#).unwrap();
        let mut change = article();
        change["version"] = json!(2);
        change["first_seen_ts"] = json!(T);
        change["quarantined"] = json!(true);
        data.news = vec![change, article()];
        assert_eq!(data.test(&idea).unwrap()["strategy"]["signals"], 1);
        data.news[0]["first_seen_ts"] = json!(T - 1);
        assert_eq!(data.test(&idea).unwrap()["covered_baseline"]["signals"], 0);
        data.news[0]["quarantined"] = json!(false);
        data.news[0]["title"] = json!("Unrelated");
        assert_eq!(data.test(&idea).unwrap()["status"], "no_matching_news");
        data.news[0]["version"] = json!(1);
        data.news[0]["first_seen_ts"] = json!(T - 3);
        assert_eq!(
            data.test(&idea).unwrap()["status"],
            "insufficient_news_history"
        );
    }
    #[test]
    fn strict_ideas_and_dates() {
        for s in [
            r#"{"name":"bad","size_weth":0.2}"#,
            r#"{"name":"x","code":"pwd"}"#,
            r#"{"name":"x","lookback_seconds":0}"#,
            r#"{"name":"x","min_net_bps":true}"#,
            r#"{"name":"x","news_terms":[""]}"#,
            r#"{"name":"x","horizon_seconds":86401}"#,
        ] {
            assert!(Idea::parse(s).is_err());
        }
        assert!(timestamp("2026-12-05T00:45:00").is_err());
        assert!(timestamp("2026-12-05T00:45:00.123Z").is_err());
        assert_eq!(timestamp("2026-12-05T01:45:00+01:00").unwrap(), T);
    }
    #[test]
    fn staged_evidence_is_projected_and_deduplicated() {
        let mut rows = Rows::new();
        let mut raw: V =
            serde_json::from_str(include_str!("../../config/replay/quotes.jsonl")).unwrap();
        raw["holdings"] = json!("PRIVATE");
        let mut b = json!({"asset_class":"crypto","venue":"base-dex","source_mode":"live-openshell-a",
            "block":raw["b"],"observed_utc":"2026-12-05T00:45:00Z","first_seen_utc":"2026-12-05T00:45:02Z",
            "request_capture":{"request_count":1},"request_descriptor":{"asset_class":"crypto","source_mode":"live-openshell-a",
            "has_base_dex":true,"block_or_ts":raw["b"]},"raw_quotes":raw});
        assert!(live(&b, T + 2).is_none());
        let follow = live(&b, T + 3).unwrap();
        assert!(follow.follow);
        assert!(!follow.quote.raw().to_string().contains("PRIVATE"));
        merge(&mut rows, follow).unwrap();
        b["request_descriptor"]["quotes_only"] = json!(false);
        assert!(live(&b, T + 3).is_none());
        b["request_capture"]["source"] = json!("rustls.write_all");
        b["request_descriptor"]["plan_sha256"] = json!("a".repeat(64));
        assert!(!live(&b, T + 3).unwrap().follow);
        b["request_capture"]["request_count"] = json!(3);
        b["first_seen_utc"] = json!("2026-12-05T00:45:04Z");
        merge(&mut rows, live(&b, T + 5).unwrap()).unwrap();
        assert!(!rows[&66205625].follow);
        assert_eq!(rows[&66205625].seen, T + 4);
        b["asset_class"] = json!("all");
        b["venue"] = json!("all");
        assert!(live(&b, T + 5).is_none());
        b["request_descriptor"]["asset_class"] = json!("all");
        assert!(!live(&b, T + 5).unwrap().follow);
        b["raw_quotes"]["l1"] = json!(0);
        assert!(merge(&mut rows, live(&b, T + 5).unwrap()).is_err());
    }
}
