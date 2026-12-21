//! Select saved decisions before applying any display limit. Cache only
//! metadata, never private notes, rendered HTML or open file handles.
use super::*;
use std::{collections::HashMap, os::unix::fs::MetadataExt, path::Path};

#[derive(Clone)]
struct Entry {
    version: (u64, i64, i64),
    id: String,
    completed: i64,
    mandate: String,
    name: String,
    scope: Option<(String, String)>,
    review: bool,
    score: f64,
    degraded: bool,
    observation: Option<(String, String, i64)>,
}

fn mandate(card: &V) -> &str {
    card["mandate_id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("unassigned")
}

fn scope(card: &V) -> Option<(String, String)> {
    if card["source_mode"] != "live-openshell-a" {
        return None;
    }
    Some((
        card["mandate_revision"].as_str()?.into(),
        card["strategy_id"].as_str()?.into(),
    ))
}

// Share the metadata scan across all rendered findings on a page. Restrict
// comparisons to the last decision already completed at collection time.
#[derive(Default)]
pub(super) struct History(std::cell::OnceCell<Vec<Entry>>);
impl History {
    pub(super) fn previous(&self, root: &Path, card: &V) -> Option<V> {
        let id = card["mandate_id"].as_str()?;
        let key = scope(card)?;
        let seen = chrono::DateTime::parse_from_rfc3339(card["first_seen_utc"].as_str()?)
            .ok()?
            .timestamp_millis();
        let item = self
            .0
            .get_or_init(|| index(root).unwrap_or_default())
            .iter()
            .filter(|e| e.mandate == id && e.scope.as_ref() == Some(&key) && e.completed < seen)
            .max_by_key(|e| e.completed)?;
        let (prev, _) = reports::saved_card(root, &item.id)?;
        let created = chrono::DateTime::parse_from_rfc3339(prev["created_utc"].as_str()?)
            .ok()?
            .timestamp_millis();
        (created < seen
            && prev["mandate_id"] == id
            && scope(&prev)? == key
            && prev["snapshot_id"] != card["snapshot_id"])
            .then_some(prev)
    }
}

fn index(root: &Path) -> Result<Vec<Entry>> {
    static CACHE: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);
    let dir = root.join("cards");
    if !dir.try_exists()? || !dir.symlink_metadata()?.is_dir() {
        return Ok(vec![]);
    }
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let mut previous = guard.take().unwrap_or_default();
    let mut next = HashMap::new();
    for file in fs::read_dir(dir)?.flatten() {
        let path = file.path();
        let Some(id) = path.file_stem().and_then(|name| name.to_str()) else {
            continue;
        };
        if !reports::card_id(id) || path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Ok(meta) = file.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let version = (meta.ino(), meta.ctime(), meta.ctime_nsec());
        let entry = match previous.remove(&path) {
            Some(old) if old.version == version => old,
            _ => {
                let Some((card, modified)) = reports::saved_card(root, id) else {
                    continue;
                };
                Entry {
                    version,
                    id: id.to_string(),
                    completed: reports::completed(&card, modified),
                    mandate: mandate(&card).into(),
                    name: card["mandate_name"]
                        .as_str()
                        .unwrap_or("Unnamed mandate")
                        .chars()
                        .take(80)
                        .collect(),
                    scope: scope(&card),
                    review: card["verdict"] == "REVIEW",
                    score: score(&card),
                    degraded: degraded(&card),
                    observation: observation_key(&card),
                }
            }
        };
        next.insert(path, entry);
    }
    let entries = next.values().cloned().collect();
    *guard = Some(next);
    Ok(entries)
}

pub(super) fn counts(root: &Path) -> Result<V> {
    let mut by_mandate = std::collections::BTreeMap::new();
    let mut total = 0;
    for item in index(root)? {
        let count = usize::from(item.review);
        total += count;
        let entry = by_mandate
            .entry(item.mandate)
            .or_insert((0, i64::MIN, String::new()));
        entry.0 += count;
        if item.completed > entry.1 {
            entry.1 = item.completed;
            entry.2 = item.name;
        }
    }
    let mandates = by_mandate
        .into_iter()
        .map(|(id, (reviews, _, name))| json!({"id":id,"reviews":reviews,"name":name}))
        .collect::<Vec<_>>();
    Ok(json!({"reviews":total,"mandates":mandates}))
}

pub(super) fn page(root: &Path, query: &str, limit: usize) -> Result<Vec<u8>> {
    let mut page = 1;
    let mut reviews = false;
    let mut selected = String::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "page" => page = value.parse::<usize>()?,
            "reviews" => reviews = value.parse::<bool>()?,
            "mandate" => selected = value.into_owned(),
            _ => anyhow::bail!("Invalid filter"),
        }
    }
    let mut items = index(root)?;
    items.retain(|i| (selected.is_empty() || selected == i.mandate) && (!reviews || i.review));
    items.sort_unstable_by(|a, b| b.completed.cmp(&a.completed).then_with(|| a.id.cmp(&b.id)));
    if !reviews {
        // Use the same ranking window, scoped to this mandate.
        items.truncate(100);
        let mut seen = std::collections::HashSet::new();
        items.retain(|i| {
            i.observation
                .as_ref()
                .is_none_or(|k| seen.insert(k.clone()))
        });
        items.sort_by(|a, b| {
            a.degraded
                .cmp(&b.degraded)
                .then_with(|| b.score.total_cmp(&a.score))
        });
    }
    let size = limit.clamp(1, 100);
    let pages = items.len().div_ceil(size).max(1);
    let page = page.clamp(1, pages);
    let staged = root.join("staged");
    let history = History::default();
    let html = items
        .iter()
        .skip((page - 1) * size)
        .take(size)
        .filter_map(|i| reports::saved_card(root, &i.id))
        .filter(|(c, _)| {
            (selected.is_empty() || mandate(c) == selected)
                && (!reviews || c["verdict"] == "REVIEW")
        })
        .map(|(card, _)| findings::render(&card, &staged, &history))
        .collect::<String>();
    Ok(serde_json::to_vec(
        &json!({"count":items.len(),"page":page,"pages":pages,"html":html}),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_precede_ranking_and_pagination() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let put = |id: &str, m: Option<&str>, verdict: &str, year: u16, score: u8| {
            let c = json!({"card_id":id, "verdict":verdict,"mandate_id":m,
                "created_utc":format!("{year}-12-21T14:00:00Z"), "alpha_metrics":{"alpha_score":score}});
            save_json(root.join(format!("cards/{id}.json")), &c)
        };
        put("card-old", Some("a"), "REVIEW", 2023, 43)?;
        put("card-recent", Some("a"), "REVIEW", 2024, 42)?;
        put("card-legacy", None, "REVIEW", 2022, 40)?;
        for i in 0..101 {
            put(
                &format!("card-other-{i}"),
                Some("b"),
                "INSUFFICIENT_EVIDENCE",
                2025,
                100,
            )?;
        }
        put("card-reject", Some("a"), "REJECT", 2026, 98)?;
        std::os::unix::fs::symlink(
            root.join("cards/card-old.json"),
            root.join("cards/card-link.json"),
        )?;
        let get = |query| -> Result<V> { Ok(serde_json::from_slice(&page(root, query, 1)?)?) };
        assert_eq!(counts(root)?["reviews"], 3);
        let first = get("mandate=a&reviews=true&page=1")?;
        assert_eq!(first["pages"], 2);
        assert!(txt(&first["html"]).contains("#/reports/card-recent"));
        let second = get("reviews=true&mandate=a&page=2")?;
        assert!(txt(&second["html"]).contains("#/reports/card-old"));
        assert_eq!(get("reviews=true&mandate=b")?["count"], 0);
        assert_eq!(get("reviews=true&mandate=unassigned")?["count"], 1);
        assert!(txt(&get("mandate=a&reviews=false")?["html"]).contains("#/reports/card-reject"));
        fs::remove_file(root.join("cards/card-old.json"))?;
        put("card-recent", Some("a"), "EXPIRED", 2024, 42)?;
        assert_eq!(counts(root)?["reviews"], 1);
        assert_eq!(get("mandate=a&reviews=true")?["count"], 0);
        Ok(())
    }
}
