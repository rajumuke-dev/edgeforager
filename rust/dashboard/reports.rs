//! Local, read-only access to published reports. A study directory can exist
//! long before report.json is atomically published, or after a cancelled run.
use super::*;
use std::{os::unix::fs::OpenOptionsExt, path::Path};

fn study_dir(root: &Path, id: &str) -> Option<PathBuf> {
    let key = id.strip_prefix("study-")?;
    if key.is_empty()
        || key.len() > 96
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    let dir = root.join(id);
    for path in [root, &dir] {
        if !path.symlink_metadata().ok()?.is_dir() {
            return None;
        }
    }
    Some(dir)
}

fn document(dir: &Path, filename: &str) -> Option<(V, i64)> {
    if !dir.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(filename))
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    let completed: chrono::DateTime<chrono::Utc> = meta.modified().ok()?.into();
    let value =
        serde_json::from_reader(std::io::BufReader::new(file.take(4 * 1024 * 1024))).ok()?;
    Some((value, completed.timestamp_millis()))
}

fn report(root: &Path, id: &str, detail: bool) -> Option<V> {
    let dir = study_dir(root, id)?;
    let (r, completed) = document(&dir, "report.json")?;
    let notes = r["contributions"].as_array()?;
    let panel = r["panel"]["rule"]["instrument"].as_str();
    let quotes = if panel.is_some() {
        None
    } else {
        Some(r["discovery"]["scheduled_quotes"].as_u64()?)
    };
    let test = notes
        .iter()
        .find_map(|n| n["discovery"]["idea"]["name"].as_str());
    let mut entry = json!({"id":id,"completed":completed,"automatic":r["automated"]==true,
        "quotes":quotes,"title":test,"tests":r["tests_requested"],"trigger_block":r["trigger_block"]});
    if let Some(name) = panel {
        entry["title"] = json!(format!("Prediction markets · {name}"));
    }
    if let Some(card) = r["trigger_card_id"].as_str().filter(|id| card_id(id)) {
        entry["trigger_card_id"] = json!(card);
    }
    if detail {
        if let Some((study, _)) = document(&dir, "study.json") {
            entry["question"] = study["question"].clone();
            entry["overview"] = study["overview"].clone();
        }
        if r["question"].is_string() {
            entry["question"] = r["question"].clone();
        }
        if r["discovery"]["overview"].is_object() {
            entry["overview"] = r["discovery"]["overview"].clone();
        }
        entry["report"] = r;
    }
    Some(entry)
}

fn list(root: &Path) -> Result<Vec<V>> {
    if !root.try_exists()? || !root.symlink_metadata()?.is_dir() {
        return Ok(vec![]);
    }
    let mut rows = fs::read_dir(root)?
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name();
            report(root, id.to_str()?, false)
        })
        .collect::<Vec<_>>();
    rows.sort_unstable_by_key(|row| std::cmp::Reverse(row["completed"].as_i64()));
    Ok(rows)
}

pub(super) fn card_id(id: &str) -> bool {
    id.starts_with("card-")
        && (6..=250).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn ledger(root: &Path, name: &str, id: &str) -> Option<V> {
    use std::io::{BufRead, BufReader};
    if !root.join(name).parent()?.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join(name))
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    // Keep the allocation bounded even for a damaged ledger. Skip bad
    // records without hiding a later valid match.
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = reader
            .by_ref()
            .take(4 * 1024 * 1024)
            .read_until(b'\n', &mut line)
            .ok()?;
        if read == 0 {
            return None;
        }
        if read == 4 * 1024 * 1024 && !line.ends_with(b"\n") {
            reader.skip_until(b'\n').ok()?;
            continue;
        }
        if let Ok(text) = std::str::from_utf8(&line)
            && text.contains(id)
            && let Ok(row) = serde_json::from_str::<V>(text)
            && row["card_id"] == id
        {
            return Some(row);
        }
    }
}

pub(super) fn saved_card(root: &Path, id: &str) -> Option<(V, i64)> {
    if !card_id(id) {
        return None;
    }
    document(&root.join("cards"), &format!("{id}.json")).filter(|(v, _)| v["card_id"] == id)
}

pub(super) fn latest_for_mandate(root: &Path, m: &str, revision: &str) -> Option<V> {
    let (id, _) = document(
        &root.join("audit/mandates"),
        &format!("{}.json", crate::digest(m)),
    )?;
    let (c, _) = saved_card(root, id.as_str()?)?;
    (c["mandate_id"] == m && c["mandate_revision"] == revision).then_some(c)
}

pub(super) fn delivery(root: &Path, id: &str) -> Option<V> {
    if !card_id(id) {
        return None;
    }
    let (v, _) = document(&root.join("delivery"), &format!("{id}.json"))?;
    (v["card_id"] == id).then_some(v)
}

pub(super) fn completed(c: &V, modified: i64) -> i64 {
    c["created_utc"]
        .as_str()
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map_or(modified, |t| t.timestamp_millis())
}

fn decision(root: &Path, id: &str, detail: bool) -> Option<V> {
    let load = |dir: &str| {
        document(&root.join(dir), &format!("{id}.json")).filter(|(v, _)| v["card_id"] == id)
    };
    let (c, time) = saved_card(root, id)?;
    let completed = completed(&c, time);
    let mut entry = json!({"id":id,"completed":completed,"decision":true,
        "title":c["alpha_metrics"]["instrument"],"verdict":c["verdict"],"block":c["block"]});
    if detail {
        if let Some((trace, _)) = load("traces").filter(|(v, _)| {
            v["snapshot"]["snapshot_id"] == c["snapshot_id"]
                && v["snapshot"]["block"] == c["block"]
                && v["session"] == c["runtime"]["session_id"]
        }) {
            entry["evidence"] = trace;
        } else if let Some(s) = findings::snapshot(&root.join("staged"), &c) {
            entry["evidence"] = json!({"snapshot":crate::decisions::snapshot_summary(&s)});
        }
        if let Some(delivery) = delivery(root, id) {
            entry["delivery"] = delivery;
        } else if let Some(row) = ledger(root, "audit/dex_alerts.jsonl", id) {
            entry["delivery"] =
                json!({"reason":row["delivery"],"sent":row["sent"],"dex_screen":row});
        }
        entry["settlement"] = json!(
            ledger(root, "memory/settlements.jsonl", id)
                .filter(|s| s["snapshot_id"] == c["snapshot_id"] && s["block"] == c["block"])
        );
        if c["asset_class"] != "crypto" {
            let dir = root.join("staged");
            if let Some(b) = findings::snapshot(&dir, &c) {
                entry["comparisons"] = json!(comparison::lines(&c, &b, &dir, &Default::default()));
            }
        }
        if let Some(spec) = findings::historical_test(&c) {
            entry["historical_test"] = spec;
        }
        entry["card"] = c;
    }
    Some(entry)
}

// Match the same recent window as Findings. Older links still resolve directly.
fn archive(root: &Path) -> Result<Vec<V>> {
    let mut rows = list(&root.join("research"))?;
    for path in super::recent_cards(root)? {
        if let Some(id) = path.file_stem().and_then(|x| x.to_str())
            && let Some(item) = decision(root, id, false)
        {
            rows.push(item);
        }
    }
    rows.sort_unstable_by_key(|row| std::cmp::Reverse(row["completed"].as_i64()));
    Ok(rows)
}

pub(super) fn response(path: &str) -> Result<Vec<u8>> {
    let root = state();
    if path == "/api/reports" {
        return Ok(serde_json::to_vec(&archive(&root)?)?);
    }
    let item = path
        .strip_prefix("/api/reports/")
        .and_then(|id| {
            if card_id(id) {
                decision(&root, id, true)
            } else {
                report(&root.join("research"), id, true)
            }
        })
        .context("Report unavailable. Pick another report.")?;
    Ok(serde_json::to_vec(&item)?)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn latest_decision_index_respects_mandate_and_revision() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let id = "card-early";
        let pointer = |m: &str| {
            root.join("audit/mandates")
                .join(format!("{}.json", crate::digest(m)))
        };
        let c = json!({"card_id":id,"mandate_id":"one","mandate_revision":"v1"});
        save_json(root.join("cards/card-early.json"), &c)?;
        for m in ["one", "two"] {
            save_json(pointer(m), &json!(id))?;
        }
        assert_eq!(latest_for_mandate(root, "one", "v1"), Some(c));
        assert!(latest_for_mandate(root, "one", "v2").is_none());
        assert!(latest_for_mandate(root, "two", "v1").is_none());
        save_json(pointer("one"), &json!("../card-early"))?;
        assert!(latest_for_mandate(root, "one", "v1").is_none());
        Ok(())
    }
    #[test]
    fn only_complete_studies_are_listed_and_linked_files_are_ignored() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        assert!(list(&root.join("missing"))?.is_empty());
        let valid = json!({"automated":true,"contributions":[{"text":"private notes"}],"discovery":{"scheduled_quotes":10}});
        let dir = root.join("study-ab_1");
        fs::create_dir(&dir)?;
        fs::write(dir.join("study.json"), r#"{"question":"Test"}"#)?;
        let other = root.join("study-old");
        fs::create_dir(&other)?;
        fs::write(other.join("report.json"), "{")?;
        assert!(list(root)?.is_empty());
        fs::write(dir.join("report.json"), valid.to_string())?;
        symlink(&dir, root.join("study-link"))?;
        let linked = root.join("study-file");
        fs::create_dir(&linked)?;
        symlink(dir.join("report.json"), linked.join("report.json"))?;
        let rows = list(root)?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "study-ab_1");
        assert!(rows[0].get("report").is_none());
        let item = report(root, "study-ab_1", true).unwrap();
        assert_eq!(item["question"], "Test");
        assert_eq!(item["report"], valid);
        for id in [
            "study-ab_1/../study-ab_1",
            "study-../",
            "study-link",
            "study-file",
            "study-ab_1%2F",
            "study-",
        ] {
            assert!(report(root, id, true).is_none());
        }
        Ok(())
    }
}
