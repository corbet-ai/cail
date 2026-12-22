# cail: Learning

<!-- ccid:security:begin (rendered by ccid render; do not edit by hand) -->
**Security and dependencies:** watched by Renovate (with OSV vulnerability alerts); an update is merged only when its tests pass. See the [security policy](SECURITY.md).
<!-- ccid:security:end -->

`cail` turns `cai` run and event journals plus a lesson journal into cost-per-accepted-result feedback per kind, tier, and offer, and into lesson suggestions. It reads the `cai` journals and owns the lesson journal.

## What counts

cail computes no figures of its own. It takes them from
[`caiu`](https://git.corbet.ch/corbet-ai/caiu), which joins the run records with
the reviewer verdicts and the factory's outcomes, and adds the lesson count.

- A piece is what lands: a slice of an order, or the whole order for records
  without a slice id.
- Only the factory's outcome proves a landing. A `LAND` without one is passed,
  landing not confirmed, and counted apart.
- Only a verdict bound to a commit range counts (the rule is `caie`'s); unbound
  ones are shown apart.
- The cost per landed piece of an offer is everything spent on the closed pieces
  it started, divided by the number of them that landed. Pieces of unknown cost
  are left out and the figure is marked incomplete; with more unknown than known
  costs there is none.

Verdicts and outcomes are read from the events journal (`--events`) and, for
outcomes kept in a file of their own, from `--outcomes` as well. Broken lines,
records of the old form and records no row could take are named or counted on
standard error.

## Commands

| Command | Status | Description |
|---|---|---|
| `cail learn report` | implemented | One row per kind, tier, and offer: attempts and first-pass rate, pieces landed, started, open and passed without a confirmed landing, cost per landed piece (marked incomplete, with the number of pieces left out, where it misses some), review rounds per piece, never-landed attempts, unbound verdicts, and a `lessons` count from the lesson journal. `--json` prints caiu's row fields plus `lessons`. Defaults read `u/runs.jsonl`, `b/results.jsonl`, `u/events.jsonl`, and `lessons.jsonl` (read-only; missing files are empty inputs) |
| `cail learn suggest` | implemented | Name the cheapest proven offer for a kind (and optional tier) with at least `--min-landed` landed pieces. Defaults read `u/runs.jsonl`, `b/results.jsonl`, and `u/events.jsonl`; the lesson journal does not affect the choice. `--min-landed` counts landed pieces whose cost is fully reported, the ones the cost figure rests on. An offer whose figure misses a piece of unknown cost ranks behind every offer with a complete figure, in `suggest` and in `escalate`. Where lesson lines were not read, the `--json` answer counts them as `lessons_not_read`. `--json` prints a versioned answer (`schemas/learn-suggest.schema.json`, examples beside it): `offer` with that count, or `not_enough_known`, which names no offer. Without a qualifying offer the human output prints `no proven offer yet for kind …`; both exit 0 |
| `cail learn escalate` | implemented | Name a cheaper proven offer to retry a failed offer on (`--kind`, `--failed-offer`, optional `--tier`, `--min-landed`). The failed offer's own cost per landed piece is the bar; only a candidate strictly cheaper than it qualifies and the failed offer is never returned. An incomplete figure, or none, is no bar: then any proven candidate with a complete figure qualifies, and the answer says so. Without `--tier` a failed offer that is complete in one tier takes its bar from that tier (the cheapest, if several), also where its figure in another tier is incomplete, and `from_cost_unknown` is false. Defaults read `u/runs.jsonl`, `b/results.jsonl`, `u/events.jsonl`; the lesson journal does not affect the choice. Read-only and exit-0-always: `--json` prints a versioned answer like that of `suggest` (`schemas/learn-escalate.schema.json`) with the failed offer as `from`, `from_cost_unknown` and `from_cost_unknown_pieces` (the pieces left out of its cost): `offer`, `not_enough_known` (nothing can be named, and it is not known that nothing is cheaper) or `none_cheaper` (only where the bar and every other proven offer are complete). With nothing to name the human output prints `no cheaper proven offer for kind … from …`; without a bar the printed line ends `from_cost=unknown, left_out=<n>` |
| `cail learn add` | implemented | Append a lesson to the journal (`--kind`, `--tier`, `--offer`, `--lesson`, `--by`, `--order-id`) and print `lesson recorded for kind=<k> offer=<o>` |
| `cail learn list` | implemented | List lessons (`ts kind tier offer by lesson`, or `--json`), filtered by exact `--kind` and/or `--offer`. A missing journal is empty output, exit 0; a line that is no lesson is named on standard error and the rest is listed |
| `cail learn verify` | implemented | Print `lessons ok: <n>` when every journal line validates; otherwise exit 1, naming the path and number of each damaged line and a half-written last one |

The lesson journal (`lessons.jsonl`, one JSON line per lesson, append-only)
has the line shape `{"kind": "...", "tier": "...", "offer": "account/model/access", "lesson": "...", "by": "...", "order_id": "...", "ts": 0}`; `tier` and `order_id` are omitted when empty, and `ts` is Unix seconds written at add time. The file is written and read by `cfrgl::journal` (of `cidl`), the writer our journals share: writers and readers take turns through `<journal>.lock` (beside the file a link points to) and an append is on the disk when it returns. A half-written last line, one without its newline that is no whole JSON value, is never read; the next `add` moves it to `<journal>.torn` and starts a new line.

A journal line that is no lesson (half written, malformed, with an unknown JSON field or a refused value) never fails `report`, `suggest`, `escalate` or `list`: each is named on standard error, a damaged one with its line number, their number is stated, and the answer is the one the other lines give. Only `verify` fails on it. A journal file that cannot be opened still fails every command that reads it.

## Build and check

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --all-targets --locked -- -D warnings
cargo run --locked -- --version
ccid check --repo . --check cail-release-build
```

The `cail-release-build` check is part of the `verify` job: when `CIDR_RELEASE_*` are unset, it supplies a temporary output directory and the `Cargo.toml` version to `.ci/cail-release-build.sh`.
