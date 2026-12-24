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
