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
    // Launch the packaged installer in a disposable user account.
    let exe = format!("edgeforager{}", std::env::consts::EXE_SUFFIX);
    fs::copy(env!("CARGO_BIN_EXE_edgeforager"), path.join(&exe))?;
    #[cfg(windows)]
    let (installer, dest) = ("Install.cmd", "Programs/EdgeForager");
    #[cfg(unix)]
    let (installer, dest) = ("Install.command", ".local/share/edgeforager-live");
    fs::copy(installer, path.join(installer))?;
    let search = std::env::join_paths(std::iter::once(path.to_owned()).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
    ))?;
    let mut setup = Command::new(path.join(installer))
        .current_dir(path)
        .env("HOME", path)
        .env("LOCALAPPDATA", path)
        .env("EDGEFORAGER_HOME", path)
        .env("PATH", search)
        .stdout(Stdio::piped())
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    setup.stdin.take().unwrap().write_all(b"1\nNVDA\nn\n")?;
    let result = setup.wait_with_output()?;
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("Cancelled"),
        "{result:?}"
    );
    assert!(path.join(dest).join(exe).is_file());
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
