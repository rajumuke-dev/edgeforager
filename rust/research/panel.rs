//! Replay a local, chronological signal and price panel. No network or model here.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::path::Path;

#[derive(Deserialize, Serialize)]
pub(super) struct Panel {
    pub instrument: String,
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
        let mut previous = None;
        for r in &self.rows {
            ensure!(
                r.day > 0
                    && r.day % 86400 == 0
                    && r.day < r.entry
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
            let floor = if self.instrument == "relative" {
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

    pub fn rule(&self) -> V {
        let relative = self.instrument == "relative";
        json!({"instrument":self.instrument,
            "signal":if relative {"Gold minus silver Up prices. Positive predicts a rise in the gold/silver futures price ratio (gold outperforming silver)."}
                else {"Last pre-entry Polymarket daily Up price above 0.5 predicts a rising futures proxy."},
            "target":"Direction from entry to exit hourly open (UTC). The contract settles on a DIFFERENT window. Archive timestamps cannot prove real-time availability.",
            "controls":"Compare always up and direction from UTC midnight to entry on the same dates. Omit missing values and ties. Missing trades may select unusual days."})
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
                "question":question,"rule":self.rule(),"evidence":evidence,
                "exclusive_cutoff":cutoff,"time":"Unix seconds UTC. previous is midnight open, price is entry open and later is exit open."
            }),
        )?;
        Ok(json!({"exclusive_cutoff":cutoff,"evidence":evidence,
            "observations_sha256":crate::digest(serde_json::to_vec(&observations)?)}))
    }

    pub fn score(&self, from: i64, end: i64) -> V {
        let neutral = if self.instrument == "relative" {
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
        for r in self.subset(from, end) {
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
        json!({"comparison":paired,"disagreements":disagreements,"dates":dates,"observed":n,"missing":missing,"ties":ties,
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
        assert_eq!(
            p.score(0, split),
            json!({"disagreements":[{"date":"1970-01-02","correct":"signal"},{"date":"1970-01-05","correct":"momentum"}],
            "comparison":"On identical dates the signal scored 1/2, momentum 1/2, always up 1/2.","dates":4,"observed":2,"missing":1,"ties":1,
            "signal_correct":1,"always_up_correct":1,"momentum_correct":1,"signal_alone_correct":1,"momentum_alone_correct":1})
        );
        assert_eq!(p.score(split, split + 3)["observed"], 0);
        assert_eq!(p.score(split, split + 4)["observed"], 1);
        Ok(())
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
