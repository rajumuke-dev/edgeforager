use super::*;
use std::{fs, path::PathBuf};

#[derive(clap::Args)]
pub(crate) struct Args {
    /// Private question for a local OpenClaw test designer
    #[arg(long, conflicts_with_all=["idea","offline"],required_unless_present="idea")]
    question: Option<String>,
    /// Use an exact declarative proposal without consulting a model
    #[arg(long)]
    idea: Option<PathBuf>,
    /// Explicit host-only diagnostic replay, without any sandbox attestation
    #[arg(long)]
    offline: bool,
    /// Optional forecast for a net quote above the invalidation threshold
    #[arg(long, requires = "idea")]
    probability: Option<f64>,
    #[arg(long)]
    holdout_from: String,
    #[arg(long)]
    as_of: Option<String>,
    /// Override private validation constraints for this replay only
    #[arg(long)]
    mandate: Option<PathBuf>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Request {
    question: Option<String>,
    idea: Option<Idea>,
    probability: Option<f64>,
    holdout_from: String,
    as_of: Option<String>,
    mandate: Option<Mandate>,
    #[serde(default)]
    offline: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Design {
    idea: Idea,
    objection: String,
    probability: Option<f64>,
}

fn folder() -> PathBuf {
    state().join("validations")
}
fn lock(name: &str) -> Result<fs::File> {
    fs::create_dir_all(folder())?;
    let file = fs::File::options()
        .create(true)
        .append(true)
        .open(state().join(name))?;
    file.try_lock()
        .context("Another validation is in progress")?;
    Ok(file)
}
struct Run {
    id: String,
    path: PathBuf,
    request: Request,
    start: i64,
    end: i64,
    _lock: fs::File,
}
impl Run {
    fn prepare(mut req: Request) -> Result<Self> {
        let parse = |s: &str| super::super::replay::timestamp(s).map_err(anyhow::Error::msg);
        let start = parse(&req.holdout_from)?;
        let end = req
            .as_of
            .as_deref()
            .map(parse)
            .transpose()?
            .unwrap_or_else(now);
        ensure!(
            start < end && end <= now(),
            "Choose a holdout start before the exclusive end, no later than now."
        );
        ensure!(
            req.question.is_some() != req.idea.is_some(),
            "Provide exactly one question or proposal"
        );
        if let Some(q) = &req.question {
            ensure!(
                !req.offline
                    && req.probability.is_none()
                    && !q.trim().is_empty()
                    && q.len() <= 2048,
                "A private question requires a local model and up to 2048 bytes"
            );
        }
        let m = match req.mandate.take() {
            Some(m) => m,
            None => mandate()?,
        };
        m.check()?;
        if let Some(idea) = req.idea.take() {
            req.idea = Some(Case::new(idea, m.clone(), req.probability)?.idea);
        }
        req.mandate = Some(m);
        let guard = lock("validation.lock")?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let path = folder().join(format!("{id}.json"));
        save_json(&path, &json!({"id":id,"created":now(),"status":"RUNNING"}))?;
        Ok(Self {
            id,
            path,
            request: req,
            start,
            end,
            _lock: guard,
        })
    }
    fn finish(mut self) -> Result<V> {
        let result = self.perform();
        if let Err(ref err) = result {
            save_json(
                &self.path,
                &json!({"id":self.id,"created":now(),"status":"ERROR","error":err.to_string()}),
            )?;
        }
        result
    }
    fn perform(&mut self) -> Result<V> {
        let req = &mut self.request;
        let m = req.mandate.take().unwrap();
        let mut designer = V::Null;
        let case = if let Some(idea) = req.idea.take() {
            Case::new(idea, m, req.probability)?
        } else {
            let model = crate::profile()?["active_chat_model"]
                .as_str()
                .context("Select a local model")?
                .to_owned();
            let challenge = json!({"question":req.question,"requested_evidence":crate::evidence::requirements(req.question.as_deref().unwrap_or("")),"mandate":m,"sizes_weth":[0.07,0.70],
                "horizon_seconds":[1,14*DAY],"venue":"base-dex","measurement":"same route net quote at horizon"});
            let response = analyst::Study::new(&model)?.design_test(&challenge)?;
            let raw = response["text"]
                .as_str()
                .context("Missing test design")?
                .trim();
            ensure!(raw.len() <= 4096, "Oversized test design");
            if let Ok(v) = serde_json::from_str::<V>(raw)
                && let Some(why) = v["unsupported"].as_str()
            {
                anyhow::bail!("Unsupported test. {why}")
            }
            let design: Design = serde_json::from_str(raw).context(
                "Invalid test design. Use a structured Base proposal or refine the question.",
            )?;
            ensure!(
                !design.objection.trim().is_empty() && design.objection.len() <= 1024,
                "Missing or oversized objection"
            );
            designer = json!({"runtime":response["runtime"],"objection":design.objection});
            Case::new(design.idea, m, design.probability)?
        };
        let frozen = json!({"case":case,"from":self.start,"end":self.end});
        let mut record = json!({"id":self.id,"created":now(),"status":"RUNNING","question":req.question,
            "designer":designer,"frozen":frozen,"sha256":crate::digest(serde_json::to_vec(&frozen)?),
            "mode":if req.offline {"host-only"} else {"openshell-c"},"exploratory":true});
        save_json(&self.path, &record)?;
        let job = replay_job(&[case], self.start, self.end)?;
        record["evidence_sha256"] = json!(crate::digest(serde_json::to_vec(&job)?));
        let result = if req.offline {
            worker(&job)?
        } else {
            let checked = analyst::verify_in_c(&job)?;
            record["sandbox"] = checked["sandbox"].clone();
            checked["result"].clone()
        };
        record["report"] = result["reports"][0].clone();
        record["status"] = record["report"]["status"].clone();
        record["completed"] = json!(now());
        save_json(&self.path, &record)?;
        Ok(record)
    }
}

pub(crate) fn cli(args: Args) -> Result<()> {
    let req = Request {
        idea: args
            .idea
            .map(|p| serde_json::from_reader(fs::File::open(p)?).map_err(anyhow::Error::from))
            .transpose()?,
        question: args.question,
        probability: args.probability,
        offline: args.offline,
        holdout_from: args.holdout_from,
        as_of: args.as_of,
        mandate: args
            .mandate
            .map(|p| serde_json::from_reader(fs::File::open(p)?).map_err(anyhow::Error::from))
            .transpose()?,
    };
    println!("{:#}", Run::prepare(req)?.finish()?);
    Ok(())
}

pub(crate) fn start(data: &V) -> Result<V> {
    let run = Run::prepare(serde_json::from_value(data.clone())?)?;
    let id = run.id.clone();
    std::thread::Builder::new()
        .name("validation".into())
        .spawn(move || {
            if let Err(err) = run.finish() {
                eprintln!("Validation failed. {err}");
            }
        })?;
    Ok(json!({"id":id}))
}
pub(in crate::research) fn files() -> Result<Vec<PathBuf>> {
    let mut paths = vec![];
    if folder().try_exists()? {
        ensure!(
            folder().symlink_metadata()?.is_dir(),
            "Invalid validation directory"
        );
        for item in fs::read_dir(folder())? {
            let entry = item?;
            let path = entry.path();
            if entry.file_type()?.is_file()
                && path.extension().is_some_and(|s| s == "json")
                && entry.metadata()?.len() < 512 * 1024
            {
                paths.push(path);
            }
        }
    }
    Ok(paths)
}
pub(crate) fn list() -> Result<V> {
    let mut files = files()?;
    files.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    let busy = lock("validation.lock").is_err();
    let mut runs = vec![];
    for path in files.into_iter().take(50) {
        if let Ok(mut record) = read_json(path) {
            if !busy && record["status"] == "RUNNING" {
                record["status"] = json!("INTERRUPTED");
            }
            runs.push(record);
        }
    }
    runs.sort_by_key(|r| std::cmp::Reverse(r["created"].as_i64()));
    Ok(json!({"mandate":mandate()?,"runs":runs}))
}

// Studies and eligible live cards share the same forward evaluation as
// ad hoc requests. No prompts, account data or guest filenames cross here.
pub(super) fn register(job: &V, verified: &V, source: &str) -> Result<Vec<String>> {
    let mut ids = vec![];
    let evidence = crate::digest(serde_json::to_vec(job)?);
    for (i, case) in job["cases"]
        .as_array()
        .context("Missing proposals")?
        .iter()
        .enumerate()
    {
        let report = &verified["result"]["reports"][i];
        let frozen = json!({"case":case,"from":job["from"],"end":job["end"]});
        let id = uuid::Uuid::new_v4().simple().to_string();
        let t = now();
        save_json(
            folder().join(format!("{id}.json")),
            &json!({
                "id":id,"source":source,"status":report["status"],"created":t,"completed":t,
                "frozen":frozen,"sha256":crate::digest(serde_json::to_vec(&frozen)?),
                "mode":"openshell-c","sandbox":verified["sandbox"],"evidence_sha256":evidence,
                "report":report,"exploratory":true
            }),
        )?;
        ids.push(id);
    }
    Ok(ids)
}

// Private follow-up ledger. No network requests, no model, no refitting.
// Score the same forecast on all new qualifying signals since registration.
pub(crate) fn checkpoints() -> Result<()> {
    let _lock = lock("validation-followup.lock")?;
    for path in files()? {
        let Ok(mut r) = read_json(&path) else {
            continue;
        };
        if follow_up(&mut r, now(), replay_job)? {
            save_json(&path, &r)?;
        }
    }
    Ok(())
}

fn follow_up(r: &mut V, as_of: i64, load: impl Fn(&[Case], i64, i64) -> Result<V>) -> Result<bool> {
    let Some(registered) = r["completed"].as_i64().filter(|t| (1..=as_of).contains(t)) else {
        return Ok(false);
    };
    if r["mode"] != "openshell-c"
        || r["forward"]["30"].is_object()
        || r["sha256"] != crate::digest(serde_json::to_vec(&r["frozen"])?)
    {
        return Ok(false);
    }
    let mut changed = false;
    for days in [1, 7, 30] {
        let key = days.to_string();
        let end = registered + days * DAY;
        if end > as_of || r["forward"][&key].is_object() {
            continue;
        }
        let case: Case = serde_json::from_value(r["frozen"]["case"].clone())?;
        let job = load(&[case], registered + 1, end)?;
        let mut result = worker(&job)?["reports"][0].clone();
        result["end"] = json!(end);
        r["forward"][&key] = result;
        changed = true;
    }
    Ok(changed)
}

#[test]
fn followups_use_only_new_signals_once_and_never_rewrite_history() -> Result<()> {
    let frozen =
        json!({"case":{"idea":{"name":"test"},"mandate":Mandate::default(),"probability":0.8}});
    let registered = 100;
    let mut record = json!({"completed":registered,"mode":"openshell-c","frozen":frozen,
        "sha256":crate::digest(serde_json::to_vec(&frozen)?),"report":{"status":"FAIL"}});
    let load = |cases: &[Case], from: i64, end: i64| {
        assert_eq!(from, 101);
        assert_eq!(cases[0].probability, Some(0.8));
        Ok(json!({"cases":cases,"from":from,"end":end,"rows":[],"news":[]}))
    };
    assert!(!follow_up(&mut record, registered + DAY - 1, load)?);
    assert!(follow_up(&mut record, registered + DAY, load)?);
    assert!(record["forward"]["1"]["brier"].is_null());
    assert_eq!(record["forward"]["1"]["end"], registered + DAY);
    assert!(record["forward"]["7"].is_null());
    assert!(!follow_up(&mut record, registered + DAY + 1, load)?);
    let mut changed = record.clone();
    changed["frozen"]["case"]["probability"] = json!(0.9);
    assert!(!follow_up(&mut changed, registered + 30 * DAY, load)?);
    assert!(follow_up(&mut record, registered + 31 * DAY, load)?);
    assert_eq!(record["forward"]["7"]["end"], registered + 7 * DAY);
    assert_eq!(record["forward"]["30"]["end"], registered + 30 * DAY);
    assert_eq!(record["report"]["status"], "FAIL");
    assert!(!follow_up(&mut record, registered + 32 * DAY, load)?);
    Ok(())
}
