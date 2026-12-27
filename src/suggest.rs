//! Deterministic suggestion of the cheapest proven offer for a kind (and
//! optional tier), from the landed-piece figures of [`SummaryRow`].
//!
//! An offer is proven only when it has a cost per landed piece and at least
//! `min_landed` landed pieces that figure is computed over. There is no randomness and no wall
//! clock: the same rows always give the same suggestion.

use std::cmp::Ordering;

use anyhow::Result;
use caiu::report::SummaryRow;
use serde_json::{Value, json};

/// The cheapest proven offer for one kind (and tier).
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub kind: String,
    pub tier: String,
    pub offer: String,
    pub cost_per_landed: f64,
    /// The landed pieces with a fully reported cost that the figure rests on.
    pub landed_pieces: usize,
    /// Pieces left out of the figure because their cost is unknown: above zero
    /// the figure is incomplete.
    pub cost_unknown_pieces: usize,
    /// Percent passing on attempt 1; `None` when the offer has no first attempt.
    pub first_pass_rate: Option<f64>,
}

/// The version of the answer [`answer`] writes.
pub const ANSWER_VERSION: u32 = 1;

/// What `learn suggest --json` prints (`schemas/learn-suggest.schema.json`):
/// an offer, or `not_enough_known` for the kind and tier asked about. What is
/// not known is left out, never null.
pub fn answer(
    kind: &str,
    tier: Option<&str>,
    min_landed: usize,
    suggestion: Option<&Suggestion>,
) -> Value {
    let mut answer = json!({
        "version": ANSWER_VERSION,
        "answer": "not_enough_known",
        "kind": kind,
        "min_landed": min_landed,
    });
    // An offer names the tier its figures are from, else the tier asked about.
    let tier = suggestion.map_or(tier.unwrap_or_default(), |s| &s.tier);
    if !tier.is_empty() {
        answer["tier"] = json!(tier);
    }
    if let Some(s) = suggestion {
        answer["answer"] = json!("offer");
        answer["offer"] = json!(s.offer);
        answer["landed_pieces"] = json!(s.landed_pieces);
        answer["cost_per_landed"] = json!(s.cost_per_landed);
        answer["cost_incomplete"] = json!(s.cost_unknown_pieces > 0);
        answer["cost_unknown_pieces"] = json!(s.cost_unknown_pieces);
        if let Some(rate) = s.first_pass_rate {
            answer["first_pass_rate"] = json!(rate);
        }
    }
    answer
}

/// What `learn escalate --json` prints (`schemas/learn-escalate.schema.json`):
/// [`answer`] with the failed offer as `from`, and whether the comparison rests
/// on an unknown cost of `from`, with the pieces left out of it.
pub fn escalation_answer(
    kind: &str,
    tier: Option<&str>,
    min_landed: usize,
    escalation: &Escalation,
) -> Value {
    let offer = match &escalation.found {
        Found::Offer(offer) => Some(offer),
        Found::NoneCheaper | Found::NotEnoughKnown => None,
    };
    let mut answer = answer(kind, tier, min_landed, offer);
    if escalation.found == Found::NoneCheaper {
        answer["answer"] = json!("none_cheaper");
    }
    answer["from"] = json!(escalation.from);
    answer["from_cost_unknown"] = json!(escalation.from_left_out.is_some());
    answer["from_cost_unknown_pieces"] = json!(escalation.from_left_out.unwrap_or(0));
    answer
}

/// The escalation signal: what is known about retrying a failed offer elsewhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Escalation {
    /// The failed offer.
    pub from: String,
    /// `None` where the cost of `from` is known in full. Else it is unknown,
    /// and this many of its pieces were left out for want of a cost.
    pub from_left_out: Option<usize>,
    pub found: Found,
}

/// The three answers of [`escalate`].
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    /// The offer to retry on.
    Offer(Suggestion),
    /// Every other proven offer is known in full, as `from` is, and none costs
    /// less.
    NoneCheaper,
    /// No offer can be named, and it is not known that none is cheaper.
    NotEnoughKnown,
}

/// The `suggest` ordering, shared by every choice: a complete cost figure before
/// an incomplete one (a missing cost makes an offer look cheaper than it is), then
/// lowest cost per landed piece, then fewest attempts, then the lexicographically
/// smallest offer.
fn compare_candidates(a: &SummaryRow, a_cost: f64, b: &SummaryRow, b_cost: f64) -> Ordering {
    a.cost_per_landed_when_started_here_incomplete
        .cmp(&b.cost_per_landed_when_started_here_incomplete)
        .then_with(|| a_cost.total_cmp(&b_cost))
        .then_with(|| a.attempts.cmp(&b.attempts))
        .then_with(|| a.offer.cmp(&b.offer))
}

/// The rows of `kind` (and `tier` when given) with a known cost per landed
/// piece, paired with that cost.
fn costed_rows<'a>(
    rows: &'a [SummaryRow],
    kind: &'a str,
    tier: Option<&'a str>,
) -> impl Iterator<Item = (&'a SummaryRow, f64)> {
    rows.iter()
        .filter(move |r| r.kind == kind)
        .filter(move |r| tier.is_none_or(|t| r.tier == t))
        .filter_map(|r| r.cost_per_landed_when_started_here.map(|cost| (r, cost)))
}

/// Pick the cheapest proven offer among `rows`.
///
/// Rows are filtered to `kind` (and `tier` when given), then to those with
/// `costed_landed_when_started_here >= min_landed` and a known `cost_per_landed`. The
/// winner has a complete cost figure if any row has one, and among those the lowest
/// `cost_per_landed`; ties go to the lowest `attempts`, then the
/// lexicographically smallest `offer`. `Ok(None)` when
/// nothing qualifies; callers print `not_enough_known` (`--json`, [`answer`]) or
/// `no proven offer yet for kind …` (human). The `Result` leaves room for
/// checks that can fail without changing this signature.
pub fn suggest(
    rows: &[SummaryRow],
    kind: &str,
    tier: Option<&str>,
    min_landed: usize,
) -> Result<Option<Suggestion>> {
    Ok(cheapest(proven(rows, kind, tier, min_landed)))
}

/// The rows of `kind` (and `tier` when given) that prove an offer, with its cost.
fn proven<'a>(
    rows: &'a [SummaryRow],
    kind: &'a str,
    tier: Option<&'a str>,
    min_landed: usize,
) -> impl Iterator<Item = (&'a SummaryRow, f64)> {
    costed_rows(rows, kind, tier)
        .filter(move |(r, _)| r.costed_landed_when_started_here >= min_landed)
}

/// The first of `candidates` in the `suggest` ordering.
fn cheapest<'a>(candidates: impl Iterator<Item = (&'a SummaryRow, f64)>) -> Option<Suggestion> {
    candidates
        .min_by(|(a, a_cost), (b, b_cost)| compare_candidates(a, *a_cost, b, *b_cost))
        .map(|(row, cost)| Suggestion {
            kind: row.kind.clone(),
            tier: row.tier.clone(),
            offer: row.offer.clone(),
            cost_per_landed: cost,
            landed_pieces: row.costed_landed_when_started_here,
            cost_unknown_pieces: row.closed_pieces_cost_unknown_started_here,
            first_pass_rate: row.first_pass_rate,
        })
}

/// Pick the cheapest proven offer to retry `failed_offer` on.
///
/// The bar is the cost of the failed offer under the same kind/tier filter,
/// and only a complete figure is one: an incomplete figure, or none, leaves its
/// cost unknown. Candidates exclude the failed offer itself, need
/// `costed_landed_when_started_here >= min_landed` and a known cost, and are
/// picked by the `suggest` ordering:
///
/// - with a bar, those strictly cheaper than it. Without one,
///   [`Found::NoneCheaper`] only where every other proven offer has a complete
///   figure, else [`Found::NotEnoughKnown`];
/// - without a bar, those with a complete figure.
pub fn escalate(
    rows: &[SummaryRow],
    kind: &str,
    tier: Option<&str>,
    failed_offer: &str,
    min_landed: usize,
) -> Result<Escalation> {
    let complete = |r: &SummaryRow| !r.cost_per_landed_when_started_here_incomplete;
    let bar = costed_rows(rows, kind, tier)
        .filter(|(r, _)| r.offer == failed_offer && complete(r))
        .map(|(_, cost)| cost)
        .min_by(f64::total_cmp);
    let from_left_out = bar.is_none().then(|| {
        rows.iter()
            .filter(|r| r.kind == kind && tier.is_none_or(|t| r.tier == t))
            .filter(|r| r.offer == failed_offer)
            .map(|r| r.closed_pieces_cost_unknown_started_here)
            .sum()
    });
    let others = || proven(rows, kind, tier, min_landed).filter(|(r, _)| r.offer != failed_offer);
    let offer = cheapest(others().filter(|(r, cost)| match bar {
        Some(bar) => *cost < bar,
        None => complete(r),
    }));
    let any_other_unknown = rows
        .iter()
        .filter(|r| r.kind == kind && tier.is_none_or(|t| r.tier == t))
        .filter(|r| r.offer != failed_offer)
        .any(|r| {
            let enough = r.landed_when_started_here >= min_landed.max(1)
                || (r.cost_per_landed_when_started_here.is_some()
                    && r.costed_landed_when_started_here >= min_landed);
            enough && (r.cost_per_landed_when_started_here.is_none() || !complete(r))
        });
    let found = match offer {
        Some(offer) => Found::Offer(offer),
        None if bar.is_some() && others().next().is_some() && !any_other_unknown => {
            Found::NoneCheaper
        }
        None => Found::NotEnoughKnown,
    };
    Ok(Escalation {
        from: failed_offer.to_string(),
        from_left_out,
        found,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: &str, tier: &str, offer: &str, attempts: usize) -> SummaryRow {
        SummaryRow {
            kind: kind.into(),
            tier: tier.into(),
            offer: offer.into(),
            attempts,
            first_pass_rate: Some(100.0),
            ..SummaryRow::default()
        }
    }

    /// The offer `escalate` names, if it names one.
    fn named(
        rows: &[SummaryRow],
        tier: Option<&str>,
        failed: &str,
        min_landed: usize,
    ) -> Option<Suggestion> {
        match escalate(rows, "act", tier, failed, min_landed)
            .unwrap()
            .found
        {
            Found::Offer(offer) => Some(offer),
            Found::NoneCheaper | Found::NotEnoughKnown => None,
        }
    }

    fn landed(mut r: SummaryRow, pieces: usize, cost: f64) -> SummaryRow {
        r.costed_landed_when_started_here = pieces;
        r.cost_per_landed_when_started_here = Some(cost);
        r
    }

    #[test]
    fn cheapest_landed_offer_wins() {
        let rows = vec![
            landed(row("act", "fast", "a", 1), 2, 4.0),
            landed(row("act", "fast", "b", 1), 3, 1.5),
            landed(row("act", "fast", "c", 1), 5, 2.5),
        ];
        let s = suggest(&rows, "act", None, 1)
            .unwrap()
            .expect("a suggestion");
        assert_eq!(s.offer, "b", "{s:?}");
        assert_eq!(s.cost_per_landed, 1.5, "{s:?}");
        assert_eq!(s.landed_pieces, 3, "{s:?}");
    }

    #[test]
    fn a_complete_figure_ranks_before_a_cheaper_incomplete_one() {
        // One closed piece of `cheap` has no cost, so its figure looks lower than it is.
        let mut cheap = landed(row("act", "fast", "cheap", 1), 2, 1.0);
        cheap.cost_per_landed_when_started_here_incomplete = true;
        cheap.closed_pieces_cost_unknown_started_here = 1;
        let rows = vec![
            cheap,
            landed(row("act", "fast", "dear", 1), 2, 5.0),
            landed(row("act", "fast", "failed", 1), 2, 9.0),
        ];
        let s = suggest(&rows, "act", None, 1).unwrap().unwrap();
        assert_eq!(s.offer, "dear", "{s:?}");
        let e = named(&rows, None, "failed", 1).unwrap();
        assert_eq!(e.offer, "dear", "{e:?}");
        // Alone it may still be named, and says what it misses.
        let s = suggest(&rows[..1], "act", None, 1).unwrap().unwrap();
        assert_eq!((s.offer.as_str(), s.cost_unknown_pieces), ("cheap", 1));
    }

    #[test]
    fn ties_break_by_attempts_then_offer_name() {
        let mut fewer = row("act", "fast", "z", 2);
        fewer.cost_per_landed_when_started_here = Some(1.0);
        fewer.costed_landed_when_started_here = 1;
        let mut more = row("act", "fast", "a", 5);
        more.cost_per_landed_when_started_here = Some(1.0);
        more.costed_landed_when_started_here = 1;
        // Equal cost: the larger attempt count loses even with a smaller name.
        let s = suggest(&[more.clone(), fewer.clone()], "act", None, 1)
            .unwrap()
            .expect("a suggestion");
        assert_eq!(s.offer, "z", "{s:?}");

        // Equal cost and attempts: the lexicographically smallest offer wins.
        let mut alpha = row("act", "fast", "alpha", 2);
        alpha.cost_per_landed_when_started_here = Some(1.0);
        alpha.costed_landed_when_started_here = 1;
        let s = suggest(&[fewer, alpha], "act", None, 1)
            .unwrap()
            .expect("a suggestion");
        assert_eq!(s.offer, "alpha", "{s:?}");
    }

    #[test]
    fn below_min_landed_or_unknown_cost_yields_none() {
        let rows = vec![
            landed(row("act", "fast", "a", 1), 2, 1.0),
            row("act", "fast", "b", 1),
        ];
        assert!(suggest(&rows, "act", None, 3).unwrap().is_none());
        // Kind and tier filters: no row of this tier qualifies.
        assert!(suggest(&rows, "act", Some("slow"), 1).unwrap().is_none());
        assert!(suggest(&rows, "other", None, 1).unwrap().is_none());
    }

    #[test]
    fn tier_filter_selects_matching_rows() {
        let rows = vec![
            landed(row("act", "fast", "a", 1), 1, 5.0),
            landed(row("act", "slow", "b", 1), 1, 1.0),
        ];
        assert_eq!(
            suggest(&rows, "act", None, 1)
                .unwrap()
                .expect("a suggestion")
                .offer,
            "b"
        );
        assert_eq!(
            suggest(&rows, "act", Some("fast"), 1)
                .unwrap()
                .expect("a suggestion")
                .offer,
            "a"
        );
    }

    #[test]
    fn offer_with_no_landed_orders_in_the_kind_is_not_suggested() {
        // The same offer name can carry landed orders in another kind; only
        // this kind's row (with none landed) may be considered.
        let rows = vec![
            landed(row("act", "fast", "shared", 1), 4, 0.5),
            row("rote", "fast", "shared", 1),
            landed(row("rote", "fast", "other", 1), 1, 9.0),
        ];
        let s = suggest(&rows, "rote", None, 1)
            .unwrap()
            .expect("a suggestion");
        assert_eq!(s.offer, "other", "{s:?}");
        assert!(suggest(&rows[..2], "rote", None, 1).unwrap().is_none());
    }

    #[test]
    fn escalate_picks_cheapest_proven_candidate_never_the_failed_offer() {
        let rows = vec![
            landed(row("act", "fast", "failed", 1), 2, 2.0),
            landed(row("act", "fast", "a", 1), 2, 4.0),
            landed(row("act", "fast", "b", 1), 3, 1.5),
            landed(row("act", "fast", "c", 1), 5, 2.5),
        ];
        let escalation = escalate(&rows, "act", None, "failed", 1).unwrap();
        assert_eq!(escalation.from, "failed", "{escalation:?}");
        assert_eq!(escalation.from_left_out, None, "{escalation:?}");
        let e = named(&rows, None, "failed", 1).expect("an escalation");
        assert_eq!(e.offer, "b", "{e:?}");
        assert_eq!(e.cost_per_landed, 1.5, "{e:?}");
        assert_eq!(e.landed_pieces, 3, "{e:?}");

        // The failed offer is never returned, even when it is the cheapest row.
        let cheapest = vec![
            landed(row("act", "fast", "failed", 1), 2, 0.1),
            landed(row("act", "fast", "a", 1), 2, 4.0),
        ];
        assert_eq!(
            escalate(&cheapest, "act", None, "failed", 1).unwrap().found,
            Found::NoneCheaper
        );
    }

    #[test]
    fn escalate_requires_strictly_cheaper_than_the_bar() {
        let rows = vec![
            landed(row("act", "fast", "failed", 1), 2, 1.0),
            landed(row("act", "fast", "equal", 1), 2, 1.0),
            landed(row("act", "fast", "dearer", 1), 2, 2.0),
        ];
        // Only a strictly cheaper candidate qualifies; equal and dearer do not.
        assert!(named(&rows, None, "failed", 1).is_none());
        let mut rows = rows;
        rows.push(landed(row("act", "fast", "cheaper", 1), 1, 0.5));
        let e = named(&rows, None, "failed", 1).expect("an escalation");
        assert_eq!(e.offer, "cheaper", "{e:?}");
    }

    #[test]
    fn escalate_without_a_failed_row_has_no_bar() {
        // No row for the failed offer: the cheapest proven candidate qualifies.
        let rows = vec![
            landed(row("act", "fast", "a", 1), 1, 4.0),
            landed(row("act", "fast", "b", 1), 1, 2.0),
        ];
        let e = named(&rows, None, "missing", 1).expect("an escalation");
        assert_eq!(e.offer, "b", "{e:?}");
        // A failed row without a figure also means no bar, and says what it left out.
        let mut failed = row("act", "fast", "failed", 1);
        failed.closed_pieces_cost_unknown_started_here = 3;
        let rows = vec![failed, landed(row("act", "fast", "a", 1), 1, 4.0)];
        let escalation = escalate(&rows, "act", None, "failed", 1).unwrap();
        assert_eq!(escalation.from_left_out, Some(3), "{escalation:?}");
        let e = named(&rows, None, "failed", 1).expect("an escalation");
        assert_eq!(e.offer, "a", "{e:?}");
    }

    #[test]
    fn escalate_excludes_below_min_landed_unknown_cost_and_other_tiers() {
        let rows = vec![
            landed(row("act", "fast", "failed", 1), 5, 9.0),
            landed(row("act", "fast", "thin", 1), 0, 0.1),
            row("act", "fast", "unknown", 1),
            landed(row("act", "slow", "other-tier", 1), 5, 0.2),
            landed(row("act", "fast", "ok", 1), 2, 1.0),
        ];
        let e = named(&rows, Some("fast"), "failed", 1).expect("an escalation");
        assert_eq!(e.offer, "ok", "{e:?}");
        // Unfiltered by tier, the cheaper slow-tier offer wins instead.
        let e = named(&rows, None, "failed", 1).expect("an escalation");
        assert_eq!(e.offer, "other-tier", "{e:?}");
        // A higher minimum excludes everything.
        assert_eq!(
            escalate(&rows, "act", Some("fast"), "failed", 3)
                .unwrap()
                .found,
            Found::NotEnoughKnown
        );
    }

    #[test]
    fn escalate_tie_break_matches_suggest() {
        let mut more = row("act", "fast", "a", 5);
        more.cost_per_landed_when_started_here = Some(1.0);
        more.costed_landed_when_started_here = 1;
        let mut fewer = row("act", "fast", "z", 2);
        fewer.cost_per_landed_when_started_here = Some(1.0);
        fewer.costed_landed_when_started_here = 1;
        let mut alpha = row("act", "fast", "alpha", 2);
        alpha.cost_per_landed_when_started_here = Some(1.0);
        alpha.costed_landed_when_started_here = 1;
        let failed = landed(row("act", "fast", "failed", 1), 1, 5.0);
        let rows = vec![more, fewer, alpha, failed];
        let s = suggest(&rows, "act", None, 1)
            .unwrap()
            .expect("a suggestion");
        let e = named(&rows, None, "failed", 1).expect("an escalation");
        assert_eq!(s.offer, "alpha", "{s:?}");
        assert_eq!(e.offer, s.offer, "{e:?}");
    }

    #[test]
    fn escalate_does_not_say_none_cheaper_when_another_offer_has_unknown_cost() {
        let mut failed = landed(row("act", "fast", "failed", 1), 1, 2.0);
        failed.landed_when_started_here = 1;
        let mut dear = landed(row("act", "fast", "dear", 1), 1, 5.0);
        dear.landed_when_started_here = 1;
        let mut mostly_unknown = row("act", "fast", "mostly-unknown", 1);
        mostly_unknown.landed_when_started_here = 3;
        mostly_unknown.costed_landed_when_started_here = 1;
        mostly_unknown.closed_pieces_cost_unknown_started_here = 2;
        mostly_unknown.cost_per_landed_when_started_here = None;
        mostly_unknown.cost_per_landed_when_started_here_incomplete = true;
        let rows = vec![failed.clone(), dear.clone(), mostly_unknown];
        assert_eq!(
            escalate(&rows, "act", None, "failed", 1).unwrap().found,
            Found::NotEnoughKnown
        );

        let mut single_unknown = row("act", "fast", "single-unknown", 1);
        single_unknown.landed_when_started_here = 1;
        single_unknown.costed_landed_when_started_here = 0;
        single_unknown.cost_per_landed_when_started_here = None;
        single_unknown.cost_per_landed_when_started_here_incomplete = true;
        let rows = vec![failed.clone(), dear.clone(), single_unknown.clone()];
        assert_eq!(
            escalate(&rows, "act", None, "failed", 1).unwrap().found,
            Found::NotEnoughKnown
        );
        let mut dear_two = dear.clone();
        dear_two.landed_when_started_here = 2;
        dear_two.costed_landed_when_started_here = 2;
        let rows = vec![failed.clone(), dear_two.clone(), single_unknown];
        assert_eq!(
            escalate(&rows, "act", None, "failed", 2).unwrap().found,
            Found::NoneCheaper
        );

        let mut incomplete_dearer = landed(row("act", "fast", "incomplete-dearer", 1), 1, 9.0);
        incomplete_dearer.landed_when_started_here = 2;
        incomplete_dearer.cost_per_landed_when_started_here_incomplete = true;
        let rows = vec![failed, dear_two, incomplete_dearer];
        assert_eq!(
            escalate(&rows, "act", None, "failed", 2).unwrap().found,
            Found::NotEnoughKnown
        );
    }
}
