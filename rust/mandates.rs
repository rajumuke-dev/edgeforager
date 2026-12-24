//! Named local research questions. The original profile and collection remain
//! the default for CLI compatibility. Only a projected Plan goes to the network.
use crate::{digest, home, plan::Settings, profile, read_json, save_json};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::fs::File;

pub const PRIMARY: &str = "default";
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mandate {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub question: String,
    pub settings: Settings,
}
impl Mandate {
    pub fn revision(&self) -> String {
        digest(json!(self).to_string())
    }
    pub fn view(&self) -> V {
        let mut v = json!(self);
        v["revision"] = json!(self.revision());
        v
    }
    pub fn for_analysis(&self, base: &V) -> V {
        let mut p = base.clone();
        p["research_mandate"] = json!(self.question);
        p["mandate_id"] = json!(self.id);
        p["mandate_enabled"] = json!(self.enabled);
        p["mandate_revision"] = json!(self.revision());
        p["mandate_name"] = json!(self.name);
        p
    }
    fn shared_retention(&mut self, main: &Settings) {
        self.settings.retention_days = main.retention_days;
    }
    fn inherit_schedule(&mut self, main: &Settings) {
        self.settings.interval = main.interval;
        self.settings.news_interval = main.news_interval;
        self.settings.retention_days = main.retention_days;
    }
}
fn lock() -> Result<File> {
    let file = File::options()
        .create(true)
        .append(true)
        .open(home().join("mandates.lock"))?;
    file.lock()?;
    Ok(file)
}
/// Keep the non-removable CLI profile separate so the example can be deleted.
pub fn initialize_starter(mut profile: V, main: &Settings) -> Result<()> {
    use crate::starter;
    let _guard = lock()?;
    ensure!(starter::fresh(&home())?, "Setup changed. Run setup again.");
    let example = Mandate {
        id: uuid::Uuid::new_v4().simple().to_string(),
        name: starter::NAME.into(),
        enabled: true,
        question: "Watch open politics, elections, geopolitics, AI and economic contracts on Polymarket and Kalshi. Flag a relative rise or fall over 15% between successive YES prices for the same contract on the same venue. Both prices must be at least 10¢ and below 90¢. Require at least $100 at each fresh best ask (YES and NO) before fees. Show prices, UTC times, liquidity and the market link. Include a relevant headline from the past 24 hours or venue background when available. Do not infer a cause or recommend a trade.".into(),
        settings: starter::settings(main.retention_days),
    };
    example.settings.plan("", true)?;
    profile["mandate_enabled"] = json!(false);
    main.save()?;
    save_json(home().join("profile.json"), &profile)?;
    save_json(home().join("mandates.json"), &json!([example]))
}

fn entries(p: &V, main: Settings) -> Result<Vec<Mandate>> {
    let path = home().join("mandates.json");
    let mut extra: Vec<Mandate> = if path.try_exists()? {
        serde_json::from_value(read_json(path)?)?
    } else {
        vec![]
    };
    for m in &mut extra {
        m.shared_retention(&main);
        m.settings.validate()?;
    }
    extra.insert(
        0,
        Mandate {
            id: PRIMARY.into(),
            name: p["mandate_name"].as_str().unwrap_or("Main research").into(),
            enabled: p["mandate_enabled"].as_bool().unwrap_or(true),
            question: p["research_mandate"].as_str().unwrap_or("").into(),
            settings: main,
        },
    );
    Ok(extra)
}
pub fn load() -> Result<Vec<Mandate>> {
    let _guard = lock()?;
    let p = if home().join("profile.json").try_exists()? {
        profile()?
    } else {
        V::Null
    };
    entries(&p, Settings::load()?)
}
fn is_prices_only(roster: &[Mandate]) -> bool {
    let mut active = roster.iter().filter(|m| m.enabled).peekable();
    active.peek().is_some() && active.all(|m| m.settings.extras.iter().any(|e| e == "event-moves"))
}

pub fn prices_only() -> Result<bool> {
    Ok(is_prices_only(&load()?))
}

/// Recheck before starting an enqueued analysis and again before delivery.
pub fn current(id: &str, revision: &str) -> Result<Option<Mandate>> {
    Ok(load()?
        .into_iter()
        .find(|m| m.enabled && m.id == id && m.revision() == revision))
}
pub fn save(data: &V) -> Result<V> {
    let _guard = lock()?;
    let mut p = profile()?;
    let mut list = entries(&p, Settings::load()?)?;
    let action = data["action"].as_str().context("Choose an action")?;
    let index = if action == "create" {
        // New work starts paused, even when it copies an active feed list.
        let source = list
            .iter()
            .find(|m| m.id == data["from"])
            .context("Select a source mandate")?;
        ensure!(
            source.revision() == data["revision"],
            "The source changed. Reload and try again."
        );
        let mut m = source.clone();
        m.id = uuid::Uuid::new_v4().simple().to_string();
        m.enabled = false;
        list.push(m);
        list.len() - 1
    } else {
        let i = list
            .iter()
            .position(|m| m.id == data["id"])
            .context("Mandate no longer exists")?;
        ensure!(
            list[i].revision() == data["revision"],
            "This mandate changed. Reload before editing."
        );
        i
    };
    match action {
        "create" | "edit" => {
            let name = data["name"].as_str().unwrap_or("").trim();
            let q = data["question"].as_str().unwrap_or("").trim();
            ensure!(
                !name.is_empty()
                    && name.chars().count() <= 80
                    && !name.chars().any(char::is_control),
                "Use a name of 1 to 80 characters."
            );
            ensure!(
                !list
                    .iter()
                    .enumerate()
                    .any(|(i, m)| i != index && m.name.to_lowercase() == name.to_lowercase()),
                "Choose a unique mandate name."
            );
            ensure!(
                !q.is_empty() && q.len() <= 4096,
                "Write between 1 and 4096 bytes of instructions."
            );
            if action == "create" && data["suggest_feeds"] == true {
                // Use only local deterministic suggestions for this paused
                // draft. Never silently import another mandate's public terms.
                let mut empty = Settings::defaults()?;
                empty.markets.clear();
                empty.hacker_news = false;
                empty.base_status = false;
                let needs = crate::evidence::requirements(q);
                let identified = needs["base"] == true
                    || needs["events"] == true
                    || ["stocks", "commodities"]
                        .iter()
                        .any(|k| needs[k].as_array().is_some_and(|a| !a.is_empty()));
                if identified {
                    let mut plan = crate::evidence::suggest(q, &empty, &V::Null)?;
                    list[index].settings = serde_json::from_value(plan["settings"].take())?;
                    let shared = list[0].settings.clone();
                    list[index].inherit_schedule(&shared);
                }
            }
            list[index].name = name.to_owned();
            list[index].question = q.to_owned();
        }
        "enable" => {
            list[index].enabled = data["enabled"]
                .as_bool()
                .context("Choose whether to run this mandate")?
        }
        "feeds" => {
            let s: Settings = serde_json::from_value(data["settings"].clone())?;
            s.plan("", true)?;
            if index > 0 {
                let root = &list[0].settings;
                ensure!(
                    s.retention_days == root.retention_days,
                    "Change public history retention on the default mandate."
                );
            }
            list[index].settings = s;
        }
        "delete" => {
            ensure!(index != 0, "The default mandate can be paused or renamed.");
            list.remove(index);
        }
        _ => anyhow::bail!("Unknown mandate operation"),
    }
    if index == 0 {
        let m = &list[0];
        if action == "feeds" {
            m.settings.save()?
        } else {
            p["research_mandate"] = json!(m.question);
            p["mandate_name"] = json!(m.name);
            p["mandate_enabled"] = json!(m.enabled);
            save_json(home().join("profile.json"), &p)?;
        }
    } else {
        save_json(home().join("mandates.json"), &json!(&list[1..]))?;
    }
    let selected = if action == "delete" { 0 } else { index };
    Ok(list[selected].view())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, enabled: bool, extras: &[&str]) -> Mandate {
        let mut settings = crate::starter::settings(0);
        settings.extras = extras.iter().map(|s| (*s).to_owned()).collect();
        Mandate {
            id: id.into(),
            name: format!("Mandate {id}"),
            enabled,
            question: "Track contract moves".into(),
            settings,
        }
    }

    #[test]
    fn revision_is_deterministic_and_sensitive_to_changes() {
        let a = sample("one", true, &["event-moves"]);
        let mut b = a.clone();
        assert_eq!(a.revision(), b.revision());
        b.question.push('!');
        assert_ne!(a.revision(), b.revision());
        let view = a.view();
        assert_eq!(view["revision"], a.revision());
        assert_eq!(view["id"], "one");
    }

    #[test]
    fn for_analysis_projects_mandate_fields_without_mutating_base() {
        let m = sample("m1", true, &["event-moves"]);
        let base = json!({"active_chat_model": "inkling-2-mini", "research_mandate": "old"});
        let projected = m.for_analysis(&base);
        assert_eq!(projected["active_chat_model"], "inkling-2-mini");
        assert_eq!(projected["research_mandate"], m.question);
        assert_eq!(projected["mandate_id"], "m1");
        assert_eq!(projected["mandate_enabled"], true);
        assert_eq!(projected["mandate_revision"], m.revision());
        assert_eq!(base["research_mandate"], "old");
    }

    #[test]
    fn prices_only_requires_at_least_one_enabled_movement_mandate_and_no_other_active_mandates() {
        let moves = sample("moves", true, &["event-moves", "event-news"]);
        let paused_other = sample("other", false, &[]);
        let active_other = sample("other", true, &[]);
        let paused_moves = sample("moves", false, &["event-moves"]);

        assert!(!is_prices_only(&[]));
        assert!(!is_prices_only(std::slice::from_ref(&paused_moves)));
        assert!(is_prices_only(&[paused_other, moves.clone()]));
        assert!(!is_prices_only(&[active_other, moves]));
    }

    #[test]
    fn inherit_schedule_copies_intervals_and_retention() {
        let mut main = crate::starter::settings(30);
        main.interval = 1800;
        main.news_interval = 7200;
        let mut draft = sample("draft", false, &[]);
        draft.inherit_schedule(&main);
        assert_eq!(draft.settings.interval, 1800);
        assert_eq!(draft.settings.news_interval, 7200);
        assert_eq!(draft.settings.retention_days, 30);
    }
}
