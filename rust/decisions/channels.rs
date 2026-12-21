//! Interactive linking stays in the host terminal. Never print credential
//! dumps, raw channel output, or the full identifiers of discovered chats.
use super::*;
use alerts::{target, valid_account, valid_profile};
use std::{
    collections::BTreeMap,
    io::{self, IsTerminal, Seek, Write},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

fn directory(profile: &str) -> PathBuf {
    let suffix = if profile.is_empty() {
        String::new()
    } else {
        format!("-{profile}")
    };
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(format!(".openclaw{suffix}"))
}
pub(super) const ALERT_PROFILE: &str = "edgeforager-alerts";
fn cmd(profile: &str) -> Result<Command> {
    ensure!(valid_profile(profile), "Invalid alert profile");
    let mut c = Command::new("openclaw");
    if !profile.is_empty() {
        c.args(["--profile", profile]);
    }
    for (k, _) in std::env::vars_os() {
        if k.as_encoded_bytes().starts_with(b"AWS_")
            || k.as_encoded_bytes().starts_with(b"OPENCLAW_")
        {
            c.env_remove(k);
        }
    }
    Ok(c)
}
pub(super) fn run(
    profile: &str,
    args: &[&str],
    secs: u64,
    input: Option<&str>,
) -> Result<(bool, Value)> {
    let mut file = tempfile::tempfile()?;
    let mut p = cmd(profile)?
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(file.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    if let (Some(mut stdin), Some(data)) = (p.stdin.take(), input) {
        stdin.write_all(data.as_bytes())?;
    }
    let Some(status) = p.wait_timeout(Duration::from_secs(secs))? else {
        let _ = p.kill();
        let _ = p.wait();
        anyhow::bail!("OpenClaw timed out")
    };
    file.rewind()?;
    Ok((
        status.success(),
        serde_json::from_reader(file).unwrap_or_default(),
    ))
}
fn query(profile: &str, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    match run(profile, &args, 12, None) {
        Ok((true, v)) => v,
        _ => Value::Null,
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Account {
    profile: String,
    channel: String,
    id: String,
    ready: bool,
}
impl Account {
    fn label(&self) -> String {
        format!(
            "{} · {} / {} · {}",
            self.channel,
            if self.profile.is_empty() {
                "main"
            } else {
                &self.profile
            },
            self.id,
            if self.ready {
                "connected"
            } else {
                "connection unverified"
            }
        )
    }
    fn connected(&self) -> bool {
        inventory(&self.profile)
            .iter()
            .any(|a| a.id == self.id && a.channel == self.channel && a.ready)
    }
    fn start(&self) -> Result<bool> {
        if self.profile != ALERT_PROFILE
            || !yes(
                "Install or start the dedicated local alerts gateway on port 19872 and disable incoming messages for this account?",
            )?
        {
            return Ok(false);
        }
        let mut settings = json!({"dmPolicy":"disabled","groupPolicy":"disabled"});
        if self.channel == "whatsapp" {
            settings["selfChatMode"] = json!(true);
        }
        let patch = json!({"gateway":{"mode":"local","bind":"loopback","port":19872},
            "channels":{(self.channel.clone()):{"accounts":{(self.id.clone()):settings}}}});
        Ok(run(
            &self.profile,
            &["config", "patch", "--stdin"],
            90,
            Some(&patch.to_string()),
        )?
        .0 && run(
            &self.profile,
            &["gateway", "install", "--port", "19872", "--json"],
            90,
            None,
        )?
        .0 && run(&self.profile, &["gateway", "start", "--json"], 90, None)?.0
            && self.connected())
    }
}
fn inventory(profile: &str) -> Vec<Account> {
    let list = query(profile, &["channels", "list"]);
    let config = if !list["chat"].is_object() {
        read_json(directory(profile).join("openclaw.json")).unwrap_or_default()
    } else {
        Value::Null
    };
    let status = query(profile, &["channels", "status", "--timeout", "6000"]);
    let mut out = vec![];
    for ch in ["telegram", "whatsapp"] {
        let mut ids = BTreeMap::new();
        let entry = &list["chat"][ch];
        for id in rows(entry.get("accounts").unwrap_or(entry)) {
            if valid_account(strval(id)) {
                ids.insert(strval(id), false);
            }
        }
        let fallback = &config["channels"][ch];
        if fallback.is_object() && fallback["enabled"] != false {
            if let Some(accounts) = fallback["accounts"].as_object() {
                for id in accounts.keys().filter(|id| valid_account(id)) {
                    ids.insert(id.as_str(), false);
                }
            } else {
                ids.insert("default", false);
            }
        }
        for row in rows(&status["channelAccounts"][ch]) {
            let id = strval(&row["accountId"]);
            if !valid_account(id) {
                continue;
            }
            let ready = row["running"] == true
                && row["enabled"] != false
                && row["configured"] != false
                && row["connected"] != false
                && (ch != "whatsapp" || row["connected"] == true && row["linked"] == true);
            if ready || row["configured"] == true || row["linked"] == true {
                ids.insert(id, ready);
            }
        }
        for (id, ready) in ids {
            out.push(Account {
                profile: profile.into(),
                channel: ch.into(),
                id: id.into(),
                ready,
            });
        }
    }
    out
}
pub(super) fn ask(label: &str) -> Result<String> {
    print!("{label} ");
    io::stdout().flush()?;
    let mut s = String::new();
    ensure!(
        io::stdin().read_line(&mut s)? > 0,
        "Input ended during setup"
    );
    Ok(s.trim().into())
}
pub(super) fn yes(label: &str) -> Result<bool> {
    Ok(matches!(
        ask(&format!("{label} [y/N]"))?.to_lowercase().as_str(),
        "yes" | "y"
    ))
}
fn choose(label: &str, options: &[String]) -> Result<usize> {
    for (i, opt) in options.iter().enumerate() {
        println!("  {}. {opt}", i + 1);
    }
    loop {
        let s = ask(&format!("{label} [1]"))?;
        if s.is_empty() {
            return Ok(0);
        }
        if let Ok(n) = s.parse::<usize>()
            && (1..=options.len()).contains(&n)
        {
            return Ok(n - 1);
        }
    }
}
fn masked(id: &str) -> String {
    let s = id.split('@').next().unwrap_or("");
    format!("ending in {}", &s[s.len().saturating_sub(4)..])
}
fn whatsapp(s: &str) -> Option<String> {
    static WHATSAPP_JID: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"^([1-9][0-9]{7,14})(?::[0-9]+)?@s\.whatsapp\.net$").unwrap()
    });
    if s.starts_with('+') && target("whatsapp", s) {
        return Some(s.into());
    }
    let caps = WHATSAPP_JID.captures(s)?;
    Some(format!("+{}", &caps[1]))
}
fn self_id(a: &Account) -> Option<String> {
    if a.channel == "whatsapp" {
        let me = query(
            &a.profile,
            &[
                "directory",
                "self",
                "--channel",
                "whatsapp",
                "--account",
                &a.id,
            ],
        );
        if me.get("accountId").is_some_and(|v| v != a.id.as_str())
            || me.get("channel").is_some_and(|v| v != "whatsapp")
        {
            return None;
        }
        return whatsapp(strval(&me["id"]));
    }
    if a.id != "default" {
        return None;
    }
    owner(&a.profile)
}
pub(super) fn owner(profile: &str) -> Option<String> {
    if !valid_profile(profile) {
        return None;
    }
    let cfg = read_json(directory(profile).join("openclaw.json")).ok()?;
    configured_owner(&cfg)
}
pub(super) fn configured_owner(cfg: &Value) -> Option<String> {
    fn singleton(v: &Value) -> Option<String> {
        let [entry] = rows(v) else {
            return None;
        };
        let entry = entry
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| entry.to_string());
        let id = entry.strip_prefix("telegram:").unwrap_or(&entry);
        (target("telegram", id) && !id.starts_with(['-', '0'])).then(|| id.into())
    }

    let owner = singleton(&cfg["commands"]["ownerAllowFrom"])?;
    let tg = &cfg["channels"]["telegram"];
    let account = &tg["accounts"]["default"];
    if tg["enabled"] == false
        || account["enabled"] == false
        || tg["dmPolicy"] != "allowlist"
        || account.get("dmPolicy").is_some_and(|v| v != "allowlist")
    {
        return None;
    }
    let effective = tg["accounts"]["default"]
        .get("allowFrom")
        .unwrap_or(&tg["allowFrom"]);
    (singleton(&tg["allowFrom"])? == owner && singleton(effective)? == owner).then_some(owner)
}
fn recipient(a: &Account) -> Result<Option<String>> {
    if a.channel == "telegram" {
        return Ok(Some(self_id(a).context("Telegram requires a single allowlisted owner. Use edgeforager alerts pair for a dedicated bot.")?));
    }
    let mut options = vec![
        "Cancel".into(),
        "Enter target manually".into(),
        "Contacts".into(),
        "Groups".into(),
    ];
    let own = self_id(a);
    if let Some(id) = &own {
        options.push(format!("My chat ({})", masked(id)));
    }
    let choice = choose("Where should alerts go?", &options)?;
    match choice {
        0 => Ok(None),
        4 => Ok(own),
        1 => {
            let id = ask("Number with +country code or group JID")?;
            ensure!(target(&a.channel, &id), "Invalid target");
            Ok(Some(id))
        }
        _ => {
            let kind = if choice == 2 { "peers" } else { "groups" };
            let v = query(
                &a.profile,
                &[
                    "directory",
                    kind,
                    "list",
                    "--channel",
                    &a.channel,
                    "--account",
                    &a.id,
                    "--limit",
                    "25",
                ],
            );
            let mut ids = vec![];
            let mut labels = vec!["Cancel".into()];
            for item in rows(&v).iter().take(25) {
                let mut id = item["id"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| item["id"].to_string());
                if a.channel == "whatsapp" && choice == 2 {
                    id = whatsapp(&id).unwrap_or_default();
                }
                if target(&a.channel, &id) {
                    let label: String = strval(&item["name"])
                        .chars()
                        .filter(|c| c.is_alphabetic() || *c == ' ')
                        .take(32)
                        .collect();
                    labels.push(format!("{label} ({})", masked(&id)));
                    ids.push(id);
                }
            }
            Ok(choose("Choose chat", &labels)?
                .checked_sub(1)
                .map(|i| ids[i].clone()))
        }
    }
}
pub fn configure_alerts(existing: &Value) -> Result<Value> {
    let old = if existing.is_null() {
        notifications(existing)?
    } else {
        existing.clone()
    };
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Ok(old);
    }
    let mut profiles = vec![String::new()];
    if let Some(home) = std::env::var_os("HOME") {
        for item in fs::read_dir(home)?.flatten() {
            let path = item.path();
            let cfg = path.join("openclaw.json");
            if let Some(name) = item
                .file_name()
                .to_str()
                .and_then(|s| s.strip_prefix(".openclaw-"))
                && !name.is_empty()
                && valid_profile(name)
                && !path.is_symlink()
                && cfg.is_file()
                && !cfg.is_symlink()
            {
                if let Ok(config) = read_json(&cfg)
                    && config.is_object()
                    && !["channels", "plugins", "$include"]
                        .iter()
                        .any(|k| config.get(k).is_some())
                {
                    continue;
                }
                profiles.push(name.into());
            }
        }
    }
    use rayon::prelude::*;
    let pool = rayon::ThreadPoolBuilder::new().num_threads(3).build()?;
    let accounts: Vec<_> = pool.install(|| {
        profiles
            .par_iter()
            .flat_map_iter(|p| inventory(p))
            .collect()
    });
    let mut menu = vec![
        "Keep current settings".into(),
        "Local only".into(),
        "Link a channel in OpenClaw".into(),
    ];
    menu.extend(accounts.iter().map(Account::label));
    let acct = match choose("Choose notifications", &menu)? {
        0 => return Ok(old),
        1 => return notifications(&Value::Null),
        2 => {
            let ch = if yes("Link WhatsApp? Choose no for Telegram.")? {
                "whatsapp"
            } else {
                "telegram"
            };
            let profile = if yes("Use main OpenClaw profile?")? {
                ""
            } else {
                ALERT_PROFILE
            };
            if !cmd(profile)?
                .args(["channels", "add", "--channel", ch])
                .status()?
                .success()
            {
                return Ok(old);
            }
            let options: Vec<_> = inventory(profile)
                .into_iter()
                .filter(|a| a.channel == ch)
                .collect();
            ensure!(
                !options.is_empty(),
                "OpenClaw reported no configured accounts"
            );
            options[choose(
                "Choose linked account",
                &options.iter().map(Account::label).collect::<Vec<_>>(),
            )?]
            .clone()
        }
        n => accounts[n - 3].clone(),
    };
    if !acct.ready && !acct.start()? {
        if acct.channel == "whatsapp" && yes("Open WhatsApp QR login?")? {
            cmd(&acct.profile)?
                .args([
                    "channels",
                    "login",
                    "--channel",
                    "whatsapp",
                    "--account",
                    &acct.id,
                ])
                .status()?;
        }
        ensure!(
            acct.connected(),
            "Connection unverified. Settings unchanged."
        );
    }
    let Some(id) = recipient(&acct)? else {
        return Ok(old);
    };
    if !yes(&format!(
        "Allow alerts to {} chat {}?",
        acct.channel,
        masked(&id)
    ))? {
        return Ok(old);
    }
    let reminder = !yes("Include public market facts in alerts?")?;
    let mut n = old;
    n["mode"] = json!("openclaw-channel");
    n["channel"] = json!(acct.channel);
    n["account"] = json!(acct.id);
    n["target"] = json!(id);
    n["openclaw_profile"] = json!(acct.profile);
    n["scheduled_only"] = json!(reminder);
    n["pairing"] = Value::Null;
    if acct.channel != "telegram" && n["delivery"] == "daily" {
        n["delivery"] = json!("instant");
    }
    let n = notifications(&n)?;
    if yes("Send one setup test now?")? && acct.connected() {
        println!(
            "Test {}",
            alerts::send(
                &n,
                "EdgeForager · Setup test\nThis chat is ready for research alerts. No trade was placed."
            )
        );
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_number_and_masked_chat() {
        assert_eq!(
            whatsapp("12025550101:2@s.whatsapp.net").as_deref(),
            Some("+12025550101")
        );
        assert!(whatsapp("12025550101@lid").is_none());
        assert_eq!(masked("+12025550101"), "ending in 0101");
        assert_eq!(masked("12345678-12345@g.us"), "ending in 2345");
        assert!(cmd("edgeforager-analyst").is_err());
    }
}
