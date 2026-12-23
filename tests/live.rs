//! Exercise the native first run without credentials, feeds or inference.
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn setup_discovers_openclaw_and_can_be_cancelled() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    fs::write(
        path.join("routes.json"),
        r#"{"models":[{"key":"demo/example","input":"text","local":false,"available":true}]}"#,
    )?;
    fs::write(
        path.join("fallbacks.json"),
        r#"{"fallbacks":["other/model"]}"#,
    )?;
    #[cfg(windows)]
    fs::write(
        path.join("openclaw.cmd"),
        "@echo off\r\nif \"%~1 %~2 %~3\"==\"models list --json\" type routes.json\r\nif \"%~1 %~2 %~3\"==\"models fallbacks list\" type fallbacks.json\r\n",
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let stub = path.join("openclaw");
        fs::write(
            &stub,
            "#!/bin/sh\ncase \"$*\" in\n'models list --json') /bin/cat routes.json ;;\n'models fallbacks list --json') /bin/cat fallbacks.json ;;\nesac\n",
        )?;
        fs::set_permissions(stub, fs::Permissions::from_mode(0o700))?;
    }
    let live = || {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_edgeforager"));
        cli.current_dir(path)
            .env("PATH", path)
            .env("EDGEFORAGER_HOME", path)
            .arg("live");
        cli
    };
    let check = live().arg("--check").output()?;
    assert!(check.status.success(), "{check:?}");
    assert!(String::from_utf8_lossy(&check.stderr).contains("demo/example (hosted)"));
    let mut setup = live()
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    setup.stdin.take().unwrap().write_all(b"1\nNVDA\nn\n")?;
    let result = setup.wait_with_output()?;
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Cancelled"));
    let blocked = live()
        .args(["--model", "demo/example", "--allow-hosted"])
        .output()?;
    assert!(!blocked.status.success());
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("fallback models"),
        "{blocked:?}"
    );
    assert!(!path.join("live.json").exists());
    assert!(!path.join("profile.json").exists());
    assert!(!live().arg("--allow-hosted").output()?.status.success());
    Ok(())
}
