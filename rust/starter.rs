//! A public example. Never copy a user's profile, routes or private instructions.
use crate::plan::Settings;
use anyhow::{Result, bail};
use std::path::Path;

pub const NAME: &str = "Polymarket & Kalshi · Politics, AI and macro";
pub const INTERVAL: u64 = 600;
pub const PROMPT: &str = "Watch Polymarket and Kalshi every 10 minutes? Each scan can make hundreds of public requests, including fixed Google News searches. The watch never calls a model or trades.";

pub fn fresh(home: &Path) -> Result<bool> {
    for file in [
        "profile.json",
        "collection.json",
        "mandates.json",
        "live.json",
        "live-starter.json",
    ] {
        if home.join(file).try_exists()? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn consent(answer: &str) -> Result<bool> {
    match answer.trim().to_ascii_lowercase().as_str() {
        "" | "y" | "yes" => Ok(true),
        "n" | "no" => Ok(false),
        _ => bail!("Please answer yes or no. Setup cancelled."),
    }
}

pub fn settings(retention_days: u64) -> Settings {
    Settings {
        markets: vec!["prediction-markets".into()],
        stocks: vec![],
        commodities: vec![],
        event_ids: vec![],
        event_limit: 30,
        hacker_news: false,
        topics: vec![],
        rss: vec![],
        base_status: false,
        extras: vec!["event-moves".into(), "event-news".into()],
        interval: INTERVAL,
        news_interval: 3600,
        retention_days,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn fresh_detects_any_existing_profile_or_live_file() -> Result<()> {
        for sentinel in [
            "profile.json",
            "collection.json",
            "mandates.json",
            "live.json",
            "live-starter.json",
        ] {
            let dir = tempfile::tempdir()?;
            assert!(fresh(dir.path())?);
            fs::write(dir.path().join(sentinel), "{}")?;
            assert!(!fresh(dir.path())?, "expected {sentinel} to mark non-fresh");
        }
        Ok(())
    }

    #[test]
    fn consent_accepts_default_yes_and_no_and_rejects_other_input() {
        for accepted in ["", " ", "y", "Y", "yes", " YES \n"] {
            assert!(consent(accepted).unwrap(), "{accepted:?}");
        }
        for declined in ["n", "N", "no", " NO "] {
            assert!(!consent(declined).unwrap(), "{declined:?}");
        }
        for invalid in ["maybe", "1", "true", "yep"] {
            assert!(consent(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn starter_settings_build_a_valid_public_plan() -> Result<()> {
        let s = settings(14);
        assert_eq!(s.retention_days, 14);
        assert_eq!(s.interval, INTERVAL);
        let plan = serde_json::to_value(s.plan("", true)?)?;
        assert_eq!(
            plan["extras"],
            serde_json::json!(["event-moves", "event-news"])
        );
        assert_eq!(plan["base"], false);
        Ok(())
    }
}
