//! Learning for the `cai` family.
//!
//! `cail` reads `cai` run and verdict journals (it never writes them) and owns
//! the lesson journal. It turns quality-gate feedback into cost per accepted
//! result per kind, tier, and offer, suggests the cheapest proven offer for a
//! kind, names a cheaper proven offer to retry a failed one on (the escalation
//! signal), and keeps a lesson journal per kind, tier, and offer.

pub mod cli;
pub mod lessons;
pub mod report;
pub mod suggest;
