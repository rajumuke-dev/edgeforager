//! Host-only Telegram delivery. Optional one-shot QR lookup. No command listener or agent text.
use super::*;
use crate::{digest, profile};
use std::{
    io::{self, IsTerminal},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    process::Command,
    time::Duration,
};

const TEST: &str = "EdgeForager · Test alert\nMo is ready to send research alerts to this private chat. No action is needed.";
// Keep plain text for the CLI and other channels. Telegram's direct API
// takes UTF-16 entity offsets, while OpenClaw renders Markdown itself.
fn lines(text: &str) -> impl Iterator<Item = (bool, &str)> {
    let market = text.starts_with("EdgeForager · Research alert\n")
        || text.starts_with("EdgeForager · DEMO · Historical replay\n");
    text.lines()
        .enumerate()
        .map(move |(i, line)| (i == 0 || (i == 1 && market) || line == "Next check", line))
}

pub(super) fn markdown(text: &str) -> String {
    lines(text)
        .map(|(bold, line)| {
            if bold {
                format!("**{line}**")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn entities(text: &str) -> Vec<Value> {
    let mut offset = 0;
    let mut result = Vec::new();
    for (bold, line) in lines(text) {
        let length = line.encode_utf16().count();
        if bold && length > 0 {
            result.push(json!({"type":"bold","offset":offset,"length":length}));
        }
        offset += length + 1;
    }
    result
}

#[derive(clap::Subcommand)]
pub enum AlertCommand {
    /// Inspect health transitions. --notify sends only a new incident or recovery.
    Health {
        #[arg(long)]
        notify: bool,
    },
    /// Preview the previous UTC day. --notify sends once per day.
    Daily {
        #[arg(long)]
        notify: bool,
    },
    /// Pair a new send-only Telegram bot with a private owner chat
    Pair {
        /// Scan a one-time link instead of looking up a Telegram ID
        #[arg(long)]
        qr: bool,
    },
    /// Issue a single-use dashboard settings code, valid for five minutes
    Code,
    /// Send one clearly labelled private Telegram test
    Test,
    /// Show redacted preferences and the most recent test receipt
    Status,
}

fn owner_file(name: &str) -> Result<Value> {
    let f = fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(home().join(name))
        .context("Missing owner credentials")?;
    let meta = f.metadata()?;
    // SAFETY: geteuid has no preconditions.
    ensure!(
        meta.is_file() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
        "Owner credentials must be private"
    );
    serde_json::from_reader(f).context("Invalid owner credentials")
}

fn private_id(id: &str) -> bool {
    alerts::target("telegram", id)
        && !id.starts_with('0')
        && id.parse::<u64>().is_ok_and(|v| v < 1 << 52)
}

fn token_valid(token: &str) -> bool {
    static TOKEN_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"^[1-9][0-9]{4,15}:[a-zA-Z0-9_-]{30,100}$").unwrap()
    });
    TOKEN_RE.is_match(token)
}

fn credentials(n: &Value) -> Result<Value> {
    let c = owner_file("telegram-bot.json")?;
    ensure!(
        c["owner"] == n["target"]
            && private_id(strval(&c["owner"]))
            && token_valid(strval(&c["token"]))
            && c["pairing"] == n["pairing"]
            && n["pairing"]
                .as_str()
                .is_some_and(|s| Uuid::parse_str(s).is_ok()),
        "Pairing changed"
    );
    Ok(c)
}

pub(crate) fn authorized(n: &Value) -> bool {
    let id = strval(&n["target"]);
    if n["channel"] != "telegram" || !private_id(id) || n["account"] != "default" {
        return false;
    }
    if n["mode"] == "telegram-bot" {
        return credentials(n).is_ok();
    }
    n["mode"] == "openclaw-channel"
        && channels::owner(strval(&n["openclaw_profile"])).as_deref() == Some(id)
}

fn telegram_client() -> Result<&'static reqwest::blocking::Client> {
    static CLIENT: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    crate::init_tls();
    let built = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| anyhow::anyhow!("Telegram client unavailable"))?;
    Ok(CLIENT.get_or_init(|| built))
}

// Never propagate a reqwest error. It may include the bot token in the URL.
fn api(token: &str, method: &str, body: Value) -> Result<Value> {
    ensure!(token_valid(token), "Invalid Telegram bot token");
    let client = telegram_client()?;
    let result = client.post(format!("https://api.telegram.org/bot{token}/{method}"))
        .json(&body).send().and_then(|r| r.error_for_status()?.json::<Value>())
        .map_err(|_|anyhow::anyhow!("Telegram request unsuccessful. Check the bot token and press Start in the private chat."))?;
    ensure!(result["ok"] == true, "Telegram request declined");
    Ok(result["result"].clone())
}
// Recheck consent and freshness after the two network round trips. A
// short-lived quote can expire while the bot configuration is checked.
fn send_direct(
    id: &str,
    text: &str,
    mut call: impl FnMut(&str, Value) -> Result<Value>,
    before_send: impl FnOnce() -> Option<&'static str>,
) -> Result<&'static str> {
    ensure!(private_id(id), "Private Telegram ID required");
    check_bot(&mut call)?;
    if let Some(reason) = before_send() {
        return Ok(reason);
    }
    let result = call(
        "sendMessage",
        json!({"chat_id":id.parse::<u64>()?,"text":text,"entities":entities(text),"protect_content":true,"link_preview_options":{"is_disabled":true}}),
    )?;
    ensure!(private_receipt(&result, id), "No private message receipt");
    Ok("sent")
}

fn check_bot(mut call: impl FnMut(&str, Value) -> Result<Value>) -> Result<Value> {
    let me = call("getMe", json!({}))?;
    ensure!(
        me["is_bot"] == true && me["can_join_groups"] == false,
        "Disable group invitations using /setjoingroups in BotFather"
    );
    ensure!(
        call("getWebhookInfo", json!({}))?["url"] == "",
        "Use a dedicated bot without a webhook"
    );
    Ok(me)
}
fn private_receipt(result: &Value, id: &str) -> bool {
    result["chat"]["type"] == "private"
        && result["chat"]["id"]
            .as_u64()
            .is_some_and(|v| v.to_string() == id)
        && result["message_id"].as_u64().is_some_and(|v| v > 0)
}
pub(super) fn send(n: &Value, text: &str, expires_at: Option<i64>) -> &'static str {
    let Ok(c) = credentials(n) else {
        return "unauthorized";
    };
    send_direct(
        strval(&c["owner"]),
        text,
        |method, body| api(strval(&c["token"]), method, body),
        || {
            let current = profile().and_then(|p| alerts::notifications(&p["notifications"]));
            if current.as_ref().ok() != Some(n) || credentials(n).ok().as_ref() != Some(&c) {
                return Some("settings-changed");
            }
            expiry_status(expires_at)
        },
    )
    .unwrap_or("unconfirmed")
}

fn expiry_status(expires_at: Option<i64>) -> Option<&'static str> {
    expires_at
        .filter(|end| Utc::now().timestamp_millis() > end.saturating_mul(1000))
        .map(|_| "stale-quote")
}

// A fresh dedicated bot only. Never acknowledge updates, persist message
// bodies, accept forwarded links, or infer an owner from the last sender.
fn linked_owner(updates: &Value, nonce: &str) -> Result<String> {
    let command = format!("/start {nonce}");
    let mut owner = None;
    for update in rows(updates) {
        let m = &update["message"];
        if m["text"] != command
            || m["chat"]["type"] != "private"
            || m["from"]["is_bot"] != false
            || m["from"]["id"] != m["chat"]["id"]
            || m.get("forward_origin").is_some()
            || m.get("via_bot").is_some()
        {
            continue;
        }
        let Some(id) = m["chat"]["id"]
            .as_u64()
            .map(|n| n.to_string())
            .filter(|id| private_id(id))
        else {
            continue;
        };
        ensure!(
            owner.as_ref().is_none_or(|old| old == &id),
            "Link used by multiple chats. Start again."
        );
        owner = Some(id);
    }
    owner.context("No matching private chat. Scan a fresh link, tap Start, then press Enter. Use alerts pair without --qr for manual entry.")
}

fn scan_link(token: &str) -> Result<String> {
    use qrcode::{QrCode, render::unicode::Dense1x2};
    let me = check_bot(|method, body| api(token, method, body))?;
    let name = strval(&me["username"]);
    ensure!(
        (5..=32).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && name.to_ascii_lowercase().ends_with("bot"),
        "Invalid Telegram bot username"
    );
    let nonce = Uuid::new_v4().simple().to_string();
    let link = format!("https://t.me/{name}?start={nonce}");
    // Black modules on a white quiet zone, including on dark terminals.
    let qr = QrCode::new(&link)?
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .build();
    let start = std::time::Instant::now();
    println!(
        "Scan with your phone and tap Start in Telegram within five minutes. Keep this link private.\n{qr}\n{link}"
    );
    channels::ask("Press Enter after tapping Start.")?;
    let valid = || start.elapsed() < Duration::from_secs(300);
    ensure!(valid(), "Link expired. Pair again.");
    let updates = api(token, "getUpdates", json!({"limit":100,"timeout":0}))?;
    ensure!(valid(), "Link expired. Pair again.");
    linked_owner(&updates, &nonce)
}

fn pair(qr: bool) -> Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "Pair in a local terminal"
    );
    let initial = profile()?;
    let known = channels::owner("");
    println!(
        "Create a separate bot at https://t.me/BotFather with /newbot and disable groups with /setjoingroups. Never reuse the main bot token."
    );
    let id = if let Some(id) = known {
        println!(
            "Using the single OpenClaw owner's private Telegram chat. Tap Start in the new bot."
        );
        Some(id)
    } else if qr {
        println!(
            "QR pairing reads pending updates from the new bot once to match your private Start link. No messages are saved."
        );
        None
    } else {
        println!(
            "Tap Start in the new bot. To scan a link instead, use ./edgeforager alerts pair --qr."
        );
        let id = channels::ask("Enter your own private numeric Telegram user ID")?;
        ensure!(private_id(&id), "Expected a private numeric Telegram ID");
        Some(id)
    };
    ensure!(
        std::path::Path::new("/usr/bin/systemd-ask-password").is_file(),
        "Install systemd-ask-password on this host to enter the token securely."
    );
    if !channels::yes(
        "Send one verification code and replace the alert destination after verification?",
    )? {
        return Ok(());
    }
    let output = Command::new("/usr/bin/systemd-ask-password")
        .stdin(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .args(["--echo=no", "--timeout=180", "New bot token"])
        .output()?;
    ensure!(output.status.success(), "Token entry cancelled");
    let token = std::str::from_utf8(&output.stdout)
        .ok()
        .context("Invalid token")?
        .trim();
    let id = match id {
        Some(id) => id,
        None => scan_link(token)?,
    };
    let code = format!("{:08}", rand::random_range(0..100_000_000u32));
    send_direct(
        &id,
        &format!(
            "EdgeForager · Pairing code {code}\nEnter this only in the pairing terminal within five minutes. Never share it."
        ),
        |method, body| api(token, method, body),
        || None,
    )?;
    let start = std::time::Instant::now();
    ensure!(
        channels::ask("Code from Telegram")? == code && start.elapsed() < Duration::from_secs(300),
        "Verification failed or expired"
    );
    let _guard = preferences_lock()?;
    let mut p = profile()?;
    ensure!(
        p["notifications"] == initial["notifications"],
        "Preferences changed during pairing. Start again."
    );
    let pairing = Uuid::new_v4().to_string();
    let mut n = alerts::notifications(&p["notifications"])
        .or_else(|_| alerts::notifications(&Value::Null))?;
    n["mode"] = json!("telegram-bot");
    n["channel"] = json!("telegram");
    n["openclaw_profile"] = json!("");
    n["account"] = json!("default");
    n["target"] = json!(id);
    n["scheduled_only"] = json!(true);
    n["pairing"] = json!(pairing);
    p["notifications"] = alerts::notifications(&n)?;
    save_json(
        home().join("telegram-bot.json"),
        &json!({"token":token,"owner":id,"pairing":pairing}),
    )?;
    save_json(home().join("profile.json"), &p)?;
    println!(
        "Paired. Only a private reminder will be sent. Review delivery settings under Alerts."
    );
    Ok(())
}

pub(super) fn identity(n: &Value) -> String {
    digest(
        json!([
            n["mode"],
            n["target"],
            n["channel"],
            n["account"],
            n["openclaw_profile"],
            n["pairing"]
        ])
        .to_string(),
    )
}
fn revision(n: &Value) -> String {
    // The public revision must not serve as a guessable hash of a chat ID.
    let stamp = fs::metadata(home().join("profile.json"))
        .ok()
        .map(|m| (m.ino(), m.mtime(), m.mtime_nsec()));
    digest(
        json!([
            stamp,
            n["delivery"],
            n["min_score"],
            n["scheduled_only"],
            n["cooldown_seconds"]
        ])
        .to_string(),
    )
}
fn status(n: &Value) -> Value {
    let test = read_json(state().join("telegram-test.json")).unwrap_or_default();
    let receipt = if test["route"] == identity(n) {
        json!({"at":test["at"],"sent":test["sent"]})
    } else {
        Value::Null
    };
    json!({"configured":n["channel"]=="telegram" && n["mode"]!="local","authorized":authorized(n),
       "dedicated":n["mode"]=="telegram-bot","delivery":n["delivery"],"private":n["scheduled_only"],
       "min_score":n["min_score"],"cooldown_seconds":n["cooldown_seconds"],"test":receipt,
       "preview":alerts::REMINDER,"examples":previews(),"revision":revision(n)})
}
fn previews() -> Value {
    let formatted = |text: &str| json!(lines(text).collect::<Vec<_>>());
    json!({"instant":formatted(&alerts::example()),"daily":formatted(&alerts::digest_message(false, 3)),
        "private":formatted(alerts::REMINDER),"private_daily":formatted(&alerts::digest_message(true, 0))})
}

pub fn summary() -> Result<Value> {
    Ok(status(&alerts::notifications(
        &profile()?["notifications"],
    )?))
}
fn preferences_lock() -> Result<fs::File> {
    let lock = fs::File::options()
        .create(true)
        .append(true)
        .open(state().join("alert-code.lock"))?;
    lock.lock()?;
    Ok(lock)
}

pub fn command(cmd: AlertCommand) -> Result<()> {
    match cmd {
        AlertCommand::Health { notify } => monitor::command(false, notify)?,
        AlertCommand::Daily { notify } => monitor::command(true, notify)?,
        AlertCommand::Pair { qr } => pair(qr)?,
        AlertCommand::Status => {
            let mut status = summary()?;
            status.as_object_mut().unwrap().remove("examples");
            println!("{status:#}");
        }
        AlertCommand::Code => {
            let _guard = preferences_lock()?;
            let n = alerts::notifications(&profile()?["notifications"])?;
            ensure!(
                authorized(&n),
                "Pair a Telegram owner before requesting an approval code."
            );
            let code = Uuid::new_v4().simple().to_string();
            save_json(
                home().join("alert-code.json"),
                &json!({"hash":digest(&code),"expires":now()+300,"revision":revision(&n)}),
            )?;
            println!("{code}");
        }
        AlertCommand::Test => {
            let n = alerts::notifications(&profile()?["notifications"])?;
            ensure!(
                authorized(&n),
                "No authorized owner chat. Run edgeforager alerts pair."
            );
            let result = alerts::send(&n, TEST);
            save_json(
                state().join("telegram-test.json"),
                &json!({"route":identity(&n),"at":Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs,true),"sent":result=="sent"}),
            )?;
            ensure!(
                result == "sent",
                "Test {result}. Check Telegram before retrying."
            );
            println!("Telegram accepted one private test alert.");
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    revision: String,
    code: String,
    delivery: String,
    private: bool,
    min_score: f64,
    cooldown_seconds: i64,
}
pub fn update(data: &Value) -> Result<Value> {
    let req: Preferences = serde_json::from_value(data.clone())
        .map_err(|_| anyhow::anyhow!("Invalid alert preferences"))?;
    let _guard = preferences_lock()?;
    let original = profile()?;
    let mut p = original.clone();
    let mut n = alerts::notifications(&p["notifications"])?;
    ensure!(
        req.revision == revision(&n),
        "Alert settings changed. Reload the page."
    );
    ensure!(
        authorized(&n) && (60..=86400).contains(&req.cooldown_seconds),
        "Check the owner chat and cooldown"
    );
    n["delivery"] = json!(req.delivery);
    n["scheduled_only"] = json!(req.private);
    n["min_score"] = json!(req.min_score);
    n["cooldown_seconds"] = json!(req.cooldown_seconds);
    p["notifications"] = alerts::notifications(&n)?;
    let key = owner_file("alert-code.json").unwrap_or_default();
    ensure!(
        key["hash"] == digest(req.code.trim())
            && key["revision"] == req.revision
            && key["expires"].as_i64().is_some_and(|v| v > now()),
        "Invalid or expired owner code. Run edgeforager alerts code on the Spark."
    );
    fs::remove_file(home().join("alert-code.json"))?;
    ensure!(
        profile()? == original,
        "Preferences changed. Reload the page."
    );
    save_json(home().join("profile.json"), &p)?;
    Ok(status(&n))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pairing_link_requires_a_unique_private_sender_and_exact_nonce() {
        let msg = |id: u64| json!({"message":{"chat":{"type":"private","id":id},"from":{"id":id,"is_bot":false},"text":"/start fresh"}});
        let one = msg(123456);
        assert_eq!(linked_owner(&json!([one]), "fresh").unwrap(), "123456");
        assert!(linked_owner(&json!([one]), "old").is_err());
        assert!(linked_owner(&json!([one, msg(654321)]), "fresh").is_err());
        for (key, value) in [
            ("chat", json!({"id":123456,"type":"group"})),
            ("from", json!({"id":123456,"is_bot":true})),
            ("from", json!({"id":654321,"is_bot":false})),
            ("forward_origin", json!({})),
            ("via_bot", json!({})),
            ("text", json!("/start fresh-more")),
        ] {
            let mut bad = one.clone();
            bad["message"][key] = value;
            assert!(linked_owner(&json!([bad]), "fresh").is_err());
        }
    }

    #[test]
    fn require_matching_private_owner_and_closed_dm_policy() {
        let cfg = json!({"commands":{"ownerAllowFrom":["telegram:123456"]},"channels":{"telegram":{"dmPolicy":"allowlist","allowFrom":[123456]}}});
        assert_eq!(channels::configured_owner(&cfg).as_deref(), Some("123456"));
        for bad in [
            json!(["*"]),
            json!([]),
            json!([123456, 567890]),
            json!([-123456]),
            json!(["567890"]),
        ] {
            let mut c = cfg.clone();
            c["channels"]["telegram"]["allowFrom"] = bad.clone();
            assert!(channels::configured_owner(&c).is_none());
            let mut c = cfg.clone();
            c["channels"]["telegram"]["accounts"]["default"]["allowFrom"] = bad;
            assert!(channels::configured_owner(&c).is_none());
        }
        let mut c = cfg;
        c["channels"]["telegram"]["dmPolicy"] = json!("open");
        assert!(channels::configured_owner(&c).is_none());
    }
    #[test]
    fn bot_policy_and_expiry_are_checked_before_send() -> Result<()> {
        for (groups, webhook, deadline, expected) in [
            (true, "", None, "blocked"),
            (false, "https://example.invalid", None, "blocked"),
            (false, "", Some(1), "stale-quote"),
            (false, "", None, "sent"),
        ] {
            let mut sent = false;
            let status = send_direct(
                "123456",
                TEST,
                |method, body| {
                    Ok(match method {
                        "getMe" => json!({"is_bot":true,"can_join_groups":groups}),
                        "getWebhookInfo" => json!({"url":webhook}),
                        "sendMessage" => {
                            sent = true;
                            assert_eq!(body["chat_id"], 123456);
                            assert_eq!(body["text"], TEST);
                            assert_eq!(body["entities"],json!([{"type":"bold","offset":0,"length":"EdgeForager · Test alert".encode_utf16().count()}]));
                            assert_eq!(body["protect_content"], true);
                            json!({"message_id":1,"chat":{"type":"private","id":123456}})
                        }
                        _ => panic!("Unexpected API call"),
                    })
                },
                || expiry_status(deadline),
            )
            .unwrap_or("blocked");
            assert_eq!(status, expected);
            assert_eq!(sent, expected == "sent");
        }
        Ok(())
    }
    #[test]
    fn both_telegram_routes_emphasize_the_same_lines() {
        let text = alerts::example();
        let md = markdown(&text);
        assert!(md.starts_with("**EdgeForager · Research alert**\n**NVDA · $153.60 (+2.40%)**"));
        assert!(md.contains("\n**Next check**\n"));
        assert_eq!(md.replace("**", ""), text);
        let encoded: Vec<_> = text.encode_utf16().collect();
        let headings: Vec<_> = entities(&text)
            .iter()
            .map(|entity| {
                assert_eq!(entity["type"], "bold");
                let start = entity["offset"].as_u64().unwrap() as usize;
                let length = entity["length"].as_u64().unwrap() as usize;
                String::from_utf16(&encoded[start..start + length]).unwrap()
            })
            .collect();
        assert_eq!(
            headings,
            [
                "EdgeForager · Research alert",
                "NVDA · $153.60 (+2.40%)",
                "Next check"
            ]
        );
        assert_eq!(entities("🚀\nNext check")[1]["offset"], 3);
        assert_eq!(entities(alerts::REMINDER).len(), 1);
    }
    #[test]
    fn telegram_checks_private_destination_and_receipt() {
        for id in ["-123456", "0", "12345@evil", "@name", "9999999999999999"] {
            assert!(!private_id(id));
        }
        let mut r = json!({"message_id":33,"chat":{"id":123456,"type":"private"}});
        assert!(private_receipt(&r, "123456"));
        assert!(!private_receipt(&r, "456789"));
        r["chat"]["type"] = json!("group");
        assert!(!private_receipt(&r, "123456"));
        assert!(!token_valid("123456:abc/redirect"));
    }
}
