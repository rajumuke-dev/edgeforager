//! Read-only dashboard watch. Public feed text never reaches the ticker model.
use crate::{
    feed,
    movements::{Baseline, compare, context, screen_depth},
    now, read_json, rows, save_json, starter, strval,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Watch {
    name: String,
    enabled: bool,
    minutes: u64,
    news: bool,
    revision: String,
}

const FILE: &str = "live-starter.json";

fn load(home: &Path) -> Result<Option<Watch>> {
    let path = home.join(FILE);
    if !path.try_exists()? {
        return Ok(None);
    }
    let watch: Watch = serde_json::from_value(read_json(path)?)?;
    watch.validate()?;
    Ok(Some(watch))
}

impl Watch {
    fn validate(&self) -> Result<()> {
        ensure!(
            (10..=1440).contains(&self.minutes),
            "Choose a scan interval of 10 to 1440 minutes."
        );
        ensure!(
            !self.name.trim().is_empty()
                && self.name.chars().count() <= 80
                && !self.name.chars().any(char::is_control),
            "Choose a name of 1 to 80 characters."
        );
        Ok(())
    }
    fn save(&mut self, home: &Path) -> Result<()> {
        self.validate()?;
        self.revision = uuid::Uuid::new_v4().to_string();
        save_json(home.join(FILE), &json!(self))
    }
}

pub(super) fn initialize(home: &Path) -> Result<()> {
    ensure!(!home.join(FILE).try_exists()?, "Starter already exists");
    Watch {
        name: starter::NAME.into(),
        enabled: true,
        minutes: starter::INTERVAL / 60,
        news: true,
        revision: String::new(),
    }
    .save(home)
}

#[derive(clap::Subcommand)]
pub(super) enum Change {
    Pause,
    Resume,
    Delete,
    /// Change the display name, scan interval (10–1440 minutes) or Google News setting
    Edit {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        minutes: Option<u64>,
        #[arg(long)]
        news: Option<bool>,
    },
}

pub(super) fn change(home: &Path, action: Change) -> Result<()> {
    let mut watch = load(home)?.context("No desktop starter mandate.")?;
    match action {
        Change::Delete => {
            std::fs::remove_file(home.join(FILE))?;
            println!("Desktop mandate deleted.");
            return Ok(());
        }
        Change::Pause => watch.enabled = false,
        Change::Resume => watch.enabled = true,
        Change::Edit {
            name,
            minutes,
            news,
        } => {
            if let Some(n) = name {
                watch.name = n;
            }
            if let Some(m) = minutes {
                watch.minutes = m;
            }
            if let Some(b) = news {
                watch.news = b;
            }
        }
    }
    watch.save(home)?;
    println!(
        "{} · {} · every {} min · Google News {}",
        watch.name,
        if watch.enabled { "active" } else { "paused" },
        watch.minutes,
        watch.news
    );
    Ok(())
}

fn scan(home: &Path, watch: &Watch, base: &mut Baseline) -> Result<String> {
    let mut settings = starter::settings(0);
    settings.interval = watch.minutes * 60;
    if !watch.news {
        settings.extras.retain(|v| v != "event-news");
    }
    let current = || load(home).ok().flatten().as_ref() == Some(watch);
    let client = feed::EventClient::new(&current)?;
    let bundle = client.catalogue(&settings.plan("", true)?, &uuid::Uuid::new_v4().to_string())?;
    ensure!(current(), "Mandate changed");
    ensure!(
        bundle["started"]
            .as_i64()
            .is_some_and(|start| start >= now() - 300),
        "Stale scan"
    );
    report(base, &bundle, settings.interval, |keys| {
        client.depth(keys, &uuid::Uuid::new_v4().to_string())
    })
}

fn report(
    base: &mut Baseline,
    bundle: &Value,
    interval: u64,
    depth: impl FnOnce(&[String]) -> Result<Value>,
) -> Result<String> {
    let mut stats = compare(base, &bundle["prices"], now(), interval as i64)?;
    let mut moves = screen_depth(&mut stats, &bundle["prices"], depth);
    context::append(&mut moves, bundle);
    let partial = !rows(&bundle["errors"]).is_empty()
        || stats["kalshi"] == 0
        || stats["polymarket"] == 0
        || stats["depth_unavailable"] != 0;
    let mut summary = format!(
        "{} UTC · Polymarket {} · Kalshi {} · {} compared\n{}",
        chrono::Utc::now().format("%d %b %H:%M"),
        stats["polymarket"],
        stats["kalshi"],
        stats["compared"],
        if partial {
            "Incomplete coverage. Some prices or order books are unavailable."
        } else if stats["compared"] == 0 {
            "Baseline recorded. Waiting for the next scan."
        } else if rows(&moves).is_empty() {
            "No qualifying moves this scan."
        } else {
            "Moves over 15% · Cause unverified"
        }
    );
    for item in rows(&moves) {
        summary.push_str("\n\n");
        summary.push_str(strval(&item["line"]));
    }
    Ok(summary)
}

#[derive(Default)]
pub(super) struct Latest {
    revision: String,
    summary: String,
}

pub(super) fn start(home: &Path) -> Arc<Mutex<Latest>> {
    let view = Arc::new(Mutex::new(Latest::default()));
    let output = view.clone();
    let home = home.to_owned();
    thread::spawn(move || {
        let mut base = Baseline::default();
        let mut due = Instant::now();
        loop {
            if let Ok(Some(watch)) = load(&home)
                && watch.enabled
            {
                if base.revision != watch.revision {
                    base = Baseline {
                        revision: watch.revision.clone(),
                        ..Default::default()
                    };
                    due = Instant::now();
                }
                if Instant::now() >= due {
                    due = Instant::now() + Duration::from_secs(watch.minutes * 60);
                    let summary = scan(&home, &watch, &mut base)
                        .unwrap_or_else(|_| "Scan unavailable. Retrying next interval.".into());
                    if load(&home).ok().flatten().as_ref() == Some(&watch) {
                        *output.lock().unwrap() = Latest {
                            revision: watch.revision,
                            summary,
                        };
                    }
                }
            }
            thread::sleep(Duration::from_secs(5));
        }
    });
    view
}

pub(super) fn section(home: &Path, latest: &Latest) -> String {
    let Ok(Some(watch)) = load(home) else {
        return String::new();
    };
    let text = if !watch.enabled {
        "Paused"
    } else if latest.revision == watch.revision {
        &latest.summary
    } else {
        "Checking both venues for a baseline…"
    };
    format!(
        "<div class=\"row\"><h2>Research mandate</h2><small>Every {} min · Google News {}</small></div><section><h2>{}</h2><p>{}</p><small>Manage with <code>edgeforager live starter</code> followed by <code>edit --help</code>, <code>pause</code>, <code>resume</code> or <code>delete</code>.</small></section>",
        watch.minutes,
        if watch.news { "on" } else { "off" },
        html_escape::encode_text(&watch.name),
        html_escape::encode_text(text)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_controls_preserve_edits_and_hide_stale_results() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path();
        assert!(starter::fresh(home)? && starter::consent("")?);
        assert!(!starter::consent("N")?);
        assert!(starter::consent("maybe").is_err());
        save_json(home.join("live.json"), &json!({}))?;
        initialize(home)?;
        let first = load(home)?.unwrap();
        assert!(first.enabled && first.news && first.minutes == 10);
        let latest = Latest {
            revision: first.revision,
            summary: "<old>".into(),
        };
        assert!(section(home, &latest).contains("&lt;old&gt;"));
        change(home, Change::Pause)?;
        assert!(section(home, &latest).contains("Paused"));
        change(
            home,
            Change::Edit {
                name: Some("<custom>".into()),
                minutes: Some(20),
                news: Some(false),
            },
        )?;
        change(home, Change::Resume)?;
        let html = section(home, &latest);
        assert!(
            html.contains("&lt;custom&gt;")
                && !html.contains("old")
                && html.contains("20 min · Google News off")
        );
        change(home, Change::Delete)?;
        assert!(section(home, &latest).is_empty() && !starter::fresh(home)?);
        Ok(())
    }

    #[test]
    fn paused_watch_makes_no_further_catalogue_news_or_book_requests() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path();
        initialize(home)?;
        let watch = load(home)?.unwrap();
        let current = || load(home).ok().flatten().as_ref() == Some(&watch);
        let client = feed::EventClient::new(&current)?;
        change(home, Change::Pause)?;
        assert!(!current());
        let data = client.catalogue(&starter::settings(0).plan("", true)?, "offline")?;
        assert_eq!(data["request_capture"]["request_count"], 0);
        assert!(rows(&data["news"]).is_empty());
        let depth = client.depth(&["P:123:456".into(), "K:ABC".into()], "offline")?;
        assert_eq!(depth["request_capture"]["request_count"], 0);
        Ok(())
    }

    #[test]
    fn desktop_checks_both_venues_and_matches_news_locally() -> Result<()> {
        let mut base = Baseline::default();
        let t = now();
        let data = |ts, p| json!({"prices":{"K:ABC":[p,ts,"Oregon Senate election","abc"],"P:12":[p,ts,"Oregon Senate election","elections","123:456"]},"news":[{"title":"Oregon Senate election results delayed","published":ts-30,"source":"https://apnews.com","link":"https://news.google.com/rss/articles/TestStory"}]});
        let first = report(&mut base, &data(t - 600, 400000), 600, |_| panic!())?;
        assert!(first.contains("Baseline recorded"));
        let side = json!({"ask":[500000,200000000],"ts":t,"min_size":0});
        let book = json!({"yes":side,"no":side});
        let next = report(&mut base, &data(t, 470000), 600, |keys| {
            assert_eq!(keys, ["K:ABC", "P:123:456"]);
            Ok(json!({"books":{"K:ABC":book,"P:123:456":book}}))
        })?;
        assert_eq!(next.matches("Related news · AP").count(), 2);
        assert_eq!(next.matches("40¢ → 47¢").count(), 2);
        Ok(())
    }
}
