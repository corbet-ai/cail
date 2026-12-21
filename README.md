# cail: Learning

<!-- ccid:security:begin (rendered by ccid render; do not edit by hand) -->
**Security and dependencies:** watched by Renovate (with OSV vulnerability alerts); an update is merged only when its tests pass. See the [security policy](SECURITY.md).
<!-- ccid:security:end -->

`cail` turns `cai` run and event journals plus a lesson journal into cost-per-accepted-result feedback per kind, tier, and offer, and into lesson suggestions. It reads the `cai` journals and owns the lesson journal.

## What counts

The events journal is read through the `caie` crate: reviewer verdicts and the
factory's final outcome of each attempt.

- Only a bound verdict counts: one with `base`, `tip`, `maker`, `session_id`
  and `request_id`, `base` differing from `tip` (the rule is `caie`'s). An order
  landed when its latest bound verdict is `LAND`.
- That `LAND` does not count when the factory reports that its attempt
  (`request_id`) never landed.
- The report shows apart, per row, `never_landed` (attempts the factory reports
  as never landed, counted against the order the outcome names) and
  `unbound_verdicts` (verdicts that are not bound).

A landing is learned only from a bound verdict: an outcome alone never lands an
order.

## Commands

| Command | Status | Description |
|---|---|---|
| `cail learn report` | implemented | Report cost per accepted result per kind, tier, and offer, including landed orders, cost per landed order, review rounds per order from bound `LAND`/`FIX` verdicts, never-landed attempts and unbound verdicts, and a `lessons` count per row from the lesson journal. Defaults read `u/runs.jsonl`, `b/results.jsonl`, `u/events.jsonl`, and `lessons.jsonl` (read-only; missing files are empty inputs). An attempt the factory reported twice counts once; a broken line of the events journal is named on standard error and left out, lines of the old form are said there |
| `cail learn suggest` | implemented | Name the cheapest proven offer for a kind (and optional tier) with at least `--min-landed` landed orders. Defaults read `u/runs.jsonl`, `b/results.jsonl`, and `u/events.jsonl`; the lesson journal is validated but does not affect the choice. `--min-landed` counts landed pieces whose cost is fully reported, the ones the cost figure rests on. An offer whose figure misses a piece of unknown cost ranks behind every offer with a complete figure, in `suggest` and in `escalate`. `--json` prints a versioned answer (`schemas/learn-suggest.schema.json`, examples beside it): `offer` with that count, or `not_enough_known`, which names no offer. Without a qualifying offer the human output prints `no proven offer yet for kind …`; both exit 0 |
| `cail learn escalate` | implemented | Name a cheaper proven offer to retry a failed offer on (`--kind`, `--failed-offer`, optional `--tier`, `--min-landed`). The failed offer's own best-known cost per landed order is the bar; only a candidate strictly cheaper than it qualifies and the failed offer is never returned (any proven candidate qualifies when the failed offer has no known cost). Defaults read `u/runs.jsonl`, `b/results.jsonl`, `u/events.jsonl`; the lesson journal is validated but does not affect the choice. Read-only and exit-0-always: `--json` prints a versioned answer like that of `suggest` (`schemas/learn-escalate.schema.json`) with the failed offer as `from`: `offer`, `not_enough_known` (no other offer is proven) or `none_cheaper`. With nothing qualifying the human output prints `no cheaper proven offer for kind … from …` |
| `cail learn add` | implemented | Append a lesson to the journal (`--kind`, `--tier`, `--offer`, `--lesson`, `--by`, `--order-id`) and print `lesson recorded for kind=<k> offer=<o>` |
| `cail learn list` | implemented | List lessons (`ts kind tier offer by lesson`, or `--json`), filtered by exact `--kind` and/or `--offer`. A missing journal is empty output, exit 0 |
| `cail learn verify` | implemented | Print `lessons ok: <n>` when every journal line validates; otherwise exit 1 naming the path and line |

The lesson journal (`lessons.jsonl`, one JSON line per lesson, append-only)
has the line shape `{"kind": "...", "tier": "...", "offer": "account/model/access", "lesson": "...", "by": "...", "order_id": "...", "ts": 0}`; `tier` and `order_id` are omitted when empty, and `ts` is Unix seconds written at add time. An append holds an exclusive lock on `<journal>.lock` (beside the file a link points to) and is synced to disk before releasing it. Unknown JSON fields on a journal line are rejected on read.

Next release tag: `cail-v0.2.0`.

## Build and check

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --all-targets --locked -- -D warnings
cargo run --locked -- --version
ccid check --repo . --check cail-release-build
```

The `cail-release-build` check is part of the `verify` job: when `CIDR_RELEASE_*` are unset, it supplies a temporary output directory and the `Cargo.toml` version to `.ci/cail-release-build.sh`.
