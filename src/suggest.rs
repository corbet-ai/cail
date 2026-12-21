//! Deterministic suggestion of the cheapest proven offer for a kind (and
//! optional tier), from the landed-order columns of [`SummaryRow`].
//!
//! An offer is proven only when it has at least `min_landed` landed orders
//! and a known cost per landed order. There is no randomness and no wall
//! clock: the same rows always give the same suggestion.

use std::cmp::Ordering;

use anyhow::Result;

use crate::report::SummaryRow;

/// The cheapest proven offer for one kind (and tier).
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub kind: String,
    pub tier: String,
    pub offer: String,
    pub cost_per_landed_order: f64,
    pub landed_orders: usize,
    /// Percent passing on attempt 1; `None` when the offer has no first attempt.
    pub first_pass_rate: Option<f64>,
}

/// A proven offer to retry a failed offer on: the escalation signal.
#[derive(Debug, Clone, PartialEq)]
pub struct Escalation {
    pub kind: String,
    pub tier: String,
    /// The failed offer.
    pub from: String,
    /// The suggested stronger destination offer.
    pub offer: String,
    pub cost_per_landed_order: f64,
    pub landed_orders: usize,
    /// Percent passing on attempt 1; `None` when the offer has no first attempt.
    pub first_pass_rate: Option<f64>,
}

/// The `suggest` ordering, shared by every choice: lowest cost per landed
/// order, then fewest attempts, then the lexicographically smallest offer.
fn compare_candidates(a: &SummaryRow, a_cost: f64, b: &SummaryRow, b_cost: f64) -> Ordering {
    a_cost
        .total_cmp(&b_cost)
        .then_with(|| a.attempts.cmp(&b.attempts))
        .then_with(|| a.offer.cmp(&b.offer))
}

/// The rows of `kind` (and `tier` when given) with a known cost per landed
/// order, paired with that cost.
fn costed_rows<'a>(
    rows: &'a [SummaryRow],
    kind: &'a str,
    tier: Option<&'a str>,
) -> impl Iterator<Item = (&'a SummaryRow, f64)> {
    rows.iter()
        .filter(move |r| r.kind == kind)
        .filter(move |r| tier.is_none_or(|t| r.tier == t))
        .filter_map(|r| r.cost_per_landed_order.map(|cost| (r, cost)))
}

/// Pick the cheapest proven offer among `rows`.
///
/// Rows are filtered to `kind` (and `tier` when given), then to those with
/// `landed_orders >= min_landed` and a known `cost_per_landed_order`. The
/// winner has the lowest `cost_per_landed_order`; ties go to the lowest
/// `attempts`, then the lexicographically smallest `offer`. `Ok(None)` when
/// nothing qualifies; callers print `null` (`--json`) or
/// `no proven offer yet for kind …` (human). The `Result` leaves room for
/// checks that can fail without changing this signature.
pub fn suggest(
    rows: &[SummaryRow],
    kind: &str,
    tier: Option<&str>,
    min_landed: usize,
) -> Result<Option<Suggestion>> {
    Ok(costed_rows(rows, kind, tier)
        .filter(|(r, _)| r.landed_orders >= min_landed)
        .min_by(|(a, a_cost), (b, b_cost)| compare_candidates(a, *a_cost, b, *b_cost))
        .map(|(row, cost)| Suggestion {
            kind: row.kind.clone(),
            tier: row.tier.clone(),
            offer: row.offer.clone(),
            cost_per_landed_order: cost,
            landed_orders: row.landed_orders,
            first_pass_rate: row.first_pass_rate,
        }))
}

/// Pick the cheapest proven offer to retry `failed_offer` on.
///
/// The bar is the failed offer's own best-known row under the same
/// kind/tier filter (picked by the `suggest` ordering); its cost is `None`
/// when no such row exists or its cost is unknown, and then any proven
/// candidate qualifies. Candidates exclude the failed offer itself, need
/// `landed_orders >= min_landed` and a known cost, and must be strictly
/// cheaper than the bar when one exists. The winner uses the `suggest`
/// ordering. `Ok(None)` when nothing qualifies.
pub fn escalate(
    rows: &[SummaryRow],
    kind: &str,
    tier: Option<&str>,
    failed_offer: &str,
    min_landed: usize,
) -> Result<Option<Escalation>> {
    let bar = costed_rows(rows, kind, tier)
        .filter(|(r, _)| r.offer == failed_offer)
        .min_by(|(a, a_cost), (b, b_cost)| compare_candidates(a, *a_cost, b, *b_cost))
        .map(|(_, cost)| cost);
    Ok(costed_rows(rows, kind, tier)
        .filter(|(r, _)| r.offer != failed_offer)
        .filter(|(r, _)| r.landed_orders >= min_landed)
        .filter(|(_, cost)| bar.is_none_or(|bar| *cost < bar))
        .min_by(|(a, a_cost), (b, b_cost)| compare_candidates(a, *a_cost, b, *b_cost))
        .map(|(row, cost)| Escalation {
            kind: row.kind.clone(),
            tier: row.tier.clone(),
            from: failed_offer.to_string(),
            offer: row.offer.clone(),
            cost_per_landed_order: cost,
            landed_orders: row.landed_orders,
            first_pass_rate: row.first_pass_rate,
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: &str, tier: &str, offer: &str, attempts: usize) -> SummaryRow {
        SummaryRow {
            kind: kind.into(),
            tier: tier.into(),
            offer: offer.into(),
            account: "acc".into(),
            model: "m".into(),
            attempts,
            total_passed: 0,
            first_attempts: 1,
            first_passes: 1,
            first_pass_rate: Some(100.0),
            median_seconds: 1.0,
            total_cost: None,
            cost_known_attempts: 0,
            cost_per_passed_gate: None,
            landed_orders: 0,
            cost_per_landed_order: None,
            review_rounds_per_order: 0.0,
            never_landed: 0,
            unbound_verdicts: 0,
            lessons: 0,
        }
    }

    fn landed(mut r: SummaryRow, landed_orders: usize, cost: f64) -> SummaryRow {
        r.landed_orders = landed_orders;
        r.cost_per_landed_order = Some(cost);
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
        assert_eq!(s.cost_per_landed_order, 1.5, "{s:?}");
        assert_eq!(s.landed_orders, 3, "{s:?}");
    }

    #[test]
    fn ties_break_by_attempts_then_offer_name() {
        let mut fewer = row("act", "fast", "z", 2);
        fewer.cost_per_landed_order = Some(1.0);
        fewer.landed_orders = 1;
        let mut more = row("act", "fast", "a", 5);
        more.cost_per_landed_order = Some(1.0);
        more.landed_orders = 1;
        // Equal cost: the larger attempt count loses even with a smaller name.
        let s = suggest(&[more.clone(), fewer.clone()], "act", None, 1)
            .unwrap()
            .expect("a suggestion");
        assert_eq!(s.offer, "z", "{s:?}");

        // Equal cost and attempts: the lexicographically smallest offer wins.
        let mut alpha = row("act", "fast", "alpha", 2);
        alpha.cost_per_landed_order = Some(1.0);
        alpha.landed_orders = 1;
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
        let e = escalate(&rows, "act", None, "failed", 1)
            .unwrap()
            .expect("an escalation");
        assert_eq!(e.from, "failed", "{e:?}");
        assert_eq!(e.offer, "b", "{e:?}");
        assert_eq!(e.cost_per_landed_order, 1.5, "{e:?}");
        assert_eq!(e.landed_orders, 3, "{e:?}");

        // The failed offer is never returned, even when it is the cheapest row.
        let cheapest = vec![
            landed(row("act", "fast", "failed", 1), 2, 0.1),
            landed(row("act", "fast", "a", 1), 2, 4.0),
        ];
        assert!(
            escalate(&cheapest, "act", None, "failed", 1)
                .unwrap()
                .is_none()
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
        assert!(escalate(&rows, "act", None, "failed", 1).unwrap().is_none());
        let mut rows = rows;
        rows.push(landed(row("act", "fast", "cheaper", 1), 1, 0.5));
        let e = escalate(&rows, "act", None, "failed", 1)
            .unwrap()
            .expect("an escalation");
        assert_eq!(e.offer, "cheaper", "{e:?}");
    }

    #[test]
    fn escalate_without_a_failed_row_has_no_bar() {
        // No row for the failed offer: the cheapest proven candidate qualifies.
        let rows = vec![
            landed(row("act", "fast", "a", 1), 1, 4.0),
            landed(row("act", "fast", "b", 1), 1, 2.0),
        ];
        let e = escalate(&rows, "act", None, "missing", 1)
            .unwrap()
            .expect("an escalation");
        assert_eq!(e.offer, "b", "{e:?}");
        // A failed row with unknown cost also means no bar.
        let rows = vec![
            row("act", "fast", "failed", 1),
            landed(row("act", "fast", "a", 1), 1, 4.0),
        ];
        let e = escalate(&rows, "act", None, "failed", 1)
            .unwrap()
            .expect("an escalation");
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
        let e = escalate(&rows, "act", Some("fast"), "failed", 1)
            .unwrap()
            .expect("an escalation");
        assert_eq!(e.offer, "ok", "{e:?}");
        // Unfiltered by tier, the cheaper slow-tier offer wins instead.
        let e = escalate(&rows, "act", None, "failed", 1)
            .unwrap()
            .expect("an escalation");
        assert_eq!(e.offer, "other-tier", "{e:?}");
        // A higher bar excludes everything.
        assert!(
            escalate(&rows, "act", Some("fast"), "failed", 3)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn escalate_tie_break_matches_suggest() {
        let mut more = row("act", "fast", "a", 5);
        more.cost_per_landed_order = Some(1.0);
        more.landed_orders = 1;
        let mut fewer = row("act", "fast", "z", 2);
        fewer.cost_per_landed_order = Some(1.0);
        fewer.landed_orders = 1;
        let mut alpha = row("act", "fast", "alpha", 2);
        alpha.cost_per_landed_order = Some(1.0);
        alpha.landed_orders = 1;
        let failed = landed(row("act", "fast", "failed", 1), 1, 5.0);
        let rows = vec![more, fewer, alpha, failed];
        let s = suggest(&rows, "act", None, 1)
            .unwrap()
            .expect("a suggestion");
        let e = escalate(&rows, "act", None, "failed", 1)
            .unwrap()
            .expect("an escalation");
        assert_eq!(s.offer, "alpha", "{s:?}");
        assert_eq!(e.offer, s.offer, "{e:?}");
    }
}
