//! Only Plan crosses the public boundary. Settings also hold disabled lists and
//! local scheduling preferences, neither of which belongs in a worker request.
use crate::{home, profile, read_json, root, save_json};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

pub const MARKETS: [(&str, &str); 4] = [
    ("stocks", "equities-public"),
    ("commodities", "futures-energy"),
    ("prediction-markets", "polymarket"),
    ("crypto", "base-dex"),
];
pub const EXTRAS: [&str; 9] = [
    "event-moves",
    "event-news",
    "downloads",
    "tech-index",
    "releases",
    "macro",
    "books",
    "execution",
    "reference",
];
pub const RSS: [(&str, &str); 12] = [
    ("anthropic", "https://www.anthropic.com/news"),
    ("openai", "https://openai.com/news/rss.xml"),
    (
        "google-ai",
        "https://blog.google/innovation-and-ai/technology/ai/rss/",
    ),
    ("huggingface", "https://huggingface.co/blog/feed.xml"),
    (
        "coreweave",
        "https://investors.coreweave.com/rss/pressrelease.aspx",
    ),
    (
        "oracle",
        "https://investor.oracle.com/rss/pressrelease.aspx",
    ),
    (
        "lab-usage",
        "https://news.google.com/rss/search?q=%28%22billion+users%22+OR+%22million+users%22+OR+%22trillion+tokens%22+OR+%22weekly+active+users%22+OR+%22monthly+active+users%22+OR+%22tokens+per+day%22%29+%28ChatGPT+OR+Claude+OR+Gemini+OR+OpenAI+OR+Anthropic%29+when%3A14d&hl=en-US&gl=US&ceid=US:en",
    ),
    ("cpi", "https://www.bls.gov/feed/cpi.rss"),
    ("jobs", "https://www.bls.gov/feed/empsit.rss"),
    (
        "markets",
        "https://www.cnbc.com/id/100003114/device/rss/rss.html",
    ),
    ("fed", "https://www.federalreserve.gov/feeds/press_all.xml"),
    ("hn", "https://news.ycombinator.com/rss"),
];
pub fn split(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}
pub fn select(interests: &[String], venues: &[String]) -> Result<Vec<String>> {
    ensure!(
        interests
            .iter()
            .all(|s| s == "all" || MARKETS.iter().any(|m| s == m.0)),
        "Unknown market"
    );
    ensure!(
        venues
            .iter()
            .all(|s| s == "kalshi" || MARKETS.iter().any(|m| s == m.1)),
        "Unknown venue"
    );
    let markets: Vec<_> = MARKETS
        .iter()
        .filter(|(a, v)| {
            interests.iter().any(|s| s == "all" || s == a)
                && (venues.is_empty()
                    || venues
                        .iter()
                        .any(|s| s == v || (*a == "prediction-markets" && s == "kalshi")))
        })
        .map(|m| m.0.to_string())
        .collect();
    ensure!(
        !markets.is_empty(),
        "No matching markets and venues. Choose at least one matching pair."
    );
    Ok(markets)
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub markets: Vec<String>,
    pub stocks: Vec<String>,
    pub commodities: Vec<String>,
    pub event_ids: Vec<String>,
    pub event_limit: usize,
    pub hacker_news: bool,
    pub topics: Vec<String>,
    pub rss: Vec<String>,
    #[serde(default)]
    pub extras: Vec<String>,
    pub base_status: bool,
    pub interval: u64,
    pub news_interval: u64,
    pub retention_days: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub stocks: Vec<String>,
    pub commodities: Vec<String>,
    pub event_ids: Vec<String>,
    pub event_limit: usize,
    pub base: bool,
    pub base_status: bool,
    pub topics: Vec<String>,
    pub rss: Vec<String>,
    #[serde(default)]
    pub extras: Vec<String>,
    pub pinned: Option<u64>,
    pub quotes_only: bool,
}
fn list(items: &[String], max: usize, ok: impl Fn(&str) -> bool) -> bool {
    items.len() <= max
        && items.iter().collect::<HashSet<_>>().len() == items.len()
        && items.iter().all(|s| !s.is_empty() && ok(s))
}
fn check_symbols(items: &[String]) -> bool {
    list(items, 32, |s| {
        s.len() <= 24
            && s.bytes().any(|c| c.is_ascii_alphanumeric())
            && s.bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || b".-^=".contains(&c))
    })
}
fn feeds(ids: &[String], limit: usize, topics: &[String], rss: &[String]) -> Result<()> {
    ensure!(
        limit <= 30
            && list(ids, 30, |s| s.len() <= 18
                && s.bytes().all(|b| b.is_ascii_digit())),
        "Use up to 30 distinct numeric Polymarket event IDs and a limit of 1–30"
    );
    ensure!(
        list(topics, 12, |s| s.len() <= 96
            && s.trim() == s
            && s.chars()
                .all(|c| c.is_alphanumeric() || " .&+#'-_".contains(c))),
        "Use up to 12 distinct short public search terms (96 bytes each)"
    );
    ensure!(
        list(rss, RSS.len(), |s| RSS.iter().any(|m| s == m.0)),
        "Unknown RSS feed. Select an approved source in Data feeds."
    );
    Ok(())
}
fn catalog() -> Result<Value> {
    read_json(root().join("config/sources.json"))
}
impl Settings {
    pub fn defaults() -> Result<Self> {
        let src = catalog()?;
        let symbols = |id: &str| -> Result<Vec<String>> {
            src["venues"][id]["fixed_universe"]
                .as_array()
                .context("Missing universe")?
                .iter()
                .map(|r| Ok(r["symbol"].as_str().context("Expected symbol")?.to_owned()))
                .collect()
        };
        Ok(Self {
            markets: vec!["crypto".into()],
            stocks: symbols("equities-public")?,
            commodities: symbols("futures-energy")?,
            event_ids: vec![],
            event_limit: src["venues"]["polymarket"]["limit"]
                .as_u64()
                .context("Missing limit")? as usize,
            hacker_news: true,
            topics: vec![],
            rss: vec![],
            extras: vec![],
            base_status: true,
            interval: 60,
            news_interval: 60,
            retention_days: 0,
        })
    }
    pub fn load() -> Result<Self> {
        let path = home().join("collection.json");
        let mut s: Self = if path.try_exists()? {
            serde_json::from_value(read_json(path)?)?
        } else {
            Self::defaults()?
        };
        if !home().join("collection.json").exists() && home().join("profile.json").exists() {
            let p = profile()?;
            let ints: Vec<String> = serde_json::from_value(p["interests"].clone())?;
            let venues: Vec<String> = serde_json::from_value(p["venues"].clone())?;
            s.markets = select(&ints, &venues)?;
        }
        s.validate()?;
        Ok(s)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            list(&self.markets, 4, |s| MARKETS.iter().any(|m| s == m.0))
                && !self.markets.is_empty(),
            "Choose at least one distinct market"
        );
        ensure!(
            check_symbols(&self.stocks) && check_symbols(&self.commodities),
            "Use up to 32 distinct uppercase ticker symbols per market"
        );
        for (key, symbols) in [("stocks", &self.stocks), ("commodities", &self.commodities)] {
            ensure!(
                !self.has(key) || !symbols.is_empty(),
                "Select at least one {key} ticker"
            )
        }
        ensure!(self.event_limit > 0, "Event limit must be positive");
        ensure!(
            (1..=86400).contains(&self.interval)
                && (1..=604800).contains(&self.news_interval)
                && self.retention_days <= 3650,
            "Invalid interval or retention period"
        );
        ensure!(
            list(&self.extras, EXTRAS.len(), |e| EXTRAS.contains(&e)),
            "Unknown or duplicate supplemental feed"
        );
        let moves = self.extras.iter().any(|e| e == "event-moves");
        ensure!(
            !self.extras.iter().any(|e| e == "event-news") || moves,
            "Enable Polymarket and Kalshi movement alerts before adding event news."
        );
        if moves {
            ensure!(
                self.markets == ["prediction-markets"]
                    && !self.hacker_news
                    && self.rss.is_empty()
                    && self.event_ids.is_empty()
                    && self
                        .extras
                        .iter()
                        .all(|id| matches!(id.as_str(), "event-moves" | "event-news")),
                "For movement alerts, select only prediction markets, clear event IDs and turn off Hacker News and other feeds."
            );
        }
        feeds(&self.event_ids, self.event_limit, &self.topics, &self.rss)
    }
    pub fn has(&self, m: &str) -> bool {
        self.markets.iter().any(|s| s == m)
    }
    pub fn save(&self) -> Result<()> {
        self.validate()?;
        save_json(home().join("collection.json"), &serde_json::to_value(self)?)
    }
    pub fn plan(&self, market: &str, news: bool) -> Result<Plan> {
        self.validate()?;
        let keys = if market.is_empty() {
            self.markets.clone()
        } else {
            select(&[market.to_owned()], &[])?
        };
        let use_it = |k: &str| keys.iter().any(|m| m == k);
        let mut topics = vec![];
        if news && self.hacker_news {
            topics = self.topics.clone();
            if topics.is_empty() {
                let src = catalog()?;
                for market in &keys {
                    let interest = &src["interests"][market];
                    let values: Vec<String> = if let Some(q) = interest["hn_query"].as_str() {
                        q.split(" OR ").map(str::to_string).collect()
                    } else {
                        serde_json::from_value(interest["hn_queries"].clone())?
                    };
                    for q in values {
                        if !topics.contains(&q) {
                            topics.push(q);
                        }
                    }
                }
            }
        }
        let plan = Plan {
            stocks: if use_it("stocks") {
                self.stocks.clone()
            } else {
                vec![]
            },
            commodities: if use_it("commodities") {
                self.commodities.clone()
            } else {
                vec![]
            },
            event_ids: if use_it("prediction-markets") {
                self.event_ids.clone()
            } else {
                vec![]
            },
            event_limit: if use_it("prediction-markets") {
                self.event_limit
            } else {
                0
            },
            base: use_it("crypto"),
            base_status: use_it("crypto") && self.base_status && news,
            topics,
            extras: self
                .extras
                .iter()
                .filter(|id| match id.as_str() {
                    "books" | "event-moves" | "event-news" => use_it("prediction-markets"),
                    "execution" => use_it("crypto"),
                    "reference" => use_it("crypto") || use_it("commodities"),
                    _ => true,
                })
                .cloned()
                .collect(),
            rss: if news { self.rss.clone() } else { vec![] },
            pinned: None,
            quotes_only: false,
        };
        plan.validate()?;
        Ok(plan)
    }
}
impl Plan {
    pub fn event_moves(&self) -> bool {
        self.extras.iter().any(|id| id == "event-moves")
    }
    pub fn event_news(&self) -> bool {
        self.extras.iter().any(|id| id == "event-news")
    }
    pub fn base_only(pinned: Option<u64>) -> Self {
        Self {
            base: true,
            pinned,
            quotes_only: pinned.is_none(),
            ..Self::default()
        }
    }
    pub fn asset(&self) -> &'static str {
        let on = [
            !self.stocks.is_empty(),
            !self.commodities.is_empty(),
            self.event_limit > 0,
            self.base,
        ];
        match on.iter().filter(|b| **b).count() {
            1 => MARKETS[on.iter().position(|b| *b).unwrap()].0,
            _ => "all",
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            check_symbols(&self.stocks) && check_symbols(&self.commodities),
            "Invalid ticker list"
        );
        ensure!(
            self.base
                || !self.stocks.is_empty()
                || !self.commodities.is_empty()
                || self.event_limit > 0,
            "Empty market selection"
        );
        ensure!(
            (self.event_limit > 0 || self.event_ids.is_empty()) && (self.base || !self.base_status),
            "Disabled venue"
        );
        if self.event_moves() || self.event_news() {
            ensure!(
                self.event_moves()
                    && self.asset() == "prediction-markets"
                    && self.event_ids.is_empty()
                    && self.topics.is_empty()
                    && self.rss.is_empty()
                    && self
                        .extras
                        .iter()
                        .all(|e| matches!(e.as_str(), "event-moves" | "event-news")),
                "Price alerts use automatic event discovery only. Clear IDs and other feeds."
            );
        }
        if self.quotes_only || self.pinned.is_some() {
            ensure!(
                self.asset() == "crypto"
                    && self.pinned != Some(0)
                    && self.quotes_only == self.pinned.is_none()
                    && !self.base_status
                    && self.topics.is_empty()
                    && self.rss.is_empty()
                    && self.extras.is_empty(),
                "Invalid Base recheck"
            )
        }
        ensure!(
            list(&self.extras, EXTRAS.len(), |e| EXTRAS.contains(&e)),
            "Unknown or duplicate supplemental feed"
        );
        feeds(&self.event_ids, self.event_limit, &self.topics, &self.rss)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection() -> Result<()> {
        let mut s = Settings::defaults()?;
        s.markets = select(
            &split("stocks,crypto,commodities"),
            &split("equities-public,base-dex"),
        )?;
        s.stocks = split("TSLA,NVDA");
        s.topics = split("chips,oil");
        s.rss = split("fed");
        let p = s.plan("", true)?;
        assert_eq!(p.asset(), "all");
        assert!(p.commodities.is_empty() && p.base);
        assert_eq!(p.stocks, s.stocks);
        let p = s.plan("stocks", false)?;
        assert!(p.topics.is_empty() && p.rss.is_empty() && !p.base);
        s.topics = split("https://private");
        assert!(s.validate().is_err());
        s.topics.clear();
        s.stocks = split("../FOO");
        assert!(s.validate().is_err());
        Ok(())
    }
    #[test]
    fn worker_rejects_mixed_or_orphaned_event_news() {
        let mut plan = Plan {
            event_limit: 1,
            extras: split("event-news"),
            ..Plan::default()
        };
        assert!(plan.validate().is_err());
        plan.extras.push("event-moves".into());
        assert!(plan.validate().is_ok());
        plan.topics.push("other".into());
        assert!(plan.validate().is_err());
        plan.topics.clear();
        plan.extras.push("macro".into());
        assert!(plan.validate().is_err());
    }
    #[test]
    fn recheck() {
        let mut p = Plan::base_only(Some(1));
        assert!(p.validate().is_ok());
        p.topics.push("leak".into());
        assert!(p.validate().is_err());
    }
}
