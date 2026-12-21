//! Replay a local, chronological signal and price panel. No network or model here.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::path::{Path, PathBuf};

#[derive(clap::Args)]
pub struct ScorePanel {
    /// Local JSON signal/target panel. No network or inference.
    panel: PathBuf,
    #[command(flatten)]
    window: super::replay::Window,
}

pub fn score_panel(args: ScorePanel) -> Result<()> {
    let (split, end) = args.window.bounds()?;
    let panel = Panel::load(&args.panel)?;
    let v = json!({"rule":panel.rule(),"exclusive_end":end,"holdout_from":args.window.holdout_from,
        "discovery":panel.score(0,split),"holdout":(split<end).then(||panel.score(split,end)),
        "panel_sha256":crate::digest(serde_json::to_vec(&panel)?)});
    println!("{v:#}");
    Ok(())
}

// Two-sided exact sign test conditional on the days the forecasts disagree.
// Compute the lower tail in log space so a long series does not underflow at k=0.
fn paired_p(a: i64, b: i64) -> Option<f64> {
    let n = a + b;
    if n == 0 {
        return None;
    }
    let mut log_mass = -(n as f64) * std::f64::consts::LN_2;
    let mut tail = log_mass.exp();
    for k in 1..=a.min(b) {
        log_mass += ((n - k + 1) as f64 / k as f64).ln();
        tail += log_mass.exp();
    }
    Some((2. * tail).min(1.))
}

#[derive(Deserialize, Serialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
enum SignalKind {
    #[default]
    Level,
    Change,
}
fn positive() -> i8 {
    1
}

#[derive(Deserialize, Serialize)]
pub(super) struct Panel {
    pub instrument: String,
    #[serde(default)]
    signal_kind: SignalKind,
    #[serde(default = "positive")]
    direction: i8,
    #[serde(default)]
    baseline_offset: i64,
    rows: Vec<Row>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Row {
    day: i64,
    seen: Option<i64>,
    signal: Option<f64>,
    entry: i64,
    exit: i64,
    previous: Option<f64>,
    price: Option<f64>,
    later: Option<f64>,
    source: String,
}

impl Panel {
    pub fn load(path: &Path) -> Result<Self> {
        let panel: Self =
            serde_json::from_reader(std::io::BufReader::new(std::fs::File::open(path)?))?;
        panel.check()?;
        Ok(panel)
    }

    fn check(&self) -> Result<()> {
        ensure!(!self.instrument.trim().is_empty(), "Missing instrument");
        ensure!(
            self.direction == 1 || (self.change() && self.direction == -1),
            "Invalid signal direction"
        );
        let mut previous = None;
        for r in &self.rows {
            ensure!(
                r.day > 0
                    && r.day % 86400 == 0
                    && (0..86400).contains(&self.baseline_offset)
                    && r.day + self.baseline_offset < r.entry
                    && r.entry < r.exit
                    && r.exit - r.day < 86400
                    && previous.is_none_or(|d| r.day > d),
                "Expected one ordered intraday observation per UTC date"
            );
            ensure!(
                r.seen.is_some() == r.signal.is_some()
                    && r.seen.is_none_or(|t| r.day <= t && t < r.entry),
                "Market signal must precede the entry price"
            );
            let floor = if self.change() || self.instrument == "relative" {
                -1.
            } else {
                0.
            };
            ensure!(
                r.signal.is_none_or(|p| (floor..=1.).contains(&p))
                    && [r.previous, r.price, r.later]
                        .into_iter()
                        .flatten()
                        .all(|p| p > 0. && p.is_finite()),
                "Invalid signal or price"
            );
            previous = Some(r.day);
        }
        Ok(())
    }

    fn change(&self) -> bool {
        self.signal_kind == SignalKind::Change
    }

    pub fn rule(&self) -> V {
        let signal = if self.change() {
            format!(
                "Change in event price between the previous UTC day's two 12-hour buckets, multiplied by {}. Positive predicts a rise. Seen is the assumed bucket completion, not a live receipt.",
                self.direction
            )
        } else if self.instrument == "relative" {
            "Gold minus silver Up prices. Positive predicts a rise in the gold/silver futures price ratio.".into()
        } else {
            "Pre-entry probability above 0.5 predicts a rise.".into()
        };
        json!({"instrument":self.instrument,"signal":signal,
            "target":"Direction between UTC hourly opens. This is a proxy return, independent of the contract settlement rule. Archive timestamps cannot prove real-time availability.",
            "controls":format!("Compare always up and momentum from {:02}:{:02} UTC to entry on the same dates. Omit missing values and ties. Paired p assumes independent discordant dates and is unadjusted for repeated tests. No causal or execution inference.",self.baseline_offset/3600,self.baseline_offset/60%60)})
    }

    fn subset(&self, from: i64, end: i64) -> impl Iterator<Item = &Row> {
        self.rows
            .iter()
            .filter(move |r| r.day >= from && r.exit < end)
    }

    pub fn stage(&self, dir: &Path, question: &str, cutoff: i64) -> Result<V> {
        let observations = json!(self.subset(0, cutoff).collect::<Vec<_>>());
        let evidence = self.score(0, cutoff);
        ensure!(evidence["dates"] != 0, "No discovery dates before cutoff");
        crate::save_json(dir.join("observations.json"), &observations)?;
        crate::save_json(
            dir.join("study.json"),
            &json!({
                "question":question,"requested_evidence":crate::evidence::requirements(question),"rule":self.rule(),"evidence":evidence,
                "exclusive_cutoff":cutoff,"time":"Unix seconds UTC. previous is the baseline open, price is entry open and later is exit open."
            }),
        )?;
        Ok(json!({"exclusive_cutoff":cutoff,"evidence":evidence,
            "observations_sha256":crate::digest(serde_json::to_vec(&observations)?)}))
    }

    pub fn score(&self, from: i64, end: i64) -> V {
        let neutral = if self.change() || self.instrument == "relative" {
            0.
        } else {
            0.5
        };
        let mut disagreements = Vec::new();
        let (
            mut dates,
            mut missing,
            mut ties,
            mut up,
            mut correct,
            mut momentum,
            mut wins,
            mut losses,
        ) = (0, 0, 0, 0, 0, 0, 0, 0);
        let (mut no_signal, mut no_price, mut stale, mut n_long, mut long, mut short) =
            (0, 0, 0, 0, 0., 0.);
        for r in self.subset(from, end) {
            no_signal += i64::from(r.signal.is_none());
            no_price += i64::from(r.previous.is_none() || r.price.is_none() || r.later.is_none());
            stale += i64::from(r.seen.is_some_and(|t| r.entry - t > 3600));
            dates += 1;
            let (Some(p), Some(prev), Some(price), Some(later)) =
                (r.signal, r.previous, r.price, r.later)
            else {
                missing += 1;
                continue;
            };
            if p == neutral || price == prev || price == later {
                ties += 1;
                continue;
            }
            let change = (later / price - 1.) * 10000.;
            if p > neutral {
                n_long += 1;
                long += change;
            } else {
                short += change;
            }
            let rise = later > price;
            let hit = (p > neutral) == rise;
            let base = (price > prev) == rise;
            up += i64::from(rise);
            correct += i64::from(hit);
            momentum += i64::from(base);
            if hit != base
                && let Some(at) = chrono::DateTime::from_timestamp(r.day, 0)
            {
                disagreements.push(
                    json!({"date":at.date_naive().to_string(),"correct":if hit{"signal"}else{"momentum"}}),
                );
            }
            wins += i64::from(hit && !base);
            losses += i64::from(!hit && base);
        }
        let n = dates - missing - ties;
        let paired = if n > 0 {
            format!(
                "On identical dates the signal scored {correct}/{n}, momentum {momentum}/{n}, always up {up}/{n}."
            )
        } else {
            String::from("No comparable outcomes.")
        };
        let p = paired_p(wins, losses);
        let conclusion = if n == 0 {
            "Insufficient comparable dates."
        } else if correct <= momentum || correct <= up {
            "No improvement over both controls."
        } else if p.is_none_or(|v| v >= 0.05) {
            "Higher observed hit rate, inconclusive against momentum."
        } else {
            "Exploratory lead over momentum. Check independent dates and multiple testing before relying on it."
        };
        json!({"conclusion":conclusion,"paired_p":p,"missing_signal":no_signal,"missing_price":no_price,
            "signals_older_than_hour":stale,"predicted_up":n_long,
            "mean_return_bps_if_up":(n_long>0).then(||long/n_long as f64),
            "mean_return_bps_if_down":(n>n_long).then(||short/(n-n_long) as f64),
            "comparison":paired,"disagreements":disagreements,"dates":dates,"observed":n,"missing":missing,"ties":ties,
            "signal_correct":correct,"momentum_correct":momentum,"always_up_correct":up,
            "signal_alone_correct":wins,"momentum_alone_correct":losses})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Panel {
        let rows = (1..=5)
            .map(|i| {
                let day = i * 86400;
                Row {
                    day,
                    seen: Some(day + 1),
                    signal: Some(0.6),
                    entry: day + 2,
                    exit: day + 3,
                    previous: Some(101.),
                    price: Some(100.),
                    later: Some(102.),
                    source: format!("day-{i}"),
                }
            })
            .collect();
        Panel {
            instrument: "gold".to_owned(),
            signal_kind: SignalKind::Level,
            direction: 1,
            baseline_offset: 0,
            rows,
        }
    }
    #[test]
    fn same_dates_for_all_predictions_and_no_future_rows() -> Result<()> {
        let mut p = sample();
        p.rows[1].signal = Some(0.5);
        p.rows[2].previous = None;
        p.rows[3].later = Some(99.);
        p.check()?;
        let split = p.rows[4].day;
        let tmp = tempfile::tempdir()?;
        let manifest = p.stage(tmp.path(), "Q", split)?;
        for name in ["observations.json", "study.json"] {
            assert!(!std::fs::read_to_string(tmp.path().join(name))?.contains("day-5"));
        }
        assert_eq!(manifest["evidence"], p.score(0, split));
        let score = p.score(0, split);
        assert_eq!(score["paired_p"], 1.);
        assert_eq!(score["missing_price"], 1);
        assert_eq!(score["missing_signal"], 0);
        for (key,value) in json!({"disagreements":[{"date":"1970-01-02","correct":"signal"},{"date":"1970-01-05","correct":"momentum"}],
            "comparison":"On identical dates the signal scored 1/2, momentum 1/2, always up 1/2.","dates":4,"observed":2,"missing":1,"ties":1,
            "signal_correct":1,"always_up_correct":1,"momentum_correct":1,"signal_alone_correct":1,"momentum_alone_correct":1 }).as_object().unwrap() {
            assert_eq!(&score[key],value);
        }
        assert_eq!(p.score(split, split + 3)["observed"], 0);
        assert_eq!(p.score(split, split + 4)["observed"], 1);
        Ok(())
    }

    #[test]
    fn signed_changes_and_discordant_dates() {
        let mut p = sample();
        p.rows[0].signal = Some(-0.2);
        assert!(p.check().is_err());
        p.signal_kind = SignalKind::Change;
        p.rows[1].signal = Some(0.);
        p.check().unwrap();
        let v = p.score(0, i64::MAX);
        assert_eq!(v["observed"], 4);
        assert_eq!(v["signal_correct"], 3);
        assert_eq!(v["ties"], 1);
        assert_eq!(paired_p(0, 0), None);
        assert!((paired_p(6, 0).unwrap() - 0.03125).abs() < 1e-12);
        assert!((paired_p(3, 2).unwrap() - 1.).abs() < 1e-12);
    }

    #[test]
    fn reject_late_signals_and_duplicate_dates() {
        let mut p = sample();
        p.rows[0].seen = Some(p.rows[0].entry);
        assert!(p.check().is_err());
        let mut p = sample();
        p.rows[1] = p.rows[0].clone();
        assert!(p.check().is_err());
    }
}
