//! Learning for the `cai` family.
//!
//! `cail` takes the figures of the `cai` run and event journals from `caiu` and
//! owns the lesson journal. From what a landed piece costs per kind, tier and
//! offer it suggests the cheapest proven offer for a kind, names a cheaper proven
//! offer to retry a failed one on (the escalation signal), and keeps lessons per
//! kind, tier and offer.

pub mod cli;
pub mod lessons;
pub mod report;
pub mod suggest;
