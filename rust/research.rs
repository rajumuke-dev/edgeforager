//! Deterministic market calculations and research on public historical evidence.
//! Agent output can propose a bounded rule. It cannot supply prices or orders.
#[cfg(target_os = "linux")]
pub(crate) mod history;
#[cfg(target_os = "linux")]
mod knowledge;
mod market;
mod panel;
#[cfg(target_os = "linux")]
mod register;
mod replay;
#[cfg(target_os = "linux")]
mod study;
#[cfg(target_os = "linux")]
pub(crate) mod validation;

#[cfg(target_os = "linux")]
pub use market::{alpha, fit, snapshot};
pub use panel::{ScorePanel, score_panel};
pub use replay::{BacktestArgs, backtest};
#[cfg(target_os = "linux")]
pub use study::{ResearchArgs, SwarmArgs, research, swarm};

#[cfg(target_os = "linux")]
pub(crate) use market::Quote;
pub(crate) use market::relative_move;
