//! Deterministic market calculations and research on public historical evidence.
//! Agent output can propose a bounded rule. It cannot supply prices or orders.
pub(crate) mod history;
mod knowledge;
mod market;
mod panel;
mod register;
mod replay;
mod study;
pub(crate) mod validation;

pub use market::{alpha, fit, snapshot};
pub use panel::{ScorePanel, score_panel};
pub use replay::{BacktestArgs, backtest};
pub use study::{ResearchArgs, SwarmArgs, research, swarm};

pub(crate) use market::{Quote, relative_move};
