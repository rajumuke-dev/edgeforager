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
    news_interval: u64,
}
fn groups(roster: Vec<Mandate>) -> Result<Vec<Group>> {
    let mut groups: Vec<Group> = Vec::new();
    let mut index = HashMap::<String, usize>::new();
    for m in roster.into_iter().filter(|m| m.enabled) {
        let full = m.settings.plan("", true)?;
        let key = serde_json::to_string(&full)?;
        let news_interval = m.settings.news_interval;
        if let Some(&i) = index.get(&key) {
            groups[i].news_interval = groups[i].news_interval.min(news_interval);
            groups[i].mandates.push(Some(m));
        } else {
            let quiet = m.settings.plan("", false)?;
            index.insert(key.clone(), groups.len());
            groups.push(Group {
                full,
                quiet,
                mandates: vec![Some(m)],
                key,
                news_interval,
            });
        }
    }
    // Capture deadline-sensitive Base prices last, then analyze them first.
    groups.sort_by_key(|g| g.full.asset() == "crypto");
    Ok(groups)
}

const STAGGER_SECONDS: u64 = 90;

struct Slot {
    interval: u64,
    next: Instant,
}

#[derive(Default)]
struct Cadence {
    slots: HashMap<String, Slot>,
}

impl Cadence {
    fn reset(&mut self) {
        self.slots.clear();
    }
    fn due(
        &mut self,
        roster: Vec<Mandate>,
        clock: Instant,
        override_interval: Option<u64>,
        stagger: bool,
    ) -> Vec<Mandate> {
        let mut active: Vec<Mandate> = roster.into_iter().filter(|m| m.enabled).collect();
        active.sort_by(|a, b| {
            a.settings
                .interval
                .cmp(&b.settings.interval)
                .then_with(|| a.id.cmp(&b.id))
        });
        self.slots
            .retain(|id, _| active.iter().any(|m| m.id == *id));
        let mut ready = Vec::new();
        let total = active.len();
        for (idx, m) in active.into_iter().enumerate() {
            let step = override_interval.unwrap_or(m.settings.interval).max(1);
            let slot = self.slots.entry(m.id.clone()).or_insert_with(|| {
                let offset = if stagger && total > 1 && idx > 0 {
                    (idx as u64 * STAGGER_SECONDS).min(step / 2)
                } else {
                    0
                };
                Slot {
                    interval: step,
                    next: clock + Duration::from_secs(offset),
                }
            });
            if slot.interval != step {
                slot.interval = step;
                slot.next = slot.next.min(clock + Duration::from_secs(step));
            }
            if clock >= slot.next {
                let elapsed = clock.saturating_duration_since(slot.next).as_secs();
                slot.next += Duration::from_secs((elapsed / slot.interval + 1) * slot.interval);
                ready.push(m);
            }
        }
        ready
    }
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
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut prev) = pending.take() else {
            *pending = Some(sample);
            return;
        };
        for new_obs in &sample.observations {
            for old_obs in &mut prev.observations {
                old_obs.mandates.retain(|old_m| {
                    !new_obs.mandates.iter().any(|new_m| match (old_m, new_m) {
                        (Some(a), Some(b)) => a.id == b.id,
                        (None, None) => true,
                        _ => false,
                    })
                });
            }
        }
        prev.observations.retain(|o| !o.mandates.is_empty());
        prev.observations.extend(sample.observations);
        prev.observations
            .sort_by_key(|o| o.plan.asset() != "crypto");
        prev.number = sample.number;
        *pending = Some(prev);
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
    let mut cadence = Cadence::default();
    let mut last_news = std::collections::HashMap::<String, Instant>::new();
    let mut next = Instant::now();
    let mut next_roster_poll = Instant::now();
    let mut count = 0;
    let mut parked = false;
    let roster_mode = watch && market.is_empty();
    let stagger = roster_mode && cycles == 0 && feed.timer.is_none() && interval.is_none();
    while !crate::stopping() && !feed.shutdown.load(Ordering::Relaxed) {
        let paused = watch && crate::control::paused()?;
        let finished = (cycles != 0 && count >= cycles) || feed.draining();
        if finished && checkpoints.next.is_none() {
            break;
        }
        if parked && !paused {
            next = Instant::now();
            next_roster_poll = Instant::now();
            cadence.reset();
        }
        parked = paused;
        if paused && (cycles == 1 || feed.timer.is_some()) && count == 0 {
            break;
        }
        let check_now = Instant::now();
        let ready = !finished
            && !paused
            && if roster_mode {
                check_now >= next_roster_poll
            } else {
                check_now >= next
            };
        if ready {
            let start = Instant::now();
            let s = Settings::load()?;
            let (requested, active_keys) = if roster_mode {
                next_roster_poll = start + Duration::from_secs(1);
                let roster = mandates::load()?;
                let enabled_groups = groups(roster.clone())?;
                if enabled_groups.is_empty() {
                    if cycles != 0 || feed.timer.is_some() {
                        break;
                    }
                    next_roster_poll = start + Duration::from_secs(2);
                    continue;
                }
                let active_keys: std::collections::HashSet<String> =
                    enabled_groups.into_iter().map(|g| g.key).collect();
                let due = cadence.due(roster, start, interval, stagger);
                if due.is_empty() {
                    continue;
                }
                (groups(due)?, active_keys)
            } else {
                let full = s.plan(market, true)?;
                let key = serde_json::to_string(&full)?;
                let mut active_keys = std::collections::HashSet::new();
                active_keys.insert(key.clone());
                (
                    vec![Group {
                        key,
                        full,
                        quiet: s.plan(market, false)?,
                        mandates: vec![None],
                        news_interval: s.news_interval,
                    }],
                    active_keys,
                )
            };
            if !feed.begin(count + 1) {
                continue;
            }
            last_news.retain(|key, _| active_keys.contains(key));
            count += 1;
            let mut observations = vec![];
            for g in requested {
                if crate::stopping() || feed.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                let news = last_news
                    .get(&g.key)
                    .is_none_or(|t| t.elapsed().as_secs() >= g.news_interval);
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
            if !roster_mode {
                // Anchor to the public clock, skipping missed slots on slow feeds.
                let step = interval.unwrap_or(s.interval);
                next = start + Duration::from_secs((start.elapsed().as_secs() / step + 1) * step);
            }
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
    #[test]
    fn per_mandate_cadence_and_staggering() -> Result<()> {
        let mut base = Settings::defaults()?;
        base.interval = 300;
        let dex = Mandate {
            id: "dex".into(),
            name: "Base DEX".into(),
            enabled: true,
            question: "Base".into(),
            settings: base.clone(),
        };
        let mut comm = dex.clone();
        comm.id = "comm".into();
        comm.settings.interval = 1200;
        let mut ai = dex.clone();
        ai.id = "ai".into();
        ai.settings.interval = 1800;
        let roster = vec![ai.clone(), comm.clone(), dex.clone()];
        let t0 = Instant::now();
        let mut cadence = Cadence::default();
        let ids = |list: Vec<Mandate>| list.into_iter().map(|m| m.id).collect::<Vec<_>>();
        // At t0 only the shortest-interval mandate fires immediately; others stagger.
        assert_eq!(ids(cadence.due(roster.clone(), t0, None, true)), ["dex"]);
        assert_eq!(
            ids(cadence.due(roster.clone(), t0 + Duration::from_secs(89), None, true)),
            Vec::<String>::new()
        );
        assert_eq!(
            ids(cadence.due(roster.clone(), t0 + Duration::from_secs(90), None, true)),
            ["comm"]
        );
        assert_eq!(
            ids(cadence.due(roster.clone(), t0 + Duration::from_secs(180), None, true)),
            ["ai"]
        );
        // At t0+300 only dex fires again; comm and ai stay on their staggered phases.
        assert_eq!(
            ids(cadence.due(roster.clone(), t0 + Duration::from_secs(300), None, true)),
            ["dex"]
        );
        assert_eq!(
            ids(cadence.due(roster.clone(), t0 + Duration::from_secs(1200), None, true)),
            ["dex"]
        );
        assert_eq!(
            ids(cadence.due(roster.clone(), t0 + Duration::from_secs(1290), None, true)),
            ["comm"]
        );
        // Shortening an interval clamps next_due so the edit takes effect promptly.
        let mut faster_ai = ai.clone();
        faster_ai.settings.interval = 60;
        let updated = vec![dex, comm, faster_ai];
        assert_eq!(
            ids(cadence.due(updated.clone(), t0 + Duration::from_secs(1300), None, true)),
            Vec::<String>::new()
        );
        assert_eq!(
            ids(cadence.due(updated, t0 + Duration::from_secs(1360), None, true)),
            ["ai"]
        );
        Ok(())
    }
    #[test]
    fn publish_merges_distinct_mandates_without_dropping_pending() -> Result<()> {
        let mut comm_settings = Settings::defaults()?;
        comm_settings.markets = vec!["commodities".into()];
        let comm = Mandate {
            id: "comm".into(),
            name: "Commodities".into(),
            enabled: true,
            question: "Gold".into(),
            settings: comm_settings,
        };
        let dex = Mandate {
            id: "dex".into(),
            name: "Base DEX".into(),
            enabled: true,
            question: "Base".into(),
            settings: Settings::defaults()?,
        };
        let feed = Feed::default();
        feed.publish(Sample {
            number: 1,
            observations: vec![Observation {
                mandates: vec![Some(comm.clone())],
                plan: comm.settings.plan("", true)?,
                result: Ok(json!({"n": 1})),
            }],
        });
        feed.publish(Sample {
            number: 2,
            observations: vec![Observation {
                mandates: vec![Some(dex.clone())],
                plan: dex.settings.plan("", true)?,
                result: Ok(json!({"n": 2})),
            }],
        });
        // A newer DEX scan supersedes only the older DEX scan, keeping Commodities intact.
        feed.publish(Sample {
            number: 3,
            observations: vec![Observation {
                mandates: vec![Some(dex.clone())],
                plan: dex.settings.plan("", true)?,
                result: Ok(json!({"n": 3})),
            }],
        });
        let pending = feed.pending.lock().unwrap().take().unwrap();
        assert_eq!(pending.number, 3);
        assert_eq!(pending.observations.len(), 2);
        // Crypto is sorted first for deadline-sensitive analysis.
        assert_eq!(pending.observations[0].plan.asset(), "crypto");
        assert_eq!(pending.observations[0].result.as_ref().unwrap()["n"], 3);
        assert_eq!(pending.observations[1].plan.asset(), "commodities");
        assert_eq!(pending.observations[1].result.as_ref().unwrap()["n"], 1);
        Ok(())
    }
}
