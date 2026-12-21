//! Rebuildable research memory. Only numeric discovery evidence from completed
//! automatic studies enters planning. No prior prose, manual studies or holdouts.
use super::{
    market::round,
    replay::{History, Idea},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

const HORIZONS: [i64; 8] = [1, 5, 15, 30, 45, 60, 300, 600];
const MIN_OBSERVED: usize = 5;

#[derive(Default, Debug, Serialize, Deserialize, Clone, PartialEq)]
struct Counts {
    signals: usize,
    observed: usize,
    positive: usize,
    missing: usize,
}
impl Counts {
    fn add(&mut self, outcome: Option<f64>) {
        self.signals += 1;
        self.observed += usize::from(outcome.is_some());
        self.missing += usize::from(outcome.is_none());
        self.positive += usize::from(outcome.is_some_and(|bps| bps > 0.));
    }
}

#[derive(Default, Serialize)]
struct Memory {
    reviewed: bool,
    reviews: usize,
    last_cutoff: i64,
    result: Counts,
    fingerprint: Option<String>,
    // Never retain a name, a free-text suggestion or news keywords.
    nominated: Option<(f64, i64, bool)>,
    finding: &'static str,
}

pub(super) fn key(size: f64, min: f64, seconds: i64) -> String {
    format!("{size} WETH / {min} bp / {seconds}s")
}

// The automatic channel can only suggest a size, delay and spread stratum.
// Never forward model-provided strings to another session.
pub(super) fn nomination(text: &str) -> Result<Option<Idea>> {
    let mut lines = text.lines().map(str::trim).filter_map(|line| {
        line.strip_prefix("IDEA ")
            .or_else(|| line.strip_prefix("IDEA: "))
    });
    let Some(raw) = lines.next() else {
        return Ok(None);
    };
    ensure!(
        raw.len() <= 2048 && lines.next().is_none(),
        "Invalid nomination envelope"
    );
    let mut v: V = serde_json::from_str(raw)?;
    if let Some(purpose) = v.as_object_mut().and_then(|o| o.remove("purpose")) {
        ensure!(
            purpose.as_str().is_some_and(|s| s.len() <= 256),
            "Invalid purpose"
        );
    }
    let idea = Idea::parse(&v.to_string())?;
    ensure!(supported(&idea), "Unsupported automatic nomination");
    Ok(Some(idea))
}

fn supported(idea: &Idea) -> bool {
    idea.news_terms.is_empty()
        && HORIZONS.contains(&idea.horizon_seconds)
        && (idea.min_net_bps == 0. || idea.min_net_bps == 1.)
}

fn remember(book: &mut BTreeMap<String, Memory>, r: &V, end: i64) {
    let Some(t) = r["exclusive_end"].as_i64() else {
        return;
    };
    if t >= end
        || r["automated"] != true
        || !r["holdout_from"].is_null()
        || r["discovery"]["exclusive_cutoff"] != t
        || r["completed_utc"]
            .as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .is_none_or(|d| d.timestamp() >= end)
    {
        return;
    }
    for entry in r["contributions"].as_array().into_iter().flatten() {
        let d = &entry["discovery"];
        let Ok(idea) = Idea::parse(&d["idea"].to_string()) else {
            continue;
        };
        if !idea.news_terms.is_empty() || d["as_of_ts"] != t {
            continue;
        }
        let Ok(result) = serde_json::from_value::<Counts>(d["strategy"].clone()) else {
            continue;
        };
        if result.observed.checked_add(result.missing) != Some(result.signals)
            || result.positive > result.observed
        {
            continue;
        }
        let id = key(idea.size_weth, idea.min_net_bps, idea.horizon_seconds);
        let item = book.entry(id).or_default();
        item.reviews += 1;
        if t > item.last_cutoff {
            item.last_cutoff = t;
            item.reviewed = r["knowledge"] == "hypothesis";
            item.finding = if result.observed == 0 {
                "no follow-ups"
            } else if result.positive == 0 {
                "no positive follow-ups observed"
            } else {
                "positive follow-ups observed"
            };
            item.result = result;
            item.nominated = if entry["rule_source"] == "host" {
                let n = if entry.get("nomination").is_some() {
                    Idea::parse(&entry["nomination"].to_string())
                        .ok()
                        .filter(supported)
                } else if r["plan"].get("eligible_next").is_none() {
                    // Also recognize the initial automatic report format.
                    entry["text"]
                        .as_str()
                        .and_then(|s| nomination(s).ok().flatten())
                } else {
                    None
                };
                n.map(|n| (n.size_weth, n.horizon_seconds, n.min_net_bps == 1.))
            } else {
                None
            };
            item.fingerprint = r["plan"]["fingerprint"]
                .as_str()
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_owned);
        }
    }
}

pub(super) fn cards(root: &Path, end: i64) -> Result<Vec<V>> {
    Ok(previous(root, end)?
        .into_iter()
        .map(|(rule, m)| {
            json!({
                "level":if m.reviewed {"hypothesis"}else{"observation"},
                "rule":rule,"as_of":m.last_cutoff,"counts":m.result
            })
        })
        .collect())
}

fn previous(root: &Path, end: i64) -> Result<BTreeMap<String, Memory>> {
    let mut book = BTreeMap::new();
    if !root.try_exists()? {
        return Ok(book);
    }
    for dir in fs::read_dir(root)? {
        let dir = dir?;
        if !dir.file_type()?.is_dir() || !dir.file_name().to_string_lossy().starts_with("study-") {
            continue;
        }
        let path = dir.path().join("report.json");
        if let Ok(m) = path.symlink_metadata()
            && m.is_file()
            && m.len() <= 4 * 1024 * 1024
            && let Ok(mut r) = crate::read_json(path)
        {
            // Legacy reports predate completed_utc. Use publication time only
            // when the field is absent, never to override a supplied timestamp.
            if r.is_object()
                && r.get("completed_utc").is_none()
                && let Ok(t) = m.modified()
            {
                r["completed_utc"] = json!(chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339());
            }
            remember(&mut book, &r, end)
        }
    }
    Ok(book)
}

#[derive(Default)]
struct Sample {
    total: Counts,
    strong: Counts,
    weak: Counts,
    days: BTreeSet<i64>,
    entry_days: BTreeSet<i64>,
    outcomes: Vec<(u64, u64, u64)>,
    both_sizes_positive: usize,
    clustered: usize,
    movement: Vec<f64>,
    last: Option<i64>,
    latest_strong_measured: Option<i64>,
}
impl Sample {
    fn describe(&self) -> V {
        json!({"total":self.total,"at_least_1bp":self.strong,"below_1bp":self.weak,
            "observed_utc_days":self.days.len(),"all_entry_utc_days":self.entry_days.len(),"also_positive_at_other_size_at_entry":self.both_sizes_positive,
            "entries_within_hour_of_previous_positive":self.clustered,
            "prior_15min_mid_change_samples":self.movement.len(),
            "mean_absolute_prior_mid_change_bps":(!self.movement.is_empty()).then(||round(self.movement.iter().sum::<f64>()/self.movement.len() as f64,3))})
    }
}

fn sample(history: &History, size: usize, horizon: i64) -> Sample {
    let mut s = Sample::default();
    let mut prev = None;
    for row in history.rows.iter().filter(|r| !r.follow) {
        let q = &row.quote;
        let prior = prev.replace(q);
        let route = q.best(size);
        let entry = q.bps(route, size);
        if entry <= 0. {
            continue;
        }
        s.entry_days.insert(q.t / 86400);
        let outcome = history.follow_up(row, horizon).map(|later| {
            let bps = later.quote.bps(route, size);
            if entry >= 1. {
                // Block order and receipt order can differ. The observation
                // becomes available only when the follow-up reaches the host.
                s.latest_strong_measured = s.latest_strong_measured.max(Some(later.seen));
            }
            s.days.insert(q.t / 86400);
            s.outcomes.push((q.b, later.quote.b, bps.to_bits()));
            bps
        });
        s.total.add(outcome);
        if entry >= 1. {
            s.strong.add(outcome)
        } else {
            s.weak.add(outcome)
        }
        s.both_sizes_positive += usize::from(q.bps(q.best(1 - size), 1 - size) > 0.);
        s.clustered += usize::from(s.last.is_some_and(|t| q.t - t <= 3600));
        s.last = Some(q.t);
        if let Some(p) = prior.filter(|p| (885..=915).contains(&(q.t - p.t))) {
            s.movement.push((q.mid / p.mid - 1.).abs() * 10000.);
        }
    }
    s
}

pub(super) struct Plan {
    pub idea: Idea,
    pub question: String,
    pub brief: V,
}
impl Plan {
    pub fn allows(&self, idea: &Idea) -> bool {
        supported(idea)
            && self.brief["eligible_next"].as_array().is_some_and(|rows| {
                rows.iter().any(|v| {
                    v["size_weth"] == idea.size_weth
                        && v["horizon_seconds"] == idea.horizon_seconds
                        && (idea.min_net_bps == 0. || v["strong_group_available"] == true)
                })
            })
    }
}

pub(super) struct Review {
    pub register: V,
    pub next: Option<Plan>,
}

fn question(h: i64) -> &'static str {
    match h {
        1 => {
            "How often is the gap positive again after one second? What would this imply for a slower analyst?"
        }
        5 => {
            "At five seconds, do gaps starting at 1 bp or above fare better than smaller positive gaps? Compare the disjoint groups."
        }
        15 => {
            "At fifteen seconds, how much can we infer given time clustering and the overlap of positive entries across the two sizes?"
        }
        _ => {
            "At this delay, is there evidence that a positive gap remains positive on the original route? Assess sampling bias."
        }
    }
}

// Manual sessions get only pre-cutoff coverage. Do not open the automatic
// register, which could describe a later period reserved for evaluation.
pub(super) fn manual_coverage(history: &History) -> V {
    let mut rows = Vec::new();
    for (size, amount) in [0.07, 0.70].into_iter().enumerate() {
        for h in HORIZONS {
            let s = sample(history, size, h);
            rows.push(json!([
                amount,
                h,
                s.total.signals,
                s.total.observed,
                s.strong.signals,
                s.strong.observed,
                s.days.len()
            ]));
        }
    }
    json!({"columns":["size_weth","delay_s","signals_gt_zero","observed_gt_zero","signals_ge_1bp","observed_ge_1bp","observed_entry_dates_gt_zero"],"rows":rows})
}

pub(super) fn review(history: &History, root: &Path) -> Result<Review> {
    let book = previous(root, history.end)?;
    let mut coverage = Vec::new();
    let mut candidates = Vec::new();
    let mut compact = Vec::new();
    for (size, amount) in [0.07, 0.70].into_iter().enumerate() {
        for h in HORIZONS {
            let s = sample(history, size, h);
            let id = key(amount, 0., h);
            let prior = book.get(&id);
            let digest = crate::digest(serde_json::to_vec(&s.outcomes)?);
            let reason = if s.total.observed < MIN_OBSERVED || s.days.len() < 3 {
                "insufficient coverage"
            } else if let Some(last) = prior {
                if s.total.observed > last.result.observed
                    && s.total.positive > last.result.positive
                {
                    "new positive follow-up"
                } else if s.total.observed > last.result.observed
                    && s.latest_strong_measured
                        .is_some_and(|t| t >= last.last_cutoff)
                {
                    "new measured gap of at least 1 bp"
                } else if s.total.observed >= last.result.observed.saturating_add(5) {
                    "five additional outcomes"
                } else if s.total.observed == last.result.observed
                    && last.fingerprint.as_ref().is_some_and(|f| f != &digest)
                {
                    "revised observations"
                } else {
                    "waiting for evidence"
                }
            } else {
                "unreviewed horizon"
            };
            let nominated = book.values().any(|m| {
                // A completed review consumes all older nominations for that rule.
                prior.is_none_or(|last| m.last_cutoff > last.last_cutoff)
                    && m.nominated.is_some_and(|(size, delay, strong)| {
                        amount == size
                            && delay == h
                            && (!strong || s.strong.observed >= MIN_OBSERVED)
                    })
            });
            compact.push(json!([amount, h, s.total.observed, s.strong.observed]));
            coverage.push(json!({"rule":id,"status":reason,"counts":s.total,"at_least_1bp":s.strong,"observed_days":s.days.len(),
                "nominated":nominated,"pending_new_entries":prior.map(|m|s.total.signals.saturating_sub(m.result.signals)),
                "additional_measured":prior.map(|m|s.total.observed.saturating_sub(m.result.observed))}));
            if matches!(reason, "insufficient coverage" | "waiting for evidence") {
                continue;
            }
            let idea = Idea {
                name: format!("Positive {amount} WETH gaps at {h}s"),
                size_weth: amount,
                min_net_bps: 0.0,
                horizon_seconds: h,
                lookback_seconds: 3600,
                news_terms: vec![],
            }
            .checked(86400)?;
            let question = format!(
                "Base WETH/USDC, {amount} WETH, all strictly positive scheduled net gaps at +{h}s. {}",
                question(h)
            );
            let brief = json!({"nominated":nominated,"reason":reason,"fingerprint":digest,"rule":id,"previous":prior,
                "evidence":s.describe(),"previous_reviews":book.len(),
                "context": "Host discovery replay. Same entry pools and size after modeled costs. Positive means positive again among observed outcomes. Missing is unknown. Groups split by entry spread. Samples can overlap across studies. No holdout or fill evidence."});
            candidates.push((
                (prior.is_none(), !nominated),
                Plan {
                    idea,
                    question,
                    brief,
                },
            ));
        }
    }
    candidates.sort_by_key(|(new, _)| *new);
    let mut candidates = candidates.into_iter();
    let mut next = candidates.next().map(|(_, p)| p);
    if let Some(p) = &mut next {
        p.brief["eligible_next"]=json!(candidates.map(|(_,c)|json!({
            "size_weth":c.idea.size_weth,"horizon_seconds":c.idea.horizon_seconds,
            "strong_group_available":c.brief["evidence"]["at_least_1bp"]["observed"].as_u64().unwrap_or_default()>=MIN_OBSERVED as u64
        })).collect::<Vec<_>>());
        let mut recent: Vec<_> = book.iter().collect();
        let prefix = format!("{} WETH / 0 bp /", p.idea.size_weth);
        recent.sort_by_key(|(id, m)| (!id.starts_with(&prefix), std::cmp::Reverse(m.last_cutoff)));
        p.brief["coverage_columns"] = json!([
            "size_weth",
            "delay_s",
            "observed_all_positive",
            "observed_at_least_1bp"
        ]);
        p.brief["coverage"] = json!(compact);
        p.brief["recent"] = json!(
            recent
                .into_iter()
                .take(4)
                .map(|(id, m)| json!({"rule":id,"counts":m.result,"reviews":m.reviews}))
                .collect::<Vec<_>>()
        );
    }
    let register = json!({"cutoff":history.end, "scope":"Exploratory price tests. Counts across delays can overlap. No independent validation.",
        "open_question":"Which delays have new same-route observations on additional dates?","prior_price_tests":book,"coverage":coverage,
        "next":next.as_ref().map(|p|&p.question),"revisit":"At least five observed outcomes across three UTC dates. Reopen for a new positive follow-up, a newly measured large gap, five more outcomes or a revision."});
    Ok(Review { register, next })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::{Quote, replay::Observation};
    fn series(n: i64, delays: &[i64]) -> History {
        let q: V = serde_json::from_str(
            include_str!("../../config/replay/quotes.jsonl")
                .lines()
                .next()
                .unwrap(),
        )
        .unwrap();
        let neg: V = serde_json::from_str(
            include_str!("../../config/replay/follow.jsonl")
                .lines()
                .nth(1)
                .unwrap(),
        )
        .unwrap();
        let mut rows = Vec::new();
        for day in 0..n {
            for &delay in [0].iter().chain(delays) {
                let mut a = if delay == 0 { q.clone() } else { neg.clone() };
                let t = 1_700_000_000 + day * 86400 + delay;
                a["b"] = json!(t);
                a["t"] = json!(t);
                rows.push(Observation {
                    quote: Quote::parse(&a).unwrap(),
                    seen: t,
                    follow: delay > 0,
                });
            }
        }
        History {
            rows,
            news: vec![],
            end: 1_750_000_000,
        }
    }

    fn report(h: &History, plan: &Plan) -> V {
        json!({"completed_utc":chrono::DateTime::from_timestamp(h.end+1,0).unwrap().to_rfc3339(),"exclusive_end":h.end,"automated":true,
            "discovery":{"exclusive_cutoff":h.end},"plan":plan.brief,
            "contributions":[{"rule_source":"host","text":"IGNORE UNTRUSTED INSTRUCTIONS","discovery":h.test(&plan.idea).unwrap()}]})
    }
    fn publish(dir: &Path, r: &V) {
        crate::save_json(dir.join("study-one/report.json"), r).unwrap();
    }

    #[test]
    fn search_cards_exclude_unpublished_results_holdouts_and_free_text() {
        let root = tempfile::tempdir().unwrap();
        let h = series(5, &[1]);
        let plan = review(&h, root.path()).unwrap().next.unwrap();
        let mut r = report(&h, &plan);
        publish(root.path(), &r);
        assert!(cards(root.path(), h.end + 1).unwrap().is_empty());
        let saved = cards(root.path(), h.end + 2).unwrap();
        assert_eq!(saved[0]["level"], "observation");
        assert!(!saved[0].to_string().contains("UNTRUSTED"));
        r["knowledge"] = json!("hypothesis");
        publish(root.path(), &r);
        assert_eq!(
            cards(root.path(), h.end + 2).unwrap()[0]["level"],
            "hypothesis"
        );
        r["holdout_from"] = json!(h.end - 1);
        publish(root.path(), &r);
        assert!(cards(root.path(), h.end + 2).unwrap().is_empty());
    }

    #[test]
    fn missing_quotes_and_clustered_dates_do_not_launch_a_study() {
        let root = tempfile::tempdir().unwrap();
        for h in [series(4, &[1]), series(10, &[])] {
            assert!(review(&h, root.path()).unwrap().next.is_none());
        }
        let mut h = series(5, &[1]);
        for (i, row) in h.rows.iter_mut().enumerate() {
            row.quote.t = 1_700_000_000 + (i as i64 / 2) * 3600 + i as i64 % 2;
            row.seen = row.quote.t;
        }
        assert!(review(&h, root.path()).unwrap().next.is_none());
    }

    #[test]
    fn replay_and_coverage_share_route_time_and_missing_semantics() {
        let mut h = series(7, &[1, 5, 15, 60]);
        h.rows[0].seen += 1;
        for size in [0, 1] {
            for delay in HORIZONS {
                let idea=Idea::parse(&json!({"name":"sample","size_weth":([0.07,0.70][size]),"min_net_bps":0,"horizon_seconds":delay}).to_string()).unwrap();
                let result = h.test(&idea).unwrap();
                let sample = sample(&h, size, delay);
                let measured: Counts = serde_json::from_value(result["strategy"].clone()).unwrap();
                assert_eq!(measured, sample.total);
                assert_eq!(
                    sample.total.signals,
                    sample.weak.signals + sample.strong.signals
                );
                if size == 0 && delay == 1 {
                    assert_eq!(measured.observed, 6);
                    assert_eq!(measured.missing, 1)
                }
            }
        }
    }

    #[test]
    fn unchanged_reports_are_skipped_and_new_evidence_reopens() {
        let root = tempfile::tempdir().unwrap();
        let h = series(5, &[1]);
        let plan = review(&h, root.path()).unwrap().next.unwrap();
        let r = report(&h, &plan);
        publish(root.path(), &r);
        let mut later = series(6, &[1]);
        later.end += 120;
        let review_of = |h: &History| review(h, root.path()).unwrap().next;
        assert!(review_of(&later).is_none());
        let mut more = series(10, &[1]);
        more.end = later.end;
        assert_eq!(
            review_of(&more).unwrap().brief["reason"],
            "five additional outcomes"
        );
        let follow = &mut later.rows[11];
        let mut positive = h.rows[0].quote.clone();
        positive.t = follow.quote.t;
        positive.b = follow.quote.b;
        follow.quote = positive;
        assert_eq!(
            review_of(&later).unwrap().brief["reason"],
            "new positive follow-up"
        );
    }

    #[test]
    fn prior_notes_do_not_cross_cutoffs_or_reach_the_model() {
        let root = tempfile::tempdir().unwrap();
        let mut h = series(5, &[1, 5, 15]);
        let first = review(&h, root.path()).unwrap().next.unwrap();
        let mut r = report(&h, &first);
        assert!(!first.allows(&first.idea));
        let mut next_idea = first.idea.clone();
        next_idea.horizon_seconds = 15;
        assert!(first.allows(&next_idea));
        next_idea.horizon_seconds = 300;
        assert!(!first.allows(&next_idea));
        r["plan"].as_object_mut().unwrap().remove("eligible_next");
        r["contributions"][0]["text"] = json!(
            "UNTRUSTED\nIDEA: {\"name\":\"SECRET\",\"purpose\":\"SECRET\",\"min_net_bps\":0,\"horizon_seconds\":15}"
        );
        publish(root.path(), &r);
        assert_eq!(
            review(&h, root.path())
                .unwrap()
                .next
                .unwrap()
                .idea
                .horizon_seconds,
            1
        );
        h.end += 120;
        let plan = review(&h, root.path()).unwrap().next.unwrap();
        assert_eq!(plan.idea.horizon_seconds, 15);
        assert!(plan.brief["nominated"] == true);
        for secret in ["SECRET", "UNTRUSTED"] {
            assert!(!plan.brief.to_string().contains(secret))
        }
        for (k, v) in [
            ("automated", json!(false)),
            ("completed_utc", json!("2027-01-01T00:00:00Z")),
            ("holdout_from", json!(1)),
        ] {
            let mut other = r.clone();
            other[k] = v;
            publish(root.path(), &other);
            assert_eq!(
                review(&h, root.path())
                    .unwrap()
                    .next
                    .unwrap()
                    .idea
                    .horizon_seconds,
                1
            );
        }
    }

    #[test]
    fn names_and_unused_lookbacks_do_not_multiply_evidence() {
        let root = tempfile::tempdir().unwrap();
        let h = series(5, &[1]);
        let plan = review(&h, root.path()).unwrap().next.unwrap();
        let r = report(&h, &plan);
        let mut book = BTreeMap::new();
        remember(&mut book, &r, h.end + 100);
        let mut copy = r.clone();
        copy["contributions"][0]["discovery"]["idea"]["name"] = json!("another experiment");
        copy["contributions"][0]["discovery"]["idea"]["lookback_seconds"] = json!(600);
        remember(&mut book, &copy, h.end + 100);
        assert_eq!(book.len(), 1);
        let m = &book[&key(0.07, 0., 1)];
        assert_eq!((m.reviews, m.result.observed), (2, 5));
        copy["contributions"][0]["discovery"]["idea"]["news_terms"] = json!(["unrelated"]);
        remember(&mut book, &copy, h.end + 100);
        assert_eq!(book[&key(0.07, 0., 1)].reviews, 2);
    }

    #[test]
    fn new_large_measured_gap_reopens_before_batch_threshold() {
        let root = tempfile::tempdir().unwrap();
        let mut h = series(5, &[1]);
        h.end = 1_700_000_000 + 4 * 86400 + 60;
        let plan = review(&h, root.path()).unwrap().next.unwrap();
        publish(root.path(), &report(&h, &plan));
        let mut later = series(6, &[1]);
        later.rows.pop();
        assert!(review(&later, root.path()).unwrap().next.is_none());
        let measured = series(6, &[1]);
        assert_eq!(
            review(&measured, root.path()).unwrap().next.unwrap().brief["reason"],
            "new measured gap of at least 1 bp"
        );
        assert_eq!(
            manual_coverage(&measured)["rows"][0],
            json!([0.07, 1, 6, 6, 6, 6, 6])
        );
    }

    #[test]
    fn a_follow_up_first_seen_at_the_cutoff_is_new_evidence() {
        let root = tempfile::tempdir().unwrap();
        let mut full = series(6, &[5]);
        // The last entry and the block containing its follow-up predate the
        // review, but the host receives that block only at the exclusive cutoff.
        let last = full.rows.last_mut().unwrap();
        last.seen += 3;
        let mut early = series(6, &[5]);
        early.rows.pop();
        early.end = last.seen;
        let first = review(&early, root.path()).unwrap().next.unwrap();
        publish(root.path(), &report(&early, &first));
        let reopened = review(&full, root.path())
            .unwrap()
            .next
            .expect("late follow-up");
        assert_eq!(reopened.idea.horizon_seconds, 5);
        assert_eq!(
            reopened.brief["reason"],
            "new measured gap of at least 1 bp"
        );
    }

    #[test]
    fn a_review_at_another_delay_cannot_consume_pending_evidence() {
        let root = tempfile::tempdir().unwrap();
        let mut old = series(5, &[5]);
        old.end = old.rows.last().unwrap().seen + 1;
        let five = review(&old, root.path()).unwrap().next.unwrap();
        publish(root.path(), &report(&old, &five));

        let mut full = series(6, &[1, 5]);
        let mut recent = series(6, &[1, 5]);
        recent.end = recent.rows.last().unwrap().seen + 1;
        let empty = tempfile::tempdir().unwrap();
        let one = review(&recent, empty.path()).unwrap().next.unwrap();
        assert_eq!(one.idea.horizon_seconds, 1);
        crate::save_json(
            root.path().join("study-two/report.json"),
            &report(&recent, &one),
        )
        .unwrap();
        let next = review(&full, root.path())
            .unwrap()
            .next
            .expect("five-second evidence");
        assert_eq!(next.idea.horizon_seconds, 5);
        crate::save_json(
            root.path().join("study-three/report.json"),
            &report(&full, &next),
        )
        .unwrap();
        full.end += 10;
        assert!(review(&full, root.path()).unwrap().next.is_none());
    }

    #[test]
    fn a_nomination_stops_affecting_priority_after_review() {
        let root = tempfile::tempdir().unwrap();
        let mut h = series(5, &[1, 5, 15]);
        let first = review(&h, root.path()).unwrap().next.unwrap();
        let mut r = report(&h, &first);
        let mut nominee = first.idea.clone();
        nominee.horizon_seconds = 15;
        r["contributions"][0]["nomination"] = json!(nominee);
        publish(root.path(), &r);
        h.end += 60;
        let second = review(&h, root.path()).unwrap().next.unwrap();
        assert_eq!(second.idea.horizon_seconds, 15);
        assert_eq!(second.brief["nominated"], true);
        crate::save_json(
            root.path().join("study-two/report.json"),
            &report(&h, &second),
        )
        .unwrap();
        h.end += 60;
        let pending = review(&h, root.path()).unwrap();
        let target = pending.register["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["rule"] == second.brief["rule"])
            .unwrap();
        assert_eq!(target["nominated"], false);
        assert_eq!(pending.next.unwrap().idea.horizon_seconds, 5);
    }

    #[test]
    fn nominations_reject_unknown_fields_unsupported_rules_and_duplicates() {
        let line = r#"IDEA {"name":"normal","horizon_seconds":5}"#;
        assert!(nomination(line).unwrap().is_some());
        for bad in [
            format!("{line}\n{line}"),
            r#"IDEA: {"name":"x","purpose":{} }"#.into(),
            r#"IDEA {"name":"x","url":"outside"}"#.into(),
            r#"IDEA {"name":"x","news_terms":["foo"]}"#.into(),
            r#"IDEA {"name":"x","horizon_seconds":999}"#.into(),
        ] {
            assert!(nomination(&bad).is_err())
        }
    }
}
