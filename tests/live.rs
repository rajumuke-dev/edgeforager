//! Exercise the native package and dashboard without credentials or a public feed.
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    sync::Mutex,
    time::Duration,
};

// Serialize tests in this binary so concurrent `Command` forks on Linux cannot
// inherit an open write fd from `fs::copy`/`fs::write` and trigger `ETXTBSY`.
static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn install_and_setup_are_separate() -> anyhow::Result<()> {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let exe = format!("edgeforager{}", std::env::consts::EXE_SUFFIX);
    #[cfg(windows)]
    let (installer, setup, dest) = ("Install.cmd", "Setup.cmd", "Programs/EdgeForager");
    #[cfg(unix)]
    let (installer, setup, dest) = ("install.sh", "setup.sh", ".local/share/edgeforager-live");
    fs::copy(installer, path.join(installer))?;
    fs::copy(setup, path.join(setup))?;
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_edgeforager"));
    let search = std::env::join_paths(
        [path.to_owned(), binary.parent().unwrap().to_owned()]
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )?;
    let launch = |file: &str| {
        let mut cmd = Command::new(path.join(file));
        cmd.current_dir(path)
            .env("HOME", path)
            .env("CI", "1")
            .env("LOCALAPPDATA", path)
            .env("EDGEFORAGER_HOME", path)
            .env("PATH", &search);
        cmd
    };
    assert!(!launch(setup).output()?.status.success());
    // An incomplete package must not pick up another copy from PATH.
    assert!(!launch(installer).output()?.status.success());
    assert!(!path.join(dest).join(&exe).exists());
    fs::copy(binary, path.join(&exe))?;
    let installed = launch(installer).output()?;
    assert!(installed.status.success(), "{installed:?}");
    assert!(!String::from_utf8_lossy(&installed.stderr).contains("OpenClaw"));
    assert!(!path.join("live-session.json").exists());
    assert!(!path.join("live.json").exists());
    let program = path.join(dest).join(exe);
    let live = || {
        let mut cli = Command::new(&program);
        cli.current_dir(path)
            .env("PATH", path)
            .env("EDGEFORAGER_HOME", path)
            .arg("live");
        cli
    };
    let missing = live().arg("--setup").output()?;
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("docs.openclaw.ai/install"));

    fs::write(
        path.join("routes.json"),
        r#"{"models":[
        {"key":"loop/test","input":"text","local":true,"available":true},
        {"key":"demo/example","input":"text","local":false,"available":true,"tags":["default"]}
    ]}"#,
    )?;
    fs::write(
        path.join("fallbacks.json"),
        r#"{"fallbacks":["other/model"]}"#,
    )?;
    #[cfg(windows)]
    fs::write(
        path.join("openclaw.cmd"),
        r#"@echo off
if "%~1 %~2 %~3"=="models list --json" type routes.json
if "%~1 %~2 %~3"=="models fallbacks list" type fallbacks.json
if "%~1 %~2 %~3"=="configure --section model" echo wizard>configured
"#,
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let stub = path.join("openclaw");
        fs::write(
            &stub,
            r#"#!/bin/sh
case "$*" in
'models list --json') /bin/cat routes.json ;;
'models fallbacks list --json') /bin/cat fallbacks.json ;;
'configure --section model') echo wizard >configured ;;
esac
"#,
        )?;
        fs::set_permissions(stub, fs::Permissions::from_mode(0o700))?;
    }
    let check = live().arg("--check").output()?;
    assert!(check.status.success(), "{check:?}");
    let check_err = String::from_utf8_lossy(&check.stderr);
    assert!(check_err.contains("System"), "{check_err}");
    assert!(check_err.contains("Hardware"), "{check_err}");
    assert!(check_err.contains("Recommended"), "{check_err}");
    assert!(check_err.contains("demo/example (hosted)"), "{check_err}");
    for (input, expected, configured) in [
        ("1\nNVDA\nn\n", "question to demo/example", false),
        ("2\nloop/test\nNVDA\nn\n", "question to loop/test", false),
        ("3\n1\nNVDA\nn\n", "question to loop/test", true),
        ("4\n1\nNVDA\nn\n", "question to demo/example", true),
        // Invalid input re-prompts gracefully instead of aborting the wizard.
        ("9\n1\nNVDA\nn\n", "question to demo/example", false),
    ] {
        let mut child = launch(setup)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        child.stdin.take().unwrap().write_all(input.as_bytes())?;
        let result = child.wait_with_output()?;
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && err.contains("Cancelled") && err.contains(expected),
            "{result:?}"
        );
        assert_eq!(path.join("configured").exists(), configured);
        if configured {
            fs::remove_file(path.join("configured"))?;
        }
    }
    // `live setup` subcommand works identically to `live --setup` and accepts `q` to cancel.
    let mut subcmd = live()
        .arg("setup")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    subcmd.stdin.take().unwrap().write_all(b"q\n")?;
    let cancelled = subcmd.wait_with_output()?;
    assert!(!cancelled.status.success());
    assert!(
        String::from_utf8_lossy(&cancelled.stderr).contains("Setup cancelled"),
        "{cancelled:?}"
    );
    // Empty OpenClaw catalog shows a clean 1/2 wizard menu instead of starting at 3.
    fs::write(path.join("routes.json"), r#"{"models":[]}"#)?;
    let mut empty = live()
        .arg("--setup")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    empty.stdin.take().unwrap().write_all(b"q\n")?;
    let empty_out = empty.wait_with_output()?;
    let empty_err = String::from_utf8_lossy(&empty_out.stderr);
    assert!(
        empty_err.contains("1. Install or connect a local model server")
            && empty_err.contains("2. Choose a hosted model provider"),
        "{empty_err}"
    );
    // Restore routes.json for the fallback test below.
    fs::write(
        path.join("routes.json"),
        r#"{"models":[
        {"key":"loop/test","input":"text","local":true,"available":true},
        {"key":"demo/example","input":"text","local":false,"available":true,"tags":["default"]}
    ]}"#,
    )?;
    let blocked = live()
        .args(["--model", "demo/example", "--allow-hosted"])
        .output()?;
    assert!(!blocked.status.success());
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("fallback models"),
        "{blocked:?}"
    );
    assert!(!path.join("live.json").exists());
    assert!(!path.join("live-session.json").exists());
    assert!(!path.join("profile.json").exists());
    assert!(!live().arg("--allow-hosted").output()?.status.success());
    Ok(())
}

#[test]
fn dashboard_survives_cli_exit_and_serves_only_its_private_link() -> anyhow::Result<()> {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let live = |action: &str| {
        Command::new(env!("CARGO_BIN_EXE_edgeforager"))
            .env("EDGEFORAGER_HOME", dir.path())
            .args(["live", action])
            .output()
    };
    assert!(!live("start")?.status.success());
    let report = dir.path().join("live.json");
    let original = r#"{"model":"loop/test","symbol":"NVDA","analysis":"<script>bad</script>","quote":{"symbol":"NVDA","price":42,"previous_close":41.58,"change_pct":1}}"#;
    fs::write(&report, r#"{"analysis":"incomplete"}"#)?;
    assert!(!live("start")?.status.success());
    fs::write(&report, original)?;
    let start = live("start")?;
    assert!(start.status.success(), "{start:?}");
    assert_eq!(start.stdout, live("status")?.stdout);
    assert_eq!(start.stdout, live("start")?.stdout);
    let url = url::Url::parse(std::str::from_utf8(&start.stdout)?.trim())?;
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let host = format!("127.0.0.1:{}", url.port().unwrap());
    let fetch = |method: &str, path: &str, hostname: &str| -> anyhow::Result<String> {
        let mut socket = TcpStream::connect(&host)?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        write!(
            socket,
            "{method} {path} HTTP/1.0\r\nHost: {hostname}\r\nConnection: close\r\n\r\n"
        )?;
        let mut body = String::new();
        socket.read_to_string(&mut body)?;
        Ok(body)
    };
    let page = fetch("GET", url.path(), &host)?;
    assert!(page.contains("NVDA") && page.contains("loop/test"));
    assert!(page.contains("&lt;script&gt;") && !page.contains("<script>"));
    assert!(fetch("GET", "/", &host)?.contains("404"));
    assert!(fetch("GET", url.path(), "example.org")?.contains("404"));
    assert!(fetch("POST", url.path(), &host)?.contains("404"));
    // An unreadable report must not kill the listener or render invalid fields.
    for invalid in ["{".to_owned(), original.replace("42", r#""<script>""#)] {
        fs::write(&report, invalid)?;
        let error = fetch("GET", url.path(), &host)?;
        assert!(error.starts_with("HTTP/1.0 503") || error.starts_with("HTTP/1.1 503"));
        assert!(!error.contains("<script>"));
    }
    fs::write(&report, original)?;
    assert!(fetch("GET", url.path(), &host)?.contains("NVDA"));
    assert_eq!(live("status")?.stdout, start.stdout);
    assert!(live("stop")?.status.success());
    assert!(!live("status")?.status.success());
    assert!(TcpStream::connect(&host).is_err());

    // A bookmark must survive an immediate restart and a reconfigured report.
    assert_eq!(live("start")?.stdout, start.stdout);
    fs::write(
        &report,
        r#"{"model":"loop/test","symbol":"AAPL","analysis":"New answer","quote":{"symbol":"AAPL","price":57,"previous_close":55.88,"change_pct":2}}"#,
    )?;
    assert!(fetch("GET", url.path(), &host)?.contains("AAPL"));
    assert!(live("stop")?.status.success());

    // Simulate the sign-in launcher with a saved session from before the
    // clean shutdown flag existed. No prior process or OpenClaw is needed.
    let file = dir.path().join("live-session.json");
    let mut prior: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
    prior.as_object_mut().unwrap().remove("stopped");
    fs::write(&file, serde_json::to_vec(&prior)?)?;
    let mut login = Command::new(env!("CARGO_BIN_EXE_edgeforager"))
        .args(["live", "serve"])
        .current_dir(dir.path())
        .spawn()?;
    for _ in 0..80 {
        if live("status")?.status.success() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(live("status")?.stdout, start.stdout);
    assert!(fetch("GET", url.path(), &host)?.contains("loop/test"));
    assert!(live("stop")?.status.success());
    assert!(login.wait()?.success());

    // Fail closed if another app owns the port, then reuse the same link.
    let busy = TcpListener::bind(&host)?;
    let blocked = live("start")?;
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("saved port"));
    assert!(blocked.stdout.is_empty());
    drop(busy);
    assert_eq!(live("start")?.stdout, start.stdout);
    assert!(live("stop")?.status.success());
    Ok(())
}

#[test]
fn startup_is_opt_in_and_reversible_for_this_user() -> anyhow::Result<()> {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let profile = root.join("Saved & private");
    fs::create_dir(&profile)?;
    #[cfg(target_os = "linux")]
    let item = root.join("autostart/edgeforager-live.desktop");
    #[cfg(target_os = "macos")]
    let item = root.join("Library/LaunchAgents/io.edgeforager.live.plist");
    #[cfg(windows)]
    let item = root.join(r"Microsoft\Windows\Start Menu\Programs\Startup\EdgeForager Live.lnk");
    let program = env!("CARGO_BIN_EXE_edgeforager");
    let startup = |setting: &str| {
        Command::new(program)
            .env("HOME", root)
            .env("APPDATA", root)
            .env("XDG_CONFIG_HOME", root)
            .env("EDGEFORAGER_HOME", &profile)
            .args(["live", "autostart", setting])
            .output()
    };
    assert!(!startup("on")?.status.success());
    assert!(!item.exists());
    let saved = profile.join("live.json");
    let report = r#"{"model":"loop/test","symbol":"NVDA","analysis":"example","quote":{"symbol":"NVDA","price":42,"previous_close":41.58,"change_pct":1}}"#;
    fs::write(&saved, report)?;
    for setting in ["status", "on", "on", "status", "off", "off", "status"] {
        let before = item.exists();
        let result = startup(setting)?;
        assert!(result.status.success(), "{result:?}");
        let enabled = setting == "on" || setting == "status" && before;
        assert_eq!(item.is_file(), enabled);
        assert!(
            String::from_utf8_lossy(&result.stdout)
                .trim()
                .ends_with(if enabled { "on" } else { "off" })
        );
        if !enabled || before {
            continue;
        }

        #[cfg(target_os = "linux")]
        {
            let desktop = fs::read_to_string(&item)?;
            assert!(desktop.contains(&format!("Path={}\n", profile.display())));
            assert!(desktop.contains(&format!("Exec=\"{program}\" live serve\n")));
        }
        #[cfg(target_os = "macos")]
        {
            assert!(
                Command::new("plutil")
                    .arg("-lint")
                    .arg(&item)
                    .status()?
                    .success()
            );
            let plist = fs::read_to_string(&item)?;
            let doc = roxmltree::Document::parse(&plist)?;
            let values: Vec<_> = doc
                .descendants()
                .filter(|n| n.has_tag_name("string"))
                .filter_map(|n| n.text())
                .collect();
            assert_eq!(
                values,
                [
                    "io.edgeforager.live",
                    program,
                    "live",
                    "serve",
                    profile.to_str().unwrap()
                ]
            );
            assert!(plist.contains("<key>RunAtLoad</key><true/>"));
        }
        #[cfg(windows)]
        assert!(Command::new("powershell.exe")
            .env("EF_LINK",&item).env("EF_PROFILE",&profile).env("EF_PROGRAM",program)
            .args(["-NoProfile","-NonInteractive","-Command",r#"
                $link = (New-Object -ComObject WScript.Shell).CreateShortcut($env:EF_LINK)
                if ($link.TargetPath -ne $env:EF_PROGRAM -or $link.WorkingDirectory -ne $env:EF_PROFILE -or $link.Arguments -ne 'live serve') { exit 1 }
            "#]).status()?.success());
    }
    assert_eq!(fs::read_to_string(saved)?, report);
    assert!(!profile.join("live-session.json").exists());
    Ok(())
}
