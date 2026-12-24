//! Independent timer. Only fixed wording, aggregate counts and verified
//! numeric fields leave the host. Never forward a model response or error.
use super::*;
use crate::{
    control, digest,
    mandates::{self, Mandate},
    profile,
};
use chrono::{Datelike, Timelike};
use std::io::{BufRead, BufReader};

fn label(m: &Mandate) -> &'static str {
    let has = |s: &str| m.settings.markets.iter().any(|v| v == s);
    match (
        has("crypto"),
        has("stocks"),
        has("commodities"),
        has("prediction-markets"),
    ) {
        (true, false, false, false) => "Base",
        (false, true, false, false) => "Stocks",
        (false, false, true, true) => "Futures and events",
        (false, false, true, false) => "Futures",
        (false, false, false, true) => "Events",
        _ => "Mixed markets",
    }
}
fn seconds(v: &Value) -> i64 {
    stamp(v).unwrap_or_default() / 1000
}

// Stale closes are normal overnight. Only page for persistent stock staleness
// in the weekday overlap of standard and daylight US trading hours.
pub(crate) fn expected_close(stock: bool, clock: i64) -> bool {
    let Some(t) = DateTime::from_timestamp(clock, 0) else {
        return false;
    };
    stock && (t.weekday().number_from_monday() > 5 || !(15..20).contains(&t.hour()))
}

fn health_step(
    previous: &Value,
    run: &Value,
    interval: i64,
    clock: i64,
    epoch: i64,
) -> (Value, Option<String>) {
    let since = previous["since"].as_i64().unwrap_or(clock);
    let current = seconds(&run["time"]) >= epoch / 1_000_000_000
        && seconds(&run["time"]) <= clock
        && (run["epoch"].is_null() || run["epoch"] == epoch);
    let status = if current { strval(&run["status"]) } else { "" };
    let ok = matches!(status, "Completed" | "Waiting for market");
    let baseline = seconds(&run["last_success"]);
    let mut last = previous["last_ok"].as_i64().unwrap_or({
        if current && baseline > 0 && baseline >= epoch / 1_000_000_000 && baseline <= clock {
            baseline
        } else {
            since
        }
    });
    if current {
        last = last.max(baseline.min(clock));
        if ok {
            last = last.max(seconds(&run["time"]));
        }
    }
    let overdue = clock - last >= (interval * 2 + 300).max(900);
    let failed = current && run["epoch"] == epoch && run["failures"].as_u64().unwrap_or(0) >= 3;
    let open = previous["open"] == true;
    let mut next = json!({"since":since,"last_ok":last,"open":open});
    let event = if (overdue || failed) && !open {
        let cause = match status {
            "Deferred" if run["deferred"]["reason"] == "Memory pressure" => {
                "insufficient model memory"
            }
            "Deferred" | "Temperature limit reached" => "cooling or resource limit",
            "Stale prices" => "prices remain stale",
            "Missing prices" => "missing prices",
            "Collection failed" => "collection failures",
            "Analysis failed" if run["category"] == "Memory pressure" => {
                "insufficient model memory"
            }
            "Analysis failed" => "analysis failures",
            "Model context exceeded" => "model context limit",
            "Validation failed" => "validation failures",
            _ => "scheduled check overdue",
        };
        next["open"] = json!(true);
        next["opened"] = json!(clock);
        Some(format!(
            "Attention · {cause}. {} min without a successful check.",
            (clock - last).max(0) / 60
        ))
    } else if open
        && ok
        && !overdue
        && seconds(&run["time"]) > previous["opened"].as_i64().unwrap_or(0)
    {
        next["open"] = json!(false);
        Some(
            if status == "Waiting for market" {
                "Collection recovered. Waiting for fresh market prices."
            } else {
                "Recovered. A new decision completed."
            }
            .into(),
        )
    } else {
        if open {
            next["opened"] = previous["opened"].clone();
        }
        None
    };
    (next, event)
}

fn health(
    root: &Path,
    roster: &[Mandate],
    old: &Value,
    epoch: i64,
    clock: i64,
    private: bool,
) -> Result<(Value, String)> {
    let mut next = json!({"epoch":epoch,"checks":{}});
    let mut messages = vec![];
    for (i, m) in roster.iter().enumerate().filter(|(_, m)| m.enabled) {
        let rev = m.revision();
        let file = root
            .join("audit/runs")
            .join(format!("{}.json", digest(&m.id)));
        let run = if file.try_exists()? {
            read_json(file).unwrap_or_default()
        } else {
            Value::Null
        };
        let r = if run["revision"] == rev {
            &run
        } else {
            &Value::Null
        };
        let prior = if old["epoch"] == epoch {
            &old["checks"][&rev]
        } else {
            &Value::Null
        };
        let (v, msg) = health_step(prior, r, m.settings.interval as i64, clock, epoch);
        next["checks"][&rev] = v;
        if let Some(msg) = msg {
            let name = if private { "Monitor" } else { label(m) };
            messages.push(format!("{name} #{} · {msg}", i + 1));
        }
    }
    let text = if messages.is_empty() {
        String::new()
    } else {
        format!(
            "EdgeForager · Scan health\n{}\nOpen Activity for details.",
            messages.join("\n")
        )
    };
    Ok((next, text))
}

#[derive(Default)]
struct Totals {
    runs: usize,
    review: usize,
    reject: usize,
    insufficient: usize,
    stale: usize,
    failed: usize,
    deferred: usize,
    sent: usize,
    incomplete: usize,
    price_checks: usize,
    moves: usize,
    base_checks: usize,
    positive: usize,
    biggest: std::collections::BTreeMap<String, f64>,
}
impl Totals {
    fn record(&mut self, root: &Path, r: &Value) {
        self.runs += 1;
        if let Some(m) = r["event_moves"].as_object() {
            self.price_checks += 1;
            self.moves += m.get("triggered").and_then(Value::as_u64).unwrap_or(0) as usize;
            self.sent += m.get("sent").and_then(Value::as_u64).unwrap_or(0) as usize;
            if r["status"] != "Completed" {
                self.incomplete += 1
            }
            return;
        }
        match strval(&r["status"]) {
            "Waiting for market" | "Stale prices" | "Missing prices" => {
                self.stale += 1;
                return;
            }
            "Deferred" => {
                self.deferred += 1;
                return;
            }
            "Completed" => {}
            _ => {
                self.failed += 1;
                return;
            }
        }
        match strval(&r["verdict"]) {
            "REVIEW" => self.review += 1,
            "REJECT" => self.reject += 1,
            _ => self.insufficient += 1,
        }
        let id = strval(&r["card_id"]);
        if !id.starts_with("card-")
            || id.len() > 250
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        {
            return;
        }
        let load =
            |dir: &str| read_json(root.join(dir).join(format!("{id}.json"))).unwrap_or_default();
        let d = load("delivery");
        if d["card_id"] == id && d["sent"] == true {
            self.sent += 1;
        }
        let c = load("cards");
        if c["card_id"] != id || c["mandate_id"] != r["mandate_id"] || c["source_mode"] != LIVE {
            return;
        }
        let a = &c["alpha_metrics"];
        if a["evidence_incomplete"] == true {
            self.incomplete += 1;
        }
        if let Some(net) = number(&c["authoritative_numbers"]["net_usdc"]) {
            self.base_checks += 1;
            self.positive += usize::from(net > 0.);
        }
        for row in rows(&a["ranked_universe"]) {
            let symbol = strval(&row["symbol"]);
            if !matches!(strval(&row["asset_class"]), "stocks" | "commodities")
                || symbol.is_empty()
                || symbol.len() > 16
                || !symbol
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || b".=-".contains(&c))
                || !crate::evidence::fresh_at(&row["observed_ts"], 3600, seconds(&r["captured"]))
            {
                continue;
            }
            if let Some(v) = number(&row["change_pct"])
                && self.biggest.get(symbol).is_none_or(|n| v.abs() > n.abs())
            {
                self.biggest.insert(symbol.into(), v);
            }
        }
    }
    fn line(&self) -> String {
        if self.runs == 0 {
            return "No checks recorded.".into();
        }
        let mut s = format!(
            "{} checks · {} for review · {} rejected · {} inconclusive · {} alerts sent",
            self.runs, self.review, self.reject, self.insufficient, self.sent
        );
        if self.price_checks == self.runs {
            s = format!(
                "{} price checks · {} qualifying moves · {} alerts sent",
                self.price_checks, self.moves, self.sent
            );
        } else if self.price_checks > 0 {
            s.push_str(&format!(
                " · {} price checks · {} qualifying moves",
                self.price_checks, self.moves
            ));
        }
        for (n, what) in [
            (self.stale, "waiting for prices"),
            (self.failed, "failed"),
            (self.deferred, "deferred"),
            (self.incomplete, "checks with evidence gaps"),
        ] {
            if n > 0 {
                s.push_str(&format!(" · {n} {what}"));
            }
        }
        if self.base_checks > 0 {
            s.push_str(&format!(
                "\n{} of {} initial quotes cleared modeled costs.",
                self.positive, self.base_checks
            ));
        }
        if !self.biggest.is_empty() {
            let moves = self
                .biggest
                .iter()
                .take(8)
                .map(|(sym, v)| format!("{sym} {v:+.3}%"))
                .collect::<Vec<_>>();
            s.push_str(&format!(
                "\nLargest moves from the reference close · {}",
                moves.join(", ")
            ));
        }
        s
    }
}

fn daily(root: &Path, roster: &[Mandate], end: i64, private: bool) -> Result<String> {
    let day = DateTime::from_timestamp(end - 1, 0)
        .context("Invalid day")?
        .date_naive();
    if private {
        return Ok(format!(
            "EdgeForager · Daily summary\n{day} UTC\nYour private findings are available on the local dashboard."
        ));
    }
    let mut totals: Vec<_> = roster.iter().map(|_| Totals::default()).collect();
    let path = root.join("audit/mandate_runs.jsonl");
    let mut invalid = 0;
    if path.try_exists()? {
        for line in BufReader::new(fs::File::open(path)?).lines() {
            let Ok(r) = serde_json::from_str::<Value>(&line?) else {
                invalid += 1;
                continue;
            };
            if !(end - 86400..end).contains(&seconds(&r["time"])) {
                continue;
            }
            if let Some(i) = roster
                .iter()
                .position(|m| m.enabled && r["mandate_id"] == m.id)
            {
                totals[i].record(root, &r);
            }
        }
    }
    let mut text = format!("EdgeForager · Daily findings\n{day} UTC");
    for (i, m) in roster.iter().enumerate().filter(|(_, m)| m.enabled) {
        text.push_str(&format!(
            "\n\n{} #{}\n{}",
            label(m),
            i + 1,
            totals[i].line()
        ));
    }
    if invalid > 0 {
        text.push_str("\nSome run records could not be read.");
    }
    text.push_str("\n\nScheduled checks only. Open Findings for the full record.");
    Ok(text)
}

fn allowed(n: &Value) -> bool {
    n["delivery"] != "muted" && n["channel"] == "telegram" && telegram::authorized(n)
}

pub(super) fn command(summary: bool, notify: bool) -> Result<()> {
    let root = state();
    let lock = fs::File::options()
        .append(true)
        .create(true)
        .open(root.join("monitor.lock"))?;
    lock.lock()?;
    let n = notifications(&profile()?["notifications"])?;
    let route = telegram::identity(&n);
    let kind = if summary { "daily" } else { "health" };
    let path = root.join(format!("audit/{kind}-delivery.json"));
    let mut old = if path.try_exists()? {
        read_json(&path)?
    } else {
        Value::Null
    };
    if old["route"] != route {
        old = Value::Null;
    }
    let roster = mandates::load()?;
    let epoch = control::epoch();
    let clock = now();
    let end = clock.div_euclid(86400) * 86400;
    let private = n["scheduled_only"] == true;
    if !control::enabled()? || !roster.iter().any(|m| m.enabled) || (notify && !allowed(&n)) {
        println!("Monitoring suppressed.");
        if notify && !summary {
            save_json(path, &json!({}))?;
        }
        return Ok(());
    }
    let (mut next, body) = if summary {
        if notify && old["day_end"] == end {
            return Ok(());
        }
        (json!({"day_end":end}), daily(&root, &roster, end, private)?)
    } else {
        health(&root, &roster, &old, epoch, clock, private)?
    };
    if !notify {
        println!(
            "{}",
            if body.is_empty() {
                "No new health notices."
            } else {
                &body
            }
        );
        return Ok(());
    }
    next["route"] = json!(route);
    next["checked"] = json!(clock);
    if body.is_empty() {
        next["last_delivery"] = old["last_delivery"].clone();
        return save_json(path, &next);
    }
    ensure!(
        body.encode_utf16().count() < 4000,
        "Report exceeds safe Telegram length"
    );
    let current = notifications(&profile()?["notifications"])?;
    if current != n
        || control::epoch() != epoch
        || !control::enabled()?
        || !allowed(&current)
        || mandates::load()?
            .iter()
            .map(Mandate::revision)
            .ne(roster.iter().map(Mandate::revision))
    {
        return Ok(());
    }
    // Reserve the transition before passing it to Telegram. A lost response
    // must not cause duplicates on the next timer tick.
    next["last_delivery"] = json!({"time":clock,"status":"reserved"});
    save_json(&path, &next)?;
    let result = alerts::send(&current, &body);
    if matches!(result, "failed" | "unauthorized" | "invalid-config") {
        next = old;
        if !next.is_object() {
            next = json!({});
        }
        next["route"] = json!(route);
    }
    next["last_delivery"] = json!({"time":clock,"status":result});
    save_json(path, &next)?;
    ensure!(result == "sent", "Telegram {kind} delivery {result}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn date(sec: i64) -> String {
        DateTime::from_timestamp(sec, 0).unwrap().to_rfc3339()
    }
    fn monitor() -> Mandate {
        let mut settings = crate::plan::Settings::defaults().unwrap();
        settings.markets = vec!["stocks".to_owned()];
        settings.interval = 300;
        Mandate {
            id: "a".into(),
            name: "secret mandate".into(),
            question: "private".into(),
            enabled: true,
            settings,
        }
    }
    #[test]
    fn repeated_failures_and_resume_are_deduplicated() {
        let epoch = 1_000_000_000_000i64;
        let mut r = json!({"status":"Deferred","time":date(1300),"failures":2,"epoch":epoch,"deferred":{"reason":"Memory pressure"}});
        let (a, msg) = health_step(&Value::Null, &r, 300, 1300, epoch);
        assert!(msg.is_none());
        r["failures"] = json!(3);
        let (b, msg) = health_step(&a, &r, 300, 1600, epoch);
        assert!(msg.unwrap().contains("memory"));
        assert!(health_step(&b, &r, 300, 1900, epoch).1.is_none());
        r["time"] = json!(date(1901));
        r["status"] = json!("Completed");
        r["failures"] = json!(0);
        let (c, msg) = health_step(&b, &r, 300, 1902, epoch);
        assert!(msg.unwrap().contains("Recovered"));
        assert!(health_step(&c, &r, 300, 1930, epoch).1.is_none());
    }
    #[test]
    fn silence_raises_one_notice_and_pause_or_revision_resets_grace() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut roster = [monitor()];
        let poll = |roster: &[Mandate], old: &Value, epoch, t| {
            health(tmp.path(), roster, old, epoch, t, false).unwrap()
        };
        let (start, _) = poll(&roster, &Value::Null, 0, 100);
        assert!(poll(&roster, &start, 0, 999).1.is_empty());
        let (open, message) = poll(&roster, &start, 0, 1000);
        assert!(message.contains("overdue") && !message.contains("secret"));
        assert!(poll(&roster, &open, 0, 2000).1.is_empty());
        assert!(poll(&roster, &start, 1_000_000_000_000, 2000).1.is_empty());
        roster[0].question = "new".into();
        assert!(poll(&roster, &start, 0, 2000).1.is_empty());
        roster[0].enabled = false;
        assert!(poll(&roster, &start, 0, 2000).1.is_empty());
        Ok(())
    }
    #[test]
    fn daily_boundary_and_privacy() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let m = monitor();
        for (i, t) in [86399, 86400, 87000, 88000, 172800].into_iter().enumerate() {
            let status = [
                "Completed",
                "Completed",
                "Waiting for market",
                "Deferred",
                "Collection failed",
            ][i];
            memory::append(
                &root.join("runs"),
                &json!({"time":date(t),"mandate_id":"a","status":status,"verdict":"REJECT","card_id":"card-1"}),
            )?;
        }
        fs::create_dir(root.join("audit"))?;
        fs::rename(root.join("runs"), root.join("audit/mandate_runs.jsonl"))?;
        save_json(
            root.join("cards/card-1.json"),
            &json!({"source_mode":LIVE,"card_id":"card-1","mandate_id":"a","analyst_summary":"private text","authoritative_numbers":{"net_usdc":-0.012345}}),
        )?;
        let day = daily(root, std::slice::from_ref(&m), 172800, false)?;
        assert!(
            day.contains("3 checks")
                && day.contains("1 rejected")
                && day.contains("1 deferred")
                && day.contains("1 waiting for prices")
        );
        assert!(
            day.contains("0 of 1 initial quotes")
                && !day.contains("-0.012345")
                && !day.contains("private")
                && !day.contains("secret")
        );
        assert!(!daily(root, std::slice::from_ref(&m), 172800, true)?.contains("USDC"));
        assert!(daily(root, &[m], 345600, false)?.contains("No checks"));
        Ok(())
    }
}
