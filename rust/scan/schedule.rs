//! Forward-only handoff. Neither the analyst nor an alert can request a quote.
//! Keep only the newest unstarted scan and a short window of public Base heads.
use super::*;
use crate::mandates::{self, Mandate};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Sample {
    pub number: u64,
    pub observations: Vec<Observation>,
}
pub(super) struct Observation {
    pub mandates: Vec<Option<Mandate>>,
    pub plan: Plan,
    pub result: Result<V>,
}
struct Group {
    full: Plan,
    quiet: Plan,
    mandates: Vec<Option<Mandate>>,
    key: String,
}
fn groups(roster: Vec<Mandate>) -> Result<Vec<Group>> {
    let mut groups: Vec<Group> = Vec::new();
    let mut index = HashMap::<String, usize>::new();
    for m in roster.into_iter().filter(|m| m.enabled) {
        let full = m.settings.plan("", true)?;
        let key = serde_json::to_string(&full)?;
        if let Some(&i) = index.get(&key) {
            groups[i].mandates.push(Some(m));
        } else {
            let quiet = m.settings.plan("", false)?;
            index.insert(key.clone(), groups.len());
            groups.push(Group {
                full,
                quiet,
                mandates: vec![Some(m)],
                key,
            });
        }
    }
    // Capture deadline-sensitive Base prices last, then analyze them first.
    groups.sort_by_key(|g| g.full.asset() == "crypto");
    Ok(groups)
}
#[derive(Default)]
pub(super) struct Feed {
    pub pending: Mutex<Option<Sample>>,
    // In timer mode the collector and consumer agree on which public
    // collection started last. None closes admission, not Base rechecks.
    timer: Option<Mutex<Option<u64>>>,
    heads: Mutex<VecDeque<V>>,
    pub closed: AtomicBool,
    pub shutdown: AtomicBool,
}
impl Feed {
    pub fn new(until_idle: bool) -> Self {
        Self {
            timer: until_idle.then(|| Mutex::new(Some(0))),
            ..Self::default()
        }
    }
    fn begin(&self, number: u64) -> bool {
        if let Some(timer) = &self.timer {
            let mut latest = timer.lock().unwrap_or_else(|e| e.into_inner());
            if latest.is_none() {
                return false;
            }
            *latest = Some(number);
        }
        true
    }
    pub fn caught_up(&self, number: u64) -> bool {
        let Some(timer) = &self.timer else {
            return false;
        };
        let mut latest = timer.lock().unwrap_or_else(|e| e.into_inner());
        if *latest != Some(number) {
            return false;
        }
        *latest = None;
        true
    }
    pub fn draining(&self) -> bool {
        self.timer
            .as_ref()
            .is_some_and(|t| t.lock().unwrap_or_else(|e| e.into_inner()).is_none())
    }
    // Keep each question's turn in the current round, but take its newest
    // unstarted capture exactly once. Other questions can share that capture.
    pub fn newer(&self, m: &Mandate) -> Option<(u64, Plan, V)> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let sample = pending.as_mut()?;
        for o in &mut sample.observations {
            if let Some(i) = o.mandates.iter().position(|other| {
                other
                    .as_ref()
                    .is_some_and(|x| x.id == m.id && x.revision() == m.revision())
            }) {
                let bundle = o.result.as_ref().ok()?;
                o.mandates.remove(i);
                return Some((sample.number, o.plan.clone(), bundle.clone()));
            }
        }
        None
    }
    fn publish(&self, sample: Sample) {
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(sample);
    }
    fn record(&self, bundle: &V) {
        let mut heads = self.heads.lock().unwrap_or_else(|e| e.into_inner());
        if heads.len() == 32 {
            heads.pop_front();
        }
        heads.push_back(bundle.clone());
    }
    fn eligible(&self, start: i64, decision: i64, block: u64, clock: i64) -> Option<V> {
        self.heads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|v| {
                let raw = &v["raw_quotes"];
                raw["b"].as_u64().is_some_and(|b| b > block)
                    && raw["t"].as_i64().is_some_and(|t| {
                        t > decision
                            && t >= start + decisions::RECHECK_SECONDS
                            && t <= clock
                            && clock - t < decisions::CAPTURE_AGE
                    })
            })
            .cloned()
    }
    pub fn confirmation(&self, card: &V) -> Option<V> {
        let ts = |k: &str| {
            chrono::DateTime::parse_from_rfc3339(card[k].as_str()?)
                .ok()
                .map(|d| d.timestamp())
        };
        let start = ts("observed_utc")?;
        let decision = ts("created_utc")?;
        let block = card["block"].as_u64()?;
        while !crate::stopping() && now() < start + decisions::RECHECK_AGE {
            let done = self.closed.load(Ordering::Acquire);
            if let Some(v) = self.eligible(start, decision, block, now()) {
                return Some(v);
            }
            if done {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        None
    }
}

// The last successful primary starts a public confirmation window. A regular
// observation at least a minute later can itself serve as the next check.
#[derive(Default)]
struct Checkpoints {
    origin: Option<i64>,
    next: Option<i64>,
}
impl Checkpoints {
    fn primary(&mut self, t: i64) {
        self.origin = Some(t);
        self.next = Some(t + decisions::RECHECK_SECONDS + 1);
    }
    fn due(&mut self, clock: i64) -> bool {
        let (Some(start), Some(next)) = (self.origin, self.next) else {
            return false;
        };
        if clock < next {
            return false;
        }
        let end = start + decisions::RECHECK_AGE;
        let last = end - decisions::CAPTURE_AGE + 1;
        // Skip missed slots if provider or sandbox startup took too long.
        let elapsed = clock - next;
        let step = decisions::RECHECK_SECONDS;
        self.next = (clock < last).then_some((next + (elapsed / step + 1) * step).min(last));
        clock < end
    }
}

pub(super) fn produce(
    feed: &Feed,
    market: &str,
    cycles: u64,
    interval: Option<u64>,
    specialist: bool,
    watch: bool,
) -> Result<()> {
    let mut bursts = collection::Bursts::default();
    let mut checkpoints = Checkpoints::default();
    let mut last_news = std::collections::HashMap::<String, Instant>::new();
    let mut next = Instant::now();
    let mut count = 0;
    let mut parked = false;
    while !crate::stopping() && !feed.shutdown.load(Ordering::Relaxed) {
        let paused = watch && crate::control::paused()?;
        let finished = (cycles != 0 && count >= cycles) || feed.draining();
        if finished && checkpoints.next.is_none() {
            break;
        }
        if parked && !paused {
            next = Instant::now();
        }
        parked = paused;
        if paused && (cycles == 1 || feed.timer.is_some()) && count == 0 {
            break;
        }
        if !finished && !paused && Instant::now() >= next {
            let start = Instant::now();
            let s = Settings::load()?;
            let requested = if watch && market.is_empty() {
                groups(mandates::load()?)?
            } else {
                let full = s.plan(market, true)?;
                vec![Group {
                    key: serde_json::to_string(&full)?,
                    full,
                    quiet: s.plan(market, false)?,
                    mandates: vec![None],
                }]
            };
            if requested.is_empty() {
                if cycles != 0 || feed.timer.is_some() {
                    break;
                }
                next = start + Duration::from_secs(2);
                continue;
            }
            if !feed.begin(count + 1) {
                continue;
            }
            last_news.retain(|key, _| requested.iter().any(|g| g.key == *key));
            count += 1;
            let mut observations = vec![];
            for g in requested {
                if crate::stopping() || feed.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                let news = last_news
                    .get(&g.key)
                    .is_none_or(|t| t.elapsed().as_secs() >= s.news_interval);
                let plan = if news { g.full } else { g.quiet };
                eprintln!("Public cycle {count} · {} · news {news}", plan.asset());
                let result = bursts.collect(&plan, specialist);
                if let Ok(b) = &result {
                    if news {
                        last_news.insert(g.key, start);
                    }
                    if plan.asset() == "crypto"
                        && let Some(t) = b["raw_quotes"]["t"].as_i64()
                        && (now() - decisions::CAPTURE_AGE..=now()).contains(&t)
                    {
                        checkpoints.primary(t);
                        feed.record(b);
                    }
                }
                observations.push(Observation {
                    mandates: g.mandates,
                    plan,
                    result,
                });
            }
            observations.sort_by_key(|o| o.plan.asset() != "crypto");
            // Observe a pause that arrived during collection before handing
            // the result to the consumer (which may immediately resume).
            parked = watch && crate::control::paused()?;
            feed.publish(Sample {
                number: count,
                observations,
            });
            // Anchor to the public clock, skipping missed slots on slow feeds.
            let step = interval.unwrap_or(s.interval);
            next = start + Duration::from_secs((start.elapsed().as_secs() / step + 1) * step);
            collection::expire(s.retention_days)?;
        }
        if checkpoints.due(now()) {
            match collection::live(&Plan::base_only(None), false) {
                Ok(b) => feed.record(&b),
                Err(err) => eprintln!("Public Base checkpoint unavailable: {err:#}"),
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timer_drains_only_after_overlapping_collections_finish() {
        let timer = Feed::new(true);
        assert!(timer.begin(1));
        assert!(timer.begin(2));
        assert!(!timer.caught_up(1));
        assert!(!timer.draining());
        assert!(timer.caught_up(2));
        assert!(!timer.begin(3));
        assert!(!timer.shutdown.load(Ordering::Relaxed));
        let continuous = Feed::new(false);
        assert!(continuous.begin(1));
        assert!(!continuous.caught_up(1));
        assert!(continuous.begin(2));
    }
    #[test]
    fn many_mandates_refresh_without_duplicate_work_or_starvation() -> Result<()> {
        let base = Settings::defaults()?;
        let roster = (0..300)
            .map(|i| Mandate {
                id: i.to_string(),
                name: format!("Study {i}"),
                question: format!("Private question {i}"),
                enabled: true,
                settings: base.clone(),
            })
            .collect::<Vec<_>>();
        let mut grouped = groups(roster.clone())?;
        assert_eq!(grouped.len(), 1);
        let shared = grouped.pop().unwrap();
        let feed = Feed::new(true);
        for number in [2, 3] {
            feed.publish(Sample {
                number,
                observations: vec![Observation {
                    mandates: shared.mandates.clone(),
                    plan: shared.full.clone(),
                    result: Ok(json!({"fresh":number})),
                }],
            });
        }
        let mut changed = roster[1].clone();
        changed.question = "edited".into();
        assert!(feed.newer(&changed).is_none());
        for m in roster.iter().skip(1) {
            let (n, _, v) = feed.newer(m).unwrap();
            assert_eq!(n, 3);
            assert_eq!(v["fresh"], 3);
            assert!(feed.newer(m).is_none());
        }
        let round = feed.pending.lock().unwrap().take().unwrap();
        assert_eq!(round.observations[0].mandates.len(), 1);
        assert_eq!(round.observations[0].mandates[0].as_ref().unwrap().id, "0");
        Ok(())
    }
    #[test]
    fn separate_questions_share_only_identical_public_plans() -> Result<()> {
        let m = Mandate {
            id: "a".into(),
            name: "Private title".into(),
            enabled: true,
            question: "Private canary".into(),
            settings: Settings::defaults()?,
        };
        let mut other = m.clone();
        other.question = "Another question".into();
        other.id = "b".into();
        let mut markets = m.clone();
        markets.settings.markets = vec!["commodities".into(), "prediction-markets".into()];
        let mut paused = m.clone();
        paused.enabled = false;
        paused.settings.markets = vec!["stocks".into()];
        let runs = groups(vec![m, other, markets, paused])?;
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].full.asset(), "all");
        assert_eq!(runs[1].full.asset(), "crypto");
        assert_eq!(runs[1].mandates.len(), 2);
        assert!(runs.iter().all(|g| !g.key.contains("Private")));
        Ok(())
    }
    #[test]
    fn fixed_deadlines_and_no_decision_feedback() {
        let mut c = Checkpoints::default();
        c.primary(1000);
        let times: Vec<_> = (1000..1350).filter(|t| c.due(*t)).collect();
        assert_eq!(times, [1061, 1121, 1181, 1241, 1286]);
        assert_eq!(c.next, None);
        c.primary(1400);
        c.primary(1460);
        assert!(!c.due(1461));
        assert!(c.due(1521));
        assert!(!c.due(1800));
        c.primary(2000);
        assert!(c.due(2160));
        assert_eq!(c.next, Some(2181));
    }
    #[test]
    fn only_fresh_later_heads_and_latest_pending_primary() {
        let feed = Feed::default();
        for n in [1, 2, 3] {
            feed.publish(Sample {
                number: n,
                observations: vec![],
            });
        }
        assert_eq!(feed.pending.lock().unwrap().take().unwrap().number, 3);
        for (b, t) in [(2, 159), (3, 160), (4, 161), (5, 165), (6, 169)] {
            feed.record(&json!({"raw_quotes":{"b":b,"t":t}}));
        }
        assert!(feed.eligible(100, 120, 1, 159).is_none());
        assert_eq!(
            feed.eligible(100, 161, 1, 168).unwrap()["raw_quotes"]["b"],
            5
        );
        assert!(feed.eligible(100, 165, 1, 168).is_none());
        assert!(feed.eligible(100, 120, 1, 185).is_none());
    }
}
