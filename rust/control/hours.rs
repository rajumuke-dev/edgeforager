//! Daily wall-clock window on the research host. A missing or null setting
//! leaves existing profiles unrestricted. Never put these times in a public plan.
use super::*;
use chrono::{DateTime, Local, NaiveTime, TimeZone};

const FILE: &str = "research-hours.json";

#[derive(Clone, Copy)]
struct Hours {
    start: NaiveTime,
    end: NaiveTime,
}

impl Hours {
    fn parse(value: &Value) -> Result<Option<Self>> {
        if value.is_null() {
            return Ok(None);
        }
        let time = |key: &str| -> Result<NaiveTime> {
            let text = value[key]
                .as_str()
                .context("Supply both start and end times.")?;
            let t = NaiveTime::parse_from_str(text, "%H:%M").context("Use 24-hour HH:MM times.")?;
            ensure!(
                t.format("%H:%M").to_string() == text,
                "Use 24-hour HH:MM times."
            );
            Ok(t)
        };
        let start = time("start")?;
        let end = time("end")?;
        ensure!(start != end, "Choose different start and end times.");
        Ok(Some(Self { start, end }))
    }

    fn contains(self, now: NaiveTime) -> bool {
        if self.start < self.end {
            self.start <= now && now < self.end
        } else {
            now >= self.start || now < self.end
        }
    }

    // Start a fresh health interval each morning, even when the host slept
    // through all of the suppressed health checks. Use the local calendar so
    // a night spanning a daylight saving change need not be exactly 24 hours.
    fn opening(self, now: DateTime<Local>) -> Option<i64> {
        let mut date = now.date_naive();
        if now.time() < self.start {
            date = date.pred_opt()?;
        }
        Local
            .from_local_datetime(&date.and_time(self.start))
            .earliest()?
            .timestamp_nanos_opt()
    }
}

fn load() -> Result<Option<Hours>> {
    match File::open(state().join(FILE)) {
        Ok(file) => Hours::parse(&serde_json::from_reader(file)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn open() -> Result<bool> {
    Ok(load()?.is_none_or(|h| h.contains(Local::now().time())))
}

pub(super) fn epoch() -> i64 {
    let opening = load().ok().flatten().and_then(|h| h.opening(Local::now()));
    super::modified(FILE).max(opening.unwrap_or_default())
}

fn settings(hours: Option<Hours>) -> Value {
    json!(hours.map(|h| json!({
        "start": h.start.format("%H:%M").to_string(),
        "end": h.end.format("%H:%M").to_string(),
    })))
}

pub(crate) fn status() -> Result<Value> {
    let hours = load()?;
    let now = Local::now();
    Ok(json!({
        "window": settings(hours),
        "open": hours.is_none_or(|h| h.contains(now.time())),
        "host_time": now.format("%H:%M (UTC%:z)").to_string(),
    }))
}

pub(crate) fn set(window: &Value, previous: Option<&Value>) -> Result<()> {
    let writer = lock("research-mode.lock")?;
    writer.lock()?;
    if let Some(previous) = previous {
        ensure!(
            previous == &settings(load()?),
            "Working hours changed. Reload before editing."
        );
    }
    save_json(state().join(FILE), &settings(Hours::parse(window)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn daily_and_overnight_boundaries() -> Result<()> {
        let day = Hours::parse(&json!({"start":"08:00","end":"20:00"}))?.unwrap();
        let night = Hours {
            start: day.end,
            end: day.start,
        };
        for (time, active) in [
            ("00:00:00", false),
            ("07:59:59", false),
            ("08:00:00", true),
            ("19:59:59", true),
            ("20:00:00", false),
            ("23:59:59", false),
        ] {
            let t = time.parse()?;
            assert_eq!(day.contains(t), active);
            assert_eq!(night.contains(t), !active);
        }
        Ok(())
    }

    #[test]
    fn reject_ambiguous_or_invalid_hours() {
        for end in ["08:00", "8:00", "24:00", "12:60", "20:00:01", ""] {
            assert!(Hours::parse(&json!({"start":"08:00","end":end})).is_err());
        }
        assert!(Hours::parse(&json!({})).is_err());
        assert!(Hours::parse(&Value::Null).unwrap().is_none());
    }
}
