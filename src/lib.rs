//! Learning for the `cai` family.
//!
//! `cail` reads `cai` run and verdict journals (it never writes them) and owns
//! the lesson journal. It turns quality-gate feedback into cost per accepted
//! result per kind, tier, and offer, and suggests lessons from repeated gate
//! failures.

pub mod cli;
pub mod lessons;
pub mod report;
pub mod suggest;
