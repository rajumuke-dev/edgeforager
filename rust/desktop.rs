//! Offline research runs here. Live commands explicitly address a Linux host.
use crate::{evidence, plan::Settings, remote, research};
use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use std::io::{self, Read};

#[derive(Parser)]
#[command(
    name = "edgeforager",
    version,
    about = "Offline market research and remote access to EdgeForager on Linux"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Replay historical quotes locally
    Backtest(research::BacktestArgs),
    /// Score a local signal and target panel
    ScorePanel(research::ScorePanel),
    /// Plan public inputs privately using local rules. Reads stdin by default
    Evidence {
        #[arg(long)]
        question: Option<String>,
    },
    /// Open a private dashboard tunnel to a Linux host
    Connect(remote::Connect),
    /// Run an EdgeForager command on a Linux host over SSH
    Remote(remote::Remote),
}

#[cfg(not(target_os = "linux"))]
pub fn run() -> Result<()> {
    execute(Cli::parse().command)
}

fn execute(command: Cmd) -> Result<()> {
    match command {
        Cmd::Backtest(args) => research::backtest(args),
        Cmd::ScorePanel(args) => research::score_panel(args),
        Cmd::Evidence { question } => {
            let q = match question {
                Some(s) => s,
                None => io::read_to_string(io::stdin().take(4097))?,
            };
            ensure!(
                !q.trim().is_empty() && q.len() <= 4096,
                "Supply a question of 1 to 4096 bytes"
            );
            println!(
                "{:#}",
                evidence::suggest(q.trim(), &Settings::defaults()?, &serde_json::Value::Null)?
            );
            Ok(())
        }
        Cmd::Connect(c) => c.run(),
        Cmd::Remote(c) => c.run(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn desktop_commands_are_explicit() -> Result<()> {
        Cli::command().debug_assert();
        for cmd in ["watch", "setup", "run", "dashboard"] {
            assert!(Cli::try_parse_from(["edgeforager", cmd]).is_err());
        }
        execute(
            Cli::try_parse_from([
                "edgeforager",
                "evidence",
                "--question",
                "Compare NVDA with QQQ",
            ])?
            .command,
        )
    }
}
