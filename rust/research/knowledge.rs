//! Disposable OpenClaw keyword index. The host chooses what is safe to
//! index *before* searching. Search can rank evidence, never create it.
use super::{register, replay::Idea};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use std::{fs, process::Command};

fn forward(r: &V, cutoff: i64) -> Option<V> {
    let registered = r["completed"].as_i64()?;
    let end = registered.checked_add(30 * 86400)?;
    let check = &r["forward"]["30"];
    if registered <= 0
        || end >= cutoff
        || check["end"] != end
        || r["mode"] != "openshell-c"
        || !matches!(r["source"].as_str(), Some("study" | "live"))
        || r["sha256"] != crate::digest(serde_json::to_vec(&r["frozen"]).ok()?)
    {
        return None;
    }
    let idea = Idea::parse(&r["frozen"]["case"]["idea"].to_string()).ok()?;
    if !idea.news_terms.is_empty() {
        return None;
    }
    let passed = r["status"] == "PASS" && check["status"] == "PASS";
    Some(json!({"level":if passed {"validated"} else {"observation"},
        "original_pass":r["status"]=="PASS","forward_pass":check["status"]=="PASS","rule":register::key(idea.size_weth,idea.min_net_bps,idea.horizon_seconds),
        "forward_end":end,"forward_start":registered+1,"observed":check["observed"].as_u64()?,
        "hits":check["hits"].as_u64()?,"frozen_sha256":r["sha256"]}))
}

fn cards(cutoff: i64) -> Result<Vec<V>> {
    let mut docs = register::cards(&crate::state().join("research"), cutoff)?;
    for path in super::validation::files()? {
        let published = chrono::DateTime::<chrono::Utc>::from(path.metadata()?.modified()?);
        if published.timestamp() < cutoff
            && let Ok(r) = crate::read_json(path)
            && let Some(card) = forward(&r, cutoff)
        {
            docs.push(card);
        }
    }
    Ok(docs)
}

// A ranked subset may miss every positive outcome. Count rules, since a
// single entry block can contribute to multiple horizons.
fn coverage(docs: &[V]) -> V {
    let count = |field: &str| {
        docs.iter()
            .filter(|d| d["counts"][field].as_u64().is_some_and(|v| v > 0))
            .count()
    };
    json!({"indexed_records":docs.len(),
        "discovery_rules":docs.iter().filter(|d|d["counts"].is_object()).count(),
        "rules_with_observed_followups":count("observed"),
        "rules_with_positive_followups":count("positive")})
}

fn search(docs: Vec<V>, topic: &str) -> Result<V> {
    if docs.is_empty() {
        return Ok(json!({"status":"empty","matches":[]}));
    }
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let workspace = root.join("workspace");
    fs::create_dir_all(workspace.join("memory"))?;
    let config = root.join("config.json");
    crate::save_json(
        &config,
        &json!({"agents":{"defaults":{"workspace":workspace}},
        "plugins":{"allow":["memory-core"],"slots":{"memory":"memory-core"}},
        "memory":{"search":{"provider":"none","sources":["memory"],"rememberAcrossConversations":false,
            "experimental":{"sessionMemory":false}}}}),
    )?;
    let totals = coverage(&docs);
    let mut index = std::collections::BTreeMap::new();
    for (i, card) in docs.into_iter().enumerate() {
        let file = format!("memory/note-{i}.md");
        fs::write(workspace.join(&file), format!("{}\n{card}\n", card["rule"]))?;
        index.insert(file, card);
    }
    let run = |args: &[&str]| -> Result<Vec<u8>> {
        let output = Command::new("timeout")
            .args(["-k", "2", "20", "openclaw", "memory"])
            .args(args)
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("OPENCLAW_STATE_DIR", root.join("state"))
            .env("OPENCLAW_CONFIG_PATH", &config)
            .env("OPENCLAW_DISABLE_BONJOUR", "1")
            .env("OPENCLAW_NO_COLOR", "1")
            .output()?;
        ensure!(output.status.success(), "Local memory command failed");
        Ok(output.stdout)
    };
    run(&["index", "--force"])?;
    let found: V = serde_json::from_slice(&run(&["search", topic, "--json"])?)?;
    let hits = found["results"]
        .as_array()
        .context("Missing results")?
        .iter()
        .filter_map(|r| index.remove(r["path"].as_str()?))
        .collect::<Vec<_>>();
    Ok(json!({"status":"openclaw","archive":totals,"matches":hits}))
}

pub(super) fn recall(cutoff: i64, topic: &str) -> V {
    cards(cutoff)
        .and_then(|c| search(c, topic))
        .unwrap_or_else(|_| {
            eprintln!("Local OpenClaw memory unavailable. Continuing without recall.");
            json!({"status":"unavailable","matches":[]})
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_counts_distinguish_missing_from_negative_and_exclude_forward_tests() {
        let docs = json!([{"counts":{"observed":0,"positive":0}},{"counts":{"observed":2,"positive":0}},
            {"counts":{"observed":5,"positive":1}},{"level":"validated","hits":8}]);
        assert_eq!(
            coverage(docs.as_array().unwrap()),
            json!({"indexed_records":4,"discovery_rules":3,
            "rules_with_observed_followups":2,"rules_with_positive_followups":1})
        );
    }

    #[test]
    fn promotion_needs_a_frozen_pass_and_completed_forward_pass() {
        let end = 10 + 30 * 86400;
        let frozen = json!({"case":{"idea":{"name":"private name"}}});
        let mut r = json!({"completed":10,"frozen":frozen,"sha256":crate::digest(serde_json::to_vec(&frozen).unwrap()),
            "source":"study","status":"PASS","mode":"openshell-c","forward":{"30":{"status":"PASS","end":end,"observed":40,"hits":30}}});
        assert!(forward(&r, end).is_none());
        let card = forward(&r, end + 1).unwrap();
        assert_eq!(card["level"], "validated");
        assert!(!card.to_string().contains("private"));
        r["forward"]["30"]["status"] = json!("FAIL");
        assert_eq!(forward(&r, end + 1).unwrap()["level"], "observation");
        r["forward"]["30"]["status"] = json!("PASS");
        r["frozen"]["case"]["idea"]["min_net_bps"] = json!(1);
        assert!(forward(&r, end + 1).is_none());
    }

    #[test]
    #[ignore = "Requires the installed OpenClaw CLI with memory-core"]
    fn isolated_openclaw_index_returns_only_this_runs_cards() -> Result<()> {
        let card = json!({"rule":"0.07 WETH / 0 bp / 15s","level":"observation","as_of":1});
        let result = search(vec![card.clone()], "WETH")?;
        assert_eq!(result["matches"], json!([card]));
        let other = search(vec![json!({"rule":"unrelated"})], "WETH")?;
        assert_eq!(other["matches"], json!([]));
        Ok(())
    }
}
