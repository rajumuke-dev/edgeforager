//! Use the user's OpenSSH configuration. No keys or remote settings are copied.
use anyhow::{Context, Result, ensure};
use clap::Args;
use std::{num::NonZeroU16, process::Command};

#[derive(Args)]
pub struct Connect {
    /// SSH alias or user@host
    host: String,
    /// Local loopback port
    #[arg(long, default_value = "18895")]
    port: NonZeroU16,
    /// Dashboard port on the Linux host
    #[arg(long, default_value = "18895")]
    remote_port: NonZeroU16,
    /// Forward a running dashboard instead of launching one
    #[arg(long)]
    existing: bool,
}

#[derive(Args)]
pub struct Remote {
    /// SSH alias or user@host
    host: String,
    /// EdgeForager subcommand and arguments. File paths refer to the Linux host.
    #[arg(required = true, trailing_var_arg = true, num_args = 1..)]
    command: Vec<String>,
}

fn ssh(host: &str) -> Result<Command> {
    ensure!(
        host.split('@').count() <= 2
            && host.split('@').all(|part| {
                !part.is_empty()
                    && !part.starts_with('-')
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            }),
        "Use an SSH alias or user@host. Set connection options in your SSH config."
    );
    let mut cmd = Command::new("ssh");
    cmd.args(["-a", "-x", "-o", "ExitOnForwardFailure=yes"]);
    Ok(cmd)
}

fn wait(mut cmd: Command) -> Result<()> {
    let status = cmd
        .status()
        .context("Cannot launch ssh. Install the OpenSSH client and check PATH.")?;
    ensure!(
        status.success(),
        "SSH or the remote command failed ({status})"
    );
    Ok(())
}

impl Connect {
    fn command(&self) -> Result<Command> {
        let mut cmd = ssh(&self.host)?;
        cmd.arg("-L").arg(format!(
            "127.0.0.1:{}:127.0.0.1:{}",
            self.port, self.remote_port
        ));
        if self.existing {
            cmd.args(["-N", "--", &self.host]);
        } else {
            // A remote terminal lets Ctrl+C stop just this dashboard.
            cmd.args(["-t", "--", &self.host]).arg(format!(
                r#"exec "$HOME/.local/bin/edgeforager" dashboard --port {}"#,
                self.remote_port
            ));
        }
        Ok(cmd)
    }

    pub fn run(&self) -> Result<()> {
        let cmd = self.command()?;
        eprintln!(
            "After SSH connects, open http://127.0.0.1:{}/ and keep this terminal open.",
            self.port
        );
        wait(cmd)
    }
}

impl Remote {
    fn command(&self) -> Result<Command> {
        let mut cmd = ssh(&self.host)?;
        // SSH passes one string to the remote login shell. Quote every argument
        // separately for that POSIX shell, including empty strings and apostrophes.
        let mut line = String::from(r#"exec "$HOME/.local/bin/edgeforager""#);
        for arg in &self.command {
            line.push_str(" '");
            line.push_str(&arg.replace('\'', "'\\''"));
            line.push('\'');
        }
        cmd.args(["-T", "--", &self.host]).arg(line);
        Ok(cmd)
    }

    pub fn run(&self) -> Result<()> {
        wait(self.command()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_loopback_tunnels() -> Result<()> {
        for invalid in ["", "-F", "user@-f", "x y", "user@@host", "a/b", "x;echo"] {
            assert!(ssh(invalid).is_err());
        }
        let mut link = Connect {
            host: "user@my-host".into(),
            port: NonZeroU16::new(18900).unwrap(),
            remote_port: NonZeroU16::new(18895).unwrap(),
            existing: true,
        };
        let cmd = link.command()?;
        let args = cmd.get_args().collect::<Vec<_>>();
        assert!(args.iter().any(|s| *s == "127.0.0.1:18900:127.0.0.1:18895"));
        assert!(args.iter().any(|s| *s == "-N"));
        assert_eq!(args.last().unwrap().to_str(), Some("user@my-host"));
        link.existing = false;
        let cmd = link.command()?;
        assert_eq!(
            cmd.get_args().last().unwrap(),
            r#"exec "$HOME/.local/bin/edgeforager" dashboard --port 18895"#
        );
        Ok(())
    }

    #[test]
    fn remote_keeps_argument_boundaries() -> Result<()> {
        let command = Remote {
            host: "spark".into(),
            command: vec![
                "evidence".into(),
                "--question".into(),
                "What's $5 & (x)?".into(),
                String::new(),
            ],
        }
        .command()?;
        assert_eq!(
            command.get_args().last().unwrap(),
            r#"exec "$HOME/.local/bin/edgeforager" 'evidence' '--question' 'What'\''s $5 & (x)?' ''"#
        );
        Ok(())
    }
}
