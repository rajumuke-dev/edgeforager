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
    let quotes = r["discovery"]["scheduled_quotes"].as_u64()?;
    let test = notes
        .iter()
        .find_map(|n| n["discovery"]["idea"]["name"].as_str());
    let mut entry = json!({"id":id,"completed":completed,"automatic":r["automated"]==true,
        "quotes":quotes,"title":test,"tests":r["tests_requested"]});
    if detail {
        if let Some((study, _)) = document(&dir, "study.json") {
            entry["question"] = study["question"].clone();
            entry["overview"] = study["overview"].clone();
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

pub(super) fn response(path: &str) -> Result<Vec<u8>> {
    let root = state().join("research");
    if path == "/api/reports" {
        return Ok(serde_json::to_vec(&list(&root)?)?);
    }
    let item = path
        .strip_prefix("/api/reports/")
        .and_then(|id| report(&root, id, true))
        .context("Report unavailable. Pick another completed study.")?;
    Ok(serde_json::to_vec(&item)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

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
