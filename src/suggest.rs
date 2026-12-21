//! Deterministic suggestion of the cheapest proven offer for a kind (and
//! optional tier), from the landed-order columns of [`SummaryRow`].
//!
//! An offer is proven only when it has at least `min_landed` landed orders
//! and a known cost per landed order. There is no randomness and no wall
//! clock: the same rows always give the same suggestion.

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
    Ok(rows
        .iter()
        .filter(|r| r.kind == kind)
        .filter(|r| tier.is_none_or(|t| r.tier == t))
        .filter(|r| r.landed_orders >= min_landed)
        .filter_map(|r| r.cost_per_landed_order.map(|cost| (r, cost)))
        .min_by(|(a, a_cost), (b, b_cost)| {
            a_cost
                .total_cmp(b_cost)
                .then_with(|| a.attempts.cmp(&b.attempts))
                .then_with(|| a.offer.cmp(&b.offer))
        })
        .map(|(row, cost)| Suggestion {
            kind: row.kind.clone(),
            tier: row.tier.clone(),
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
}
