//! Quote persistence, never an execution simulator. Use only earlier scheduled
//! observations for the baseline and keep the original route for each outcome.
use super::*;
use crate::research::{
    market::{Quote, size_index},
    replay::{Observation, windows},
};

fn average(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}
fn deviation(values: &[f64], mean: f64) -> Option<f64> {
    if values.len() < 2 {
        return None;
    }
    let sd =
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (values.len() - 1) as f64).sqrt();
    (sd > 1e-12).then_some(sd)
}
fn z_score(rows: &[Observation], at: i64, index: usize, days: i64, edge: f64) -> Option<f64> {
    let first = rows.partition_point(|r| r.quote.t < at - days * DAY);
    let past: Vec<_> = rows[first..]
        .iter()
        .take_while(|r| r.quote.t < at)
        .filter(|r| !r.follow && r.seen < at)
        .map(|r| r.quote.bps(r.quote.best(index), index))
        .collect();
    if past.len() < 30 {
        return None;
    }
    let mean = average(&past)?;
    Some((edge - mean) / deviation(&past, mean)?)
}

#[derive(Default)]
struct Outcomes {
    net: Vec<f64>,
    returns: Vec<f64>,
    costs: Vec<f64>,
    hits: usize,
    drawdown: f64,
    peak: f64,
    equity: f64,
}
impl Outcomes {
    fn add(&mut self, leg: &V, m: &Mandate) -> Result<f64> {
        let buy = leg["buy_usdc"].as_f64().context("Missing buy quote")?;
        let slip = buy * m.slippage_bps / 10000.;
        let cost = leg["gas_usdc"].as_f64().context("Missing gas")? + slip;
        let value = leg["net_usdc"].as_f64().context("Missing net quote")? - slip;
        self.costs.push(cost);
        self.net.push(value);
        let bps = value / buy * 10000.;
        self.returns.push(bps);
        self.hits += usize::from(bps > m.invalidate_bps);
        self.equity += value;
        self.peak = self.peak.max(self.equity);
        self.drawdown = self.drawdown.max(self.peak - self.equity);
        Ok(value)
    }
    fn report(&self, signals: usize, m: &Mandate, probability: Option<f64>) -> V {
        let n = self.net.len();
        let mean = average(&self.net);
        let hit = (n > 0).then(|| self.hits as f64 / n as f64);
        let cost = average(&self.costs);
        let mut sorted = self.net.clone();
        sorted.sort_by(f64::total_cmp);
        let median = (n > 0).then(|| (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.);
        let sharpe =
            average(&self.returns).and_then(|r| deviation(&self.returns, r).map(|sd| r / sd));
        let wins: Vec<_> = sorted.iter().copied().filter(|v| *v > 0.).collect();
        let losses: Vec<_> = sorted.iter().copied().filter(|v| *v < 0.).collect();
        let payoff = average(&wins).zip(average(&losses)).map(|(w, l)| -w / l);
        let brier = probability
            .zip(hit)
            .map(|(p, h)| h * (1. - p).powi(2) + (1. - h) * p.powi(2));
        let enough = n >= m.min_samples && signals == n;
        let margin = mean
            .zip(cost)
            .map(|(v, c)| v > 0. && v + c >= m.cost_multiple * c);
        let profile = match m.payoff.as_str() {
            "high_hit" => hit.map(|h| h >= 0.65),
            "asymmetric" => payoff.map(|r| r >= 5. && self.hits > 0),
            _ => hit.map(|h| h >= 0.5),
        };
        let status = if !enough || profile.is_none() {
            "INSUFFICIENT_EVIDENCE"
        } else if profile == Some(true) && margin == Some(true) {
            "PASS"
        } else {
            "FAIL"
        };
        json!({"status":status,"signals":signals,"observed":n,"missing":signals-n,
            "mean_net_usdc":mean,"median_net_usdc":median,"mean_cost_usdc":cost,
            "mean_net_bps":average(&self.returns),"hits":self.hits,"hit_rate":hit,
            "payoff_ratio":payoff,"sharpe_per_observation":sharpe,
            "max_drawdown_usdc":(n>0).then_some(self.drawdown),"brier":brier,
            "checks":{"sample_and_coverage":enough,"payoff":profile,"friction":margin}})
    }
}

pub(super) fn evaluate(
    history: &History,
    start: i64,
    case: &Case,
    current: Option<&Quote>,
) -> Result<V> {
    let idea = &case.idea;
    let m = &case.mandate;
    let index = size_index(idea.size_weth)?;
    let horizon = idea.horizon_seconds;
    let lag = 15.min(horizon / 10);
    let mut exclusions = vec![];
    if m.venue != "base-dex" {
        exclusions.push("Only Base WETH/USDC has a quote verifier.".to_owned());
    }
    if !(m.min_seconds..=m.max_seconds).contains(&horizon) {
        exclusions.push(format!(
            "The {horizon}s horizon falls outside the required {}–{}s range.",
            m.min_seconds, m.max_seconds
        ));
    }
    if idea.size_weth < m.min_depth_weth {
        exclusions.push(format!(
            "The proposed size is below {} WETH.",
            m.min_depth_weth
        ));
    }
    if m.min_daily_volume_usd > 0. {
        exclusions.push("Daily volume is unavailable in these snapshots.".to_owned());
    }
    let rows = &history.rows;
    let mut events = Vec::new();
    let mut outcomes = Outcomes::default();
    let (mut matched, mut signals, mut cold, mut overlaps) = (0, 0, 0, 0);
    let mut next = start;
    let mut ordinary = 0;
    let mut last_match = None;
    for (i, (row, (_, news))) in rows
        .iter()
        .zip(windows(rows, &history.news, idea))
        .enumerate()
    {
        let q = &row.quote;
        if row.follow || q.t < start || (!idea.news_terms.is_empty() && news == 0) {
            continue;
        }
        let route = q.best(index);
        let edge = q.bps(route, index);
        if (edge == 0. && idea.min_net_bps == 0.) || edge < idea.min_net_bps {
            continue;
        }
        matched += 1;
        let z = z_score(&rows[..i], q.t, index, m.baseline_days, edge);

        let target = q.t + horizon;
        let pos = rows.partition_point(|r| r.quote.t < target.max(row.seen + 1));
        let later = rows.get(pos).filter(|r| r.quote.t <= target + lag);
        let leg = later.map(|r| r.quote.leg(route, index));
        let initial = q.leg(route, index);
        let mut event = json!({"block":q.b,"ts":q.t,"buy":initial["buy_pool"],"sell":initial["sell_pool"],
            "initial_net_usdc":initial["net_usdc"],"initial_net_bps":edge,"z":z,
            "later_block":later.map(|r|r.quote.b),"later_quoted_net_usdc":leg.as_ref().map(|l|&l["net_usdc"])});
        last_match = Some(event.clone());
        let Some(z) = z else {
            cold += 1;
            continue;
        };
        if z.abs() < 2. {
            ordinary += 1;
            continue;
        }
        if q.t < next {
            overlaps += 1;
            continue;
        }
        signals += 1;
        next = target + lag + 1;
        if let Some(leg) = leg {
            event["net_after_slippage_usdc"] = json!(outcomes.add(&leg, m)?);
        }
        if events.len() < 30 {
            events.push(event);
        }
    }
    let mut report = outcomes.report(signals, m, case.probability);
    // The current quote must still be positive after the user's own
    // slippage assumption, independently of any historical average.
    if let Some(q) = current {
        let after = q.bps(q.best(index), index) - m.slippage_bps;
        report["checks"]["current_net"] = json!(after > m.invalidate_bps);
        if after <= m.invalidate_bps {
            report["status"] = json!("FAIL");
        }
    }
    let current_z = current.and_then(|q| {
        z_score(
            rows,
            q.t,
            index,
            m.baseline_days,
            q.bps(q.best(index), index),
        )
    });
    let dislocation = match current {
        Some(q) => {
            current_z.map(|z| z.abs() >= 2. && q.bps(q.best(index), index) >= idea.min_net_bps)
        }
        None if signals > 0 => Some(true),
        None if matched > cold => Some(false),
        None => None,
    };
    report["checks"]["dislocation"] = json!(dislocation);
    report["checks"]["mandate"] = json!(exclusions.is_empty());
    report["exclusions"] = json!(exclusions);
    if !exclusions.is_empty() {
        report["status"] = json!("OUTSIDE_MANDATE");
    } else if dislocation != Some(true) {
        report["status"] = json!(if dislocation.is_none() {
            "INSUFFICIENT_EVIDENCE"
        } else {
            "FAIL"
        });
    }
    report["invalidation"] = json!(format!(
        "Same route and size at +{horizon}s net of gas and slippage at or below {} bps",
        m.invalidate_bps
    ));
    report["diagnostics"] = json!({"initial_matches":matched,"unknown_baseline":cold,"overlapping":overlaps,
        "last_match":last_match,"below_z":ordinary,"current_z":current_z,"examples":events});
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation(t: i64, follow: bool, positive: bool) -> Observation {
        let mut raw: V =
            serde_json::from_str(include_str!("../../../config/replay/quotes.jsonl")).unwrap();
        raw["t"] = json!(t);
        raw["b"] = json!(t);
        if !positive {
            // Slightly varying negative baseline. Keep the other routes unattractive.
            raw["U5"][2] = json!(97400000 + t % 13 * 1000);
            raw["U1"][2] = json!(97400000 + t % 13 * 1000);
        }
        Observation {
            quote: Quote::parse(&raw).unwrap(),
            seen: t,
            follow,
        }
    }
    fn sample() -> (History, Case) {
        let mut rows: Vec<_> = (1..=40).map(|t| observation(t, false, false)).collect();
        for t in [100, 200] {
            rows.push(observation(t, false, true));
            rows.push(observation(t + 60, true, true));
        }
        let m = Mandate {
            min_samples: 2,
            ..Mandate::default()
        };
        let case = Case::new(Idea::parse(r#"{"name":"test"}"#).unwrap(), m, Some(0.75)).unwrap();
        (
            History {
                rows,
                news: vec![],
                end: 300,
            },
            case,
        )
    }

    #[test]
    fn freeze_route_coverage_and_calibration() -> Result<()> {
        let (mut h, c) = sample();
        let pass = evaluate(&h, 100, &c, None)?;
        assert_eq!(pass["status"], "PASS");
        assert_eq!(pass["signals"], 2);
        assert_eq!(pass["brier"], 0.0625);
        assert!(pass["sharpe_per_observation"].is_null());
        assert_eq!(pass["max_drawdown_usdc"], 0.);
        let z = pass["diagnostics"]["examples"][0]["z"].clone();
        // Make another route win at the second follow-up.
        let mut raw = h.rows.last().unwrap().quote.raw();
        raw["P5"][2] = json!(100000000);
        raw["U5"][2] = json!(97000000);
        h.rows.last_mut().unwrap().quote = Quote::parse(&raw)?;
        let miss = evaluate(&h, 100, &c, None)?;
        assert_eq!(miss["status"], "FAIL");
        assert_eq!(miss["hits"], 1);
        assert_eq!(miss["brier"], 0.3125);
        assert!(miss["max_drawdown_usdc"].as_f64().unwrap() > 0.);
        assert_eq!(miss["diagnostics"]["examples"][0]["z"], z);
        h.rows.pop();
        let sparse = evaluate(&h, 100, &c, None)?;
        assert_eq!(sparse["status"], "INSUFFICIENT_EVIDENCE");
        assert_eq!(sparse["missing"], 1);
        assert_eq!(sparse["hit_rate"], 1.);
        Ok(())
    }
    #[test]
    fn constraints_cannot_be_relaxed_by_the_rule() -> Result<()> {
        let (h, mut c) = sample();
        for (field, value) in [
            ("min_seconds", json!(86400)),
            ("min_depth_weth", json!(0.7)),
            ("min_daily_volume_usd", json!(1)),
            ("venue", json!("hyperliquid")),
        ] {
            let mut v = json!(c.mandate);
            v[field] = value;
            c.mandate = serde_json::from_value(v)?;
            assert_eq!(evaluate(&h, 100, &c, None)?["status"], "OUTSIDE_MANDATE");
            c.mandate = Mandate {
                min_samples: 2,
                ..Mandate::default()
            };
        }
        c.mandate.slippage_bps = 10.;
        assert_eq!(evaluate(&h, 100, &c, None)?["status"], "FAIL");
        c.mandate.slippage_bps = 1.;
        c.mandate.invalidate_bps = 6.;
        assert_eq!(evaluate(&h, 100, &c, None)?["hits"], 0);
        c.mandate.payoff = "asymmetric".into();
        assert_eq!(
            evaluate(&h, 100, &c, None)?["status"],
            "INSUFFICIENT_EVIDENCE"
        );
        c.mandate.cost_multiple = 1.9;
        assert!(c.mandate.check().is_err());
        Ok(())
    }
    #[test]
    fn future_news_rechecks_and_late_receipts_cannot_make_signals() -> Result<()> {
        let (mut h, mut c) = sample();
        let fresh = observation(310, false, false);
        assert_ne!(evaluate(&h, 100, &c, Some(&fresh.quote))?["status"], "PASS");
        c.idea.news_terms = vec!["ethereum".into()];
        h.news = vec![
            json!({"source":"x","id":"a","title":"Ethereum","first_seen_ts":100,"published_ts":80,"quarantined":false}),
        ];
        assert_eq!(evaluate(&h, 100, &c, None)?["signals"], 1);
        c.idea.news_terms.clear();
        h.rows.retain(|r| r.quote.t >= 20);
        assert_eq!(evaluate(&h, 100, &c, None)?["signals"], 0);
        let (mut h, mut c) = sample();
        c.idea.horizon_seconds = 120;
        let r = evaluate(&h, 100, &c, None)?;
        assert_eq!(r["diagnostics"]["overlapping"], 1);
        assert_eq!(r["missing"], 1);
        h.rows[40].follow = true;
        assert_eq!(
            evaluate(&h, 100, &c, None)?["diagnostics"]["initial_matches"],
            1
        );
        Ok(())
    }
}
