//! The private boundary between a proposal and a measured result.
//! The test designer never receives the holdout or the research workspace.
mod runs;
mod score;
use super::{
    market::Quote,
    replay::{History, Idea, Observation},
};
use crate::{analyst, decisions, home, now, read_json, save_json, state};
use anyhow::{Context, Result, ensure};
pub(super) use runs::files;
pub(crate) use runs::{Args, cli, list, start};

pub(crate) fn after_collection(bundle: &V) {
    if bundle["asset_class"] == "crypto"
        && bundle["source_mode"] == "live-openshell-a"
        && let Err(error) = runs::checkpoints()
    {
        eprintln!("Validation checkpoints deferred. {error}");
    }
}
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
const DAY: i64 = 86400;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mandate {
    venue: String,
    min_seconds: i64,
    max_seconds: i64,
    min_depth_weth: f64,
    min_daily_volume_usd: f64,
    payoff: String,
    min_samples: usize,
    baseline_days: i64,
    cost_multiple: f64,
    slippage_bps: f64,
    invalidate_bps: f64,
}
impl Default for Mandate {
    fn default() -> Self {
        Self {
            venue: "base-dex".into(),
            min_seconds: 60,
            max_seconds: 14 * DAY,
            min_depth_weth: 0.07,
            min_daily_volume_usd: 0.,
            payoff: "balanced".into(),
            min_samples: 10,
            baseline_days: 30,
            cost_multiple: 2.,
            slippage_bps: 1.,
            invalidate_bps: 0.,
        }
    }
}
impl Mandate {
    fn check(&self) -> Result<()> {
        ensure!(
            matches!(
                self.venue.as_str(),
                "base-dex" | "hyperliquid" | "polymarket"
            ) && (1..=14 * DAY).contains(&self.min_seconds)
                && (self.min_seconds..=14 * DAY).contains(&self.max_seconds)
                && matches!(self.payoff.as_str(), "balanced" | "high_hit" | "asymmetric")
                && matches!(self.min_depth_weth, 0.07 | 0.70)
                && (0.0..=1e15).contains(&self.min_daily_volume_usd)
                && (2..=10000).contains(&self.min_samples)
                && matches!(self.baseline_days, 30 | 90)
                && (2.0..=3.0).contains(&self.cost_multiple)
                && (0.0..=10000.).contains(&self.slippage_bps)
                && (0.0..=10000.).contains(&self.invalidate_bps),
            "Invalid validation mandate. Check the horizon, sample count, depth and costs."
        );
        Ok(())
    }
}
pub(crate) fn mandate() -> Result<Mandate> {
    let path = home().join("validation.json");
    let m: Mandate = if path.try_exists()? {
        serde_json::from_value(read_json(path)?)?
    } else {
        Mandate::default()
    };
    m.check()?;
    Ok(m)
}
pub(crate) fn save_mandate(data: &V) -> Result<V> {
    ensure!(
        mandate()? == serde_json::from_value::<Mandate>(data["previous"].clone())?,
        "Validation settings changed. Reload before editing."
    );
    let m: Mandate = serde_json::from_value(data["mandate"].clone())?;
    m.check()?;
    let v = json!(m);
    save_json(home().join("validation.json"), &v)?;
    Ok(v)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    idea: Idea,
    mandate: Mandate,
    probability: Option<f64>,
}
impl Case {
    fn new(idea: Idea, mandate: Mandate, probability: Option<f64>) -> Result<Self> {
        mandate.check()?;
        ensure!(
            probability.is_none_or(|p| (0.0..=1.).contains(&p)),
            "Probability must be between zero and one"
        );
        let idea = idea.checked(14 * DAY)?;
        Ok(Self {
            idea,
            mandate,
            probability,
        })
    }
}

fn replay_job(cases: &[Case], start: i64, end: i64) -> Result<V> {
    let warmup = cases
        .iter()
        .map(|c| c.mandate.baseline_days)
        .max()
        .context("No validation cases")?
        * DAY;
    let mut history = History::load((start - warmup).max(1), end)?;
    if cases.iter().all(|c| c.idea.news_terms.is_empty()) {
        history.news.clear();
    }
    let rows: Vec<_> = history
        .rows
        .iter()
        .map(|r| json!([r.quote.raw(), r.seen, r.follow]))
        .collect();
    Ok(json!({"cases":cases,"from":start,"end":end,"rows":rows,"news":history.news}))
}

// Same entry point in a fresh offline OpenShell C and on the trusted host.
// All paths, timestamps, originals and market data are host-selected.
pub(crate) fn worker(job: &V) -> Result<V> {
    let mut out = json!({});
    if let Some(d) = job.get("decision") {
        out["checks"] = decisions::check(d, d, d["draft"].as_str().context("Missing draft")?, d);
    }
    if let Some(cases) = job.get("cases") {
        let start = job["from"].as_i64().context("Missing start")?;
        let end = job["end"].as_i64().context("Missing end")?;
        let mut rows = vec![];
        for r in job["rows"].as_array().context("Expected observations")? {
            let quote = Quote::parse(&r[0])?;
            let seen = r[1].as_i64().context("Missing receipt")?;
            ensure!(
                quote.t <= seen && seen < end && seen - quote.t <= 15,
                "Out of window quote"
            );
            rows.push(Observation {
                quote,
                seen,
                follow: r[2].as_bool().context("Missing quote role")?,
            });
        }
        let history = History {
            rows,
            news: job["news"].as_array().context("Missing news")?.clone(),
            end,
        };
        let current = job.get("current").map(Quote::parse).transpose()?;
        let mut reports = vec![];
        for case in serde_json::from_value::<Vec<Case>>(cases.clone())? {
            let case = Case::new(case.idea, case.mandate, case.probability)?;
            reports.push(score::evaluate(&history, start, &case, current.as_ref())?);
        }
        out["reports"] = json!(reports);
    }
    Ok(out)
}

// Give C the same eligibility inputs as the host, without the full portfolio.
fn decision_input(b: &V, fit: &V, draft: &str, a: &V) -> V {
    json!({
        "snapshot_id":b["snapshot_id"],"block":b["block"],"draft":draft,
        "fits_portfolio":fit["fits_portfolio"],"qualifying_symbols":fit["qualifying_symbols"],
        "ranked_universe":[{"symbol":a["ranked_universe"][0]["symbol"]}],
        "expected_edge_bps":a["expected_edge_bps"],"conviction_tier":a["conviction_tier"],
        "evidence_incomplete":a["evidence_incomplete"]
    })
}

#[test]
fn validator_checks_eligibility_of_the_leading_instrument() {
    let b = json!({"snapshot_id":"test","block":1});
    let draft = json!({"snapshot_id":"test","block":1,"verdict":"REVIEW"}).to_string();
    let fit = json!({"fits_portfolio":true,"qualifying_symbols":["AAA"]});
    for (symbol, verdict) in [("BBB", "REJECT"), ("AAA", "REVIEW")] {
        let metrics = json!({"expected_edge_bps":10,"conviction_tier":"HIGH",
            "ranked_universe":[{"symbol":symbol}]});
        let input = decision_input(&b, &fit, &draft, &metrics);
        let result = worker(&json!({"decision":input})).unwrap();
        assert_eq!(
            result["checks"],
            decisions::check(&b, &fit, &draft, &metrics)
        );
        assert_eq!(result["checks"]["verdict"], verdict);
    }
}

pub(crate) fn check_scan(input: &V, turn: &mut V) -> Result<()> {
    let b = &input["bundle"];
    let fit = &input["fit"];
    let a = &input["alpha_metrics"];
    let draft = decisions::citation(turn["text"].as_str().unwrap_or_default());
    let mut job = json!({});
    // A live Base recommendation must also survive historical validation.
    // The current observation is strictly outside the historical sample.
    if b["source_mode"] == "live-openshell-a"
        && b["asset_class"] == "crypto"
        && input["verification"] != true
        && decisions::check(b, fit, &draft, a)["verdict"] == "REVIEW"
    {
        let end = b["raw_quotes"]["t"]
            .as_i64()
            .context("Missing observation time")?;
        let idea = Idea::parse(
            &json!({"name":"Live Base recheck","size_weth":fit["matched_size_weth"],
            "min_net_bps":input["edge_rules"]["min_edge_bps"],"horizon_seconds":60})
            .to_string(),
        )?;
        let case = Case::new(idea, mandate()?, None)?;
        job = replay_job(&[case], end - 30 * DAY, end)?;
        job["current"] = b["raw_quotes"].clone();
    }
    job["decision"] = decision_input(b, fit, &draft, a);
    let verified = analyst::verify_in_c(&job)?;
    turn["decision_checks"] = verified["result"]["checks"].clone();
    turn["validator_sandbox"] = verified["sandbox"].clone();
    if job["cases"].is_array() {
        let ids = runs::register(&job, &verified, "live")?;
        turn["validation"] = json!({"id":ids[0],"case":job["cases"][0],"from":job["from"],"end":job["end"],
            "report":verified["result"]["reports"][0]});
    }
    Ok(())
}

pub(super) fn holdout(ideas: &[Idea], from: i64, end: i64) -> Result<V> {
    let m = mandate()?;
    let cases = ideas
        .iter()
        .map(|i| Case::new(i.clone(), m.clone(), None))
        .collect::<Result<Vec<_>>>()?;
    let job = replay_job(&cases, from, end)?;
    let checked = analyst::verify_in_c(&job)?;
    let ids = runs::register(&job, &checked, "study")?;
    Ok(
        json!({"ids":ids,"sandbox":checked["sandbox"],"mandate":m,"reports":checked["result"]["reports"]}),
    )
}
