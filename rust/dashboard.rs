mod findings;
mod reports;
use crate::{read_json, research::validation, state};
use anyhow::{Result, ensure};
use serde_json::Value as V;
fn recent_cards(root: &std::path::Path) -> Result<Vec<PathBuf>> {
    let dir = root.join("cards");
    if !dir.try_exists()? || !dir.symlink_metadata()?.is_dir() {
        return Ok(vec![]);
    }
    let mut paths = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| !p.is_symlink() && p.extension().is_some_and(|v| v == "json"))
        .collect::<Vec<_>>();
    paths.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    paths.truncate(100);
    Ok(paths)
}
fn cards() -> Result<Vec<V>> {
    let root = state();
    let cards = recent_cards(&root)?
        .iter()
        .filter_map(|p| reports::saved_card(&root, p.file_stem()?.to_str()?).map(|(c, _)| c))
        .collect::<Vec<_>>();
    Ok(cards)
}
fn rank(cards: &mut Vec<V>, limit: usize) {
    cards.sort_by(|a, b| score(b).total_cmp(&score(a)));
    cards.truncate(limit);
}
fn score(c: &V) -> f64 {
    c["alpha_metrics"]["alpha_score"]
        .as_f64()
        .unwrap_or_default()
}
fn txt(v: &V) -> &str {
    v.as_str().unwrap_or("—")
}
pub fn run(terminal: bool, limit: usize, port: u16) -> Result<()> {
    if !terminal {
        return serve(port, limit);
    }
    let mut cards = cards()?;
    rank(&mut cards, limit);
    for c in cards {
        println!(
            "{:>5.1}   {:<18} {:<24} {}",
            score(&c),
            txt(&c["verdict"]),
            txt(&c["alpha_metrics"]["instrument"]),
            txt(&c["analyst_summary"])
        )
    }
    Ok(())
}

use crate::{analyst, digest, home, now, plan::Settings, profile, save_json};
use anyhow::Context;
use serde_json::json;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};
use tiny_http::{Header, Method, Request, Response, Server};
fn latest(path: PathBuf) -> V {
    let Ok(mut file) = fs::File::open(path) else {
        return V::Null;
    };
    let mut s = String::new();
    let _ = file.seek(SeekFrom::End(-65536));
    let _ = file.read_to_string(&mut s);
    s.lines()
        .rev()
        .find_map(|l| serde_json::from_str(l).ok())
        .unwrap_or_default()
}
fn activity() -> Result<V> {
    let mut scans = 0;
    let mut study = false;
    let mut collecting = false;
    for p in fs::read_dir(state().join("activity"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(f) = fs::File::open(p.path())
            && matches!(f.try_lock_shared(), Err(fs::TryLockError::WouldBlock))
        {
            let name = p.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("collect-") {
                collecting = true
            } else if name.starts_with("study-") {
                study = true
            } else {
                scans += 1
            }
        }
    }
    let times = [
        "cards",
        "delivery",
        "audit/collector_requests.jsonl",
        "audit/dex_alerts.jsonl",
        "audit/auto_swarm.json",
        "audit/watch_soak.json",
        "audit/mandates",
        "memory/settlements.jsonl",
        "../profile.json",
        "../collection.json",
        "../mandates.json",
    ]
    .map(|p| {
        fs::metadata(state().join(p))
            .and_then(|m| m.modified())
            .ok()
    });
    Ok(
        json!({"scans":scans,"study":study,"collecting":collecting,"revision":digest(format!("{times:?}")),
        "research":crate::control::status()?}),
    )
}
fn summary(limit: usize) -> Result<V> {
    let mut cards = cards()?;
    let roster = crate::mandates::load()?;
    // A low-scoring or rejected finding can be absent from the ranked list.
    // Still show its delivery decision for the exact saved mandate.
    let mut checks = json!({});
    for m in &roster {
        let revision = m.revision();
        let recent = cards
            .iter()
            .find(|c| c["mandate_id"] == m.id && c["mandate_revision"] == revision);
        let indexed;
        let last = if recent.is_some() {
            recent
        } else {
            indexed = reports::latest_for_mandate(&state(), &m.id, &revision);
            indexed.as_ref()
        };
        if let Some(c) = last {
            let id = txt(&c["card_id"]);
            let delivery = reports::delivery(&state(), id).unwrap_or_default();
            checks[&m.id] = json!({"id":id,"time":c["created_utc"],"verdict":c["verdict"],
                "reason":delivery["reason"],"sent":delivery["sent"]});
        }
    }
    rank(&mut cards, limit);
    let staged = state().join("staged");
    let mut html = cards
        .iter()
        .map(|card| findings::render(card, &staged))
        .collect::<String>();
    let p = if home().join("profile.json").exists() {
        profile()?
    } else {
        V::Null
    };
    if html.is_empty() {
        let (hint, cmd) = if p.is_null() {
            (
                "Create a profile in a second terminal before starting a live scan.",
                "setup",
            )
        } else {
            (
                "Use the research controls above or run a single scan in a terminal.",
                "run --live",
            )
        };
        html.push_str(&format!(r#"<article class="empty">
            <div><b>No findings yet</b><p>{hint}</p></div>
            <button id="copy" title="Copy command"><code>./edgeforager {cmd}</code>
            <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true"><rect x="8" y="8" width="12" height="13" rx="2"/><path d="M5 16a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2"/></svg></button>
        </article>"#));
    }
    let settings = &roster[0].settings;
    let mandates = roster.iter().map(|m| m.view()).collect::<Vec<_>>();
    let last = latest(state().join("audit/collector_requests.jsonl"));
    let dex = latest(state().join("audit/dex_alerts.jsonl"));
    let swarm = read_json(state().join("audit/auto_swarm.json")).unwrap_or_default();
    let watch = read_json(state().join("audit/watch_soak.json")).unwrap_or_default();
    let mem = latest(state().join("memory/settlements.jsonl"));
    let resources = analyst::resources()?;
    let models = analyst::models()?;
    let models: Vec<_> = models
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .map(
            |m| json!({"id":m["id"],"name":m["display_name"],"backend":m["backend"],"installed":m["installed"]}),
        )
        .collect();
    let lead = cards
        .iter()
        .filter(|c| {
            c["source_mode"] == "live-openshell-a"
                && c["verdict"] == "REVIEW"
                && c["rejected_by_validator"] == false
                && c["sandbox_checks_matched"] == true
                && (c["asset_class"] != "crypto"
                    || (dex["card_id"] == c["card_id"] && dex["confirmed"] == true))
        })
        .max_by_key(|c| txt(&c["created_utc"]))
        .map(|c| txt(&c["card_id"]));
    Ok(
        json!({"activity":activity()?,"lead":lead,"count":cards.len(),"html":html,"settings":settings,"mandates":mandates,"mandate_checks":checks,"model":p["active_chat_model"],"alerts":p["notifications"]["mode"],"mandate":p["research_mandate"],"last":last,"dex":dex,"study":swarm,"watch":{"completed":watch["cycles_completed"],"failed":watch["cycles_failed"],"partial":watch["partial_cycles"]},"memory":mem,"resources":resources,"models":models}),
    )
}
fn update(path: &str, data: &V) -> Result<V> {
    if path == "/api/alerts" {
        return crate::decisions::telegram::update(data);
    }
    if path == "/api/validation" {
        return validation::start(data);
    }
    if path == "/api/validation/mandate" {
        return validation::save_mandate(data);
    }
    if path == "/api/research" {
        crate::control::change(data)?;
        return activity();
    }
    if path == "/api/evidence" {
        return evidence_preview(data);
    }
    if path == "/api/mandates" {
        return crate::mandates::save(data);
    }
    if path == "/api/mandate" {
        let mut p = profile()?;
        let text = data["mandate"]
            .as_str()
            .context("Missing instructions")?
            .trim();
        ensure!(
            !text.is_empty() && text.len() <= 4096,
            "Write between 1 and 4096 bytes of instructions."
        );
        ensure!(
            p["research_mandate"] == data["previous"],
            "Instructions changed. Reload before editing."
        );
        p["research_mandate"] = json!(text);
        save_json(home().join("profile.json"), &p)?;
        return Ok(json!({"mandate":text}));
    }
    let settings: Settings = serde_json::from_value(data["settings"].clone())?;
    let plan = settings.plan("", true)?;
    if path == "/api/collection" {
        ensure!(
            serde_json::to_value(Settings::load()?)? == data["previous"],
            "Settings changed. Reload before editing."
        );
        settings.save()?;
    }
    Ok(json!({"settings":settings,"plan":plan,"ts":now()}))
}
fn handler(
    req: &mut Request,
    port: u16,
    token: &str,
    limit: usize,
) -> Result<(&'static str, Vec<u8>)> {
    let header = |name: &'static str| {
        req.headers()
            .iter()
            .find(|h| h.field.equiv(name))
            .map(|h| h.value.as_str())
            .unwrap_or("")
    };
    let host = header("Host");
    ensure!(
        host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}"),
        "Invalid host"
    );
    let path = req.url().to_string();
    let json_type = "application/json; charset=utf-8";
    if *req.method() == Method::Post {
        ensure!(
            matches!(
                path.as_str(),
                "/api/alerts"
                    | "/api/collection"
                    | "/api/preview"
                    | "/api/evidence"
                    | "/api/mandate"
                    | "/api/mandates"
                    | "/api/research"
                    | "/api/validation"
                    | "/api/validation/mandate"
            ) && header("Origin") == format!("http://{host}")
                && header("X-EdgeForager") == token
                && header("Content-Type") == "application/json",
            "Invalid local request"
        );
        ensure!(
            req.body_length().is_some_and(|n| n <= 32768),
            "Settings too large"
        );
        let data: V = serde_json::from_reader(req.as_reader().take(32769))?;
        return Ok((json_type, serde_json::to_vec(&update(&path, &data)?)?));
    }
    ensure!(*req.method() == Method::Get, "Invalid method");
    Ok(match path.as_str() {
        "/" => (
            "text/html; charset=utf-8",
            include_str!("web/index.html")
                .replace("{{TOKEN}}", token)
                .replace("{{SKY}}", include_str!("web/sky.html"))
                .replace("{{MO}}", include_str!("../src/assets/mo.svg"))
                .into_bytes(),
        ),
        "/Inter.woff2" => ("font/woff2", include_bytes!("web/Inter.woff2").to_vec()),
        "/Mono.woff2" => ("font/woff2", include_bytes!("web/Mono.woff2").to_vec()),
        "/Source.woff2" => ("font/woff2", include_bytes!("web/Source.woff2").to_vec()),
        "/mo-solo.png" => (
            "image/png",
            include_bytes!("../src/assets/mo-solo.png").to_vec(),
        ),
        "/style.css" => (
            "text/css",
            concat!(
                include_str!("web/style.css"),
                "\n",
                include_str!("web/findings.css")
            )
            .as_bytes()
            .to_vec(),
        ),
        "/validation.js" => (
            "text/javascript",
            include_bytes!("web/validation.js").to_vec(),
        ),
        "/research-status.js" => (
            "text/javascript",
            include_bytes!("web/research-status.js").to_vec(),
        ),
        "/app.js" => ("text/javascript", include_bytes!("web/app.js").to_vec()),
        "/timeline.js" => (
            "text/javascript",
            include_bytes!("web/timeline.js").to_vec(),
        ),
        "/reports.js" => ("text/javascript", include_bytes!("web/reports.js").to_vec()),
        p if p == "/api/reports" || p.starts_with("/api/reports/") => {
            (json_type, reports::response(p)?)
        }
        "/logo.svg" => (
            "image/svg+xml",
            include_bytes!("../src/assets/logo-dark.svg").to_vec(),
        ),
        "/favicon.svg" => (
            "image/svg+xml",
            include_bytes!("../src/assets/favicon.svg").to_vec(),
        ),
        "/favicon-32.png" | "/favicon.ico" => (
            "image/png",
            include_bytes!("../src/assets/favicon-32.png").to_vec(),
        ),
        "/favicon-180.png" => (
            "image/png",
            include_bytes!("../src/assets/favicon-180.png").to_vec(),
        ),
        "/mo.js" => (
            "text/javascript",
            include_bytes!("../src/assets/mo.js").to_vec(),
        ),
        "/mo.png" => ("image/png", include_bytes!("../src/assets/mo.png").to_vec()),
        "/api/alerts" => (
            json_type,
            serde_json::to_vec(&crate::decisions::telegram::summary()?)?,
        ),
        "/api/validation" => (json_type, serde_json::to_vec(&validation::list()?)?),
        "/mo.json" => (json_type, serde_json::to_vec(&activity()?)?),
        "/api/summary" => (json_type, serde_json::to_vec(&summary(limit)?)?),
        _ => anyhow::bail!("Unknown route"),
    })
}
fn serve(port: u16, limit: usize) -> Result<()> {
    ensure!(port > 0, "Choose a nonzero dashboard port");
    let server = Server::http(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    println!("EdgeForager dashboard · http://127.0.0.1:{port}/");
    for mut req in server.incoming_requests() {
        let (status, mime, data) = match handler(&mut req, port, &token, limit) {
            Ok((mime, data)) => (200, mime, data),
            Err(err) => (
                400,
                "application/json",
                serde_json::to_vec(&json!({"error":err.to_string()}))?,
            ),
        };
        let mut r = Response::from_data(data).with_status_code(status);
        for (key, val) in [
            ("Content-Type", mime),
            ("Cache-Control", "no-store"),
            ("X-Content-Type-Options", "nosniff"),
            (
                "Content-Security-Policy",
                "default-src 'self'; frame-ancestors 'none'; object-src 'none'; base-uri 'none'; form-action 'self'; style-src 'self' 'unsafe-inline'",
            ),
            ("Referrer-Policy", "no-referrer"),
        ] {
            r.add_header(Header::from_bytes(key, val).unwrap());
        }
        let _ = req.respond(r);
    }
    Ok(())
}

// At most one background inference per dashboard. Never block the HTTP
// loop or start a model on each keystroke. Results stay in memory and
// belong only to the exact saved question and selected local model.
#[derive(Default)]
struct Planning {
    key: String,
    running: bool,
    hints: V,
}
fn evidence_preview(data: &V) -> Result<V> {
    static JOB: std::sync::Mutex<Option<Planning>> = std::sync::Mutex::new(None);
    let q = data["question"]
        .as_str()
        .context("Missing question")?
        .trim();
    let settings = serde_json::from_value(data["settings"].clone())?;
    let mut result = crate::evidence::suggest(q, &settings, &V::Null)?;
    if data["saved"] != true || crate::evidence::generic(q) {
        return Ok(result);
    }
    let p = profile()?;
    let id = data["id"].as_str().unwrap_or(crate::mandates::PRIMARY);
    if !crate::mandates::load()?
        .iter()
        .any(|m| m.id == id && m.question == q)
    {
        return Ok(result);
    }
    let Some(id) = p["active_chat_model"].as_str() else {
        return Ok(result);
    };
    let models = crate::analyst::models()?;
    if models[id]["backend"] != "llama-server" || models[id]["installed"] != true {
        return Ok(result);
    }
    let key = digest(json!([q, id]).to_string());
    let mut guard = JOB
        .lock()
        .map_err(|_| anyhow::anyhow!("Planner lock unavailable"))?;
    let job = guard.get_or_insert_with(Planning::default);
    if job.key == key && !job.running && (job.hints.is_object() || data["retry"] != true) {
        if job.hints.is_object() {
            result = crate::evidence::suggest(q, &settings, &job.hints)?
        } else {
            result["fallback"] = json!(true)
        }
        return Ok(result);
    }
    if !job.running {
        *job = Planning {
            key,
            running: true,
            hints: V::Null,
        };
        let (id, q) = (id.to_owned(), q.to_owned());
        std::thread::spawn(move || {
            let answer = crate::analyst::Analyst::new(&id, None).and_then(|a| a.evidence_hints(&q));
            if let Ok(mut guard) = JOB.lock()
                && let Some(job) = guard.as_mut()
            {
                job.running = false;
                job.hints = answer.unwrap_or_default();
            }
        });
    }
    result["pending"] = json!(true);
    Ok(result)
}
