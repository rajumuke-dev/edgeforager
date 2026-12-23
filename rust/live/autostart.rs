//! Register the installed dashboard for this user's next desktop sign-in.
//! The working directory selects the same profile even without EDGEFORAGER_HOME.
use crate::home;
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(clap::ValueEnum, Clone, Copy)]
pub(super) enum Setting {
    On,
    Off,
    Status,
}

fn entry() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    let path = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|p| p.join(".config")))
        .context("Cannot find the user's configuration folder")?
        .join("autostart/edgeforager-live.desktop");
    #[cfg(target_os = "macos")]
    let path = env::home_dir()
        .context("Cannot find the home directory")?
        .join("Library/LaunchAgents/io.edgeforager.live.plist");
    #[cfg(windows)]
    let path = PathBuf::from(env::var_os("APPDATA").context("Cannot find AppData")?)
        .join(r"Microsoft\Windows\Start Menu\Programs\Startup\EdgeForager Live.lnk");
    ensure!(path.is_absolute(), "Expected an absolute startup folder");
    Ok(path)
}

pub(super) fn configure(setting: Setting) -> Result<&'static str> {
    let path = entry()?;
    ensure!(
        !path.is_symlink(),
        "Unexpected startup symlink at {}",
        path.display()
    );
    match setting {
        Setting::On => {
            let profile = std::path::absolute(home())?;
            super::dashboard::check_setup(&profile)?;
            fs::create_dir_all(path.parent().unwrap())?;
            register(&path, &env::current_exe()?, &profile)?;
            ensure!(path.is_file(), "Startup item was not created.");
        }
        Setting::Off if path.try_exists()? => fs::remove_file(&path)?,
        _ => {}
    }
    Ok(if path.try_exists()? { "on" } else { "off" })
}

pub(super) fn prompt() -> Result<&'static str> {
    let current = configure(Setting::Status)?;
    let hint = if current == "on" { "Y/n" } else { "y/N" };
    loop {
        let reply = super::ask(&format!(
            "Start EdgeForager in the background when you sign in after a restart? [{hint}]"
        ))?;
        match reply.to_ascii_lowercase().as_str() {
            "" => return Ok(current),
            "y" | "yes" => return configure(Setting::On),
            "n" | "no" => return configure(Setting::Off),
            _ => eprintln!("Enter y or n, or press Return to keep the current setting."),
        }
    }
}

#[cfg(unix)]
fn register(path: &Path, exe: &Path, profile: &Path) -> Result<()> {
    use std::io::Write;
    let exe = exe.to_str().context("Expected a UTF-8 program path")?;
    let profile = profile.to_str().context("Expected a UTF-8 profile path")?;
    ensure!(
        !exe.chars().chain(profile.chars()).any(char::is_control),
        "Invalid startup path"
    );
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    #[cfg(target_os = "linux")]
    {
        // Exec has two escaping passes (desktop string and quoted argument).
        let exe = exe
            .replace('\\', r"\\")
            .replace('"', r#"\""#)
            .replace('$', r"\$")
            .replace('`', r"\`")
            .replace('%', "%%")
            .replace('\\', r"\\");
        writeln!(
            file,
            "[Desktop Entry]\nType=Application\nName=EdgeForager\nTerminal=false\nPath={}\nExec=\"{}\" live serve",
            profile.replace('\\', "\\\\"),
            exe
        )?;
    }
    #[cfg(target_os = "macos")]
    {
        let xml = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        writeln!(
            file,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>io.edgeforager.live</string>
<key>ProgramArguments</key><array><string>{}</string><string>live</string><string>serve</string></array>
<key>WorkingDirectory</key><string>{}</string>
<key>RunAtLoad</key><true/>
</dict></plist>"#,
            xml(exe),
            xml(profile)
        )?;
    }
    file.persist(path)?;
    Ok(())
}

#[cfg(windows)]
fn register(path: &Path, exe: &Path, profile: &Path) -> Result<()> {
    // Give the shortcut literal paths, never interpolate them into a shell command.
    let powershell = PathBuf::from(env::var_os("SystemRoot").context("Cannot find Windows")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let status = std::process::Command::new(powershell)
        .env("EF_LINK", path)
        .env("EF_PROGRAM", exe)
        .env("EF_PROFILE", profile)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            r#"
            $ErrorActionPreference = 'Stop'
            $link = (New-Object -ComObject WScript.Shell).CreateShortcut($env:EF_LINK)
            $link.TargetPath = $env:EF_PROGRAM
            $link.Arguments = 'live serve'
            $link.WorkingDirectory = $env:EF_PROFILE
            $link.WindowStyle = 7
            $link.Save()
        "#,
        ])
        .status()?;
    ensure!(
        status.success(),
        "Could not create the Windows startup shortcut."
    );
    Ok(())
}
