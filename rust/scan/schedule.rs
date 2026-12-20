//! Forward-only handoff. Neither the analyst nor an alert can request a quote.
//! Keep only the newest unstarted scan and a short window of public Base heads.
use super::*;
use std::{
    collections::VecDeque,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Sample {
    pub number: u64,
    pub plan: Plan,
    pub result: Result<V>,
}
#[derive(Default)]
pub(super) struct Feed {
    pub pending: Mutex<Option<Sample>>,
    heads: Mutex<VecDeque<V>>,
    pub closed: AtomicBool,
    pub shutdown: AtomicBool,
}
impl Feed {
    fn publish(&self, sample: Sample) {
        *self.pending.lock().unwrap() = Some(sample);
    }
    fn record(&self, bundle: &V) {
        let mut heads = self.heads.lock().unwrap();
        if heads.len() == 32 {
            heads.pop_front();
        }
        heads.push_back(bundle.clone());
    }
    fn eligible(&self, start: i64, decision: i64, block: u64, clock: i64) -> Option<V> {
        self.heads
            .lock()
            .unwrap()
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
    let mut last_news = None::<(String, Instant)>;
    let mut next = Instant::now();
    let mut count = 0;
    let mut parked = false;
    while !crate::stopping() && !feed.shutdown.load(Ordering::Relaxed) {
        let paused = watch && crate::control::paused()?;
        let finished = cycles != 0 && count >= cycles;
        if finished && checkpoints.next.is_none() {
            break;
        }
        if parked && !paused {
            next = Instant::now();
        }
        parked = paused;
        if paused && cycles == 1 && count == 0 {
            break;
        }
        if !finished && !paused && Instant::now() >= next {
            let start = Instant::now();
            let s = Settings::load()?;
            let full = s.plan(market, true)?;
            let key = serde_json::to_string(&full)?;
            let news = last_news
                .as_ref()
                .is_none_or(|(k, t)| *k != key || t.elapsed().as_secs() >= s.news_interval);
            let plan = if news { full } else { s.plan(market, false)? };
            count += 1;
            eprintln!("Public cycle {count} · {} · news {news}", plan.asset());
            let result = bursts.collect(&plan, specialist);
            if let Ok(b) = &result {
                if news {
                    last_news = Some((key, start));
                }
                if plan.asset() == "crypto" {
                    let t = b["raw_quotes"]["t"].as_i64().context("Missing Base time")?;
                    if (now() - decisions::CAPTURE_AGE..=now()).contains(&t) {
                        checkpoints.primary(t);
                        feed.record(b);
                    }
                }
            }
            // Observe a pause that arrived during collection before handing
            // the result to the consumer (which may immediately resume).
            parked = watch && crate::control::paused()?;
            feed.publish(Sample {
                number: count,
                plan,
                result,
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
                plan: Plan::base_only(None),
                result: Ok(json!({})),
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
