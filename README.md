# cail: Learning

<!-- ccid:security:begin (rendered by ccid render; do not edit by hand) -->
**Security and dependencies:** watched by Renovate (with OSV vulnerability alerts); an update is merged only when its tests pass. See the [security policy](SECURITY.md).
<!-- ccid:security:end -->

`cail` turns `cai` run and verdict journals plus a lesson journal into cost-per-accepted-result feedback per kind, tier, and offer, and into lesson suggestions. It reads the `cai` journals and owns the lesson journal.

## Commands

| Command | Status | Description |
|---|---|---|
| `cail learn report` | implemented | Report cost per accepted result per kind, tier, and offer, including landed orders, cost per landed order, and review rounds per order from `LAND`/`FIX` verdicts. Defaults read `u/runs.jsonl`, `b/results.jsonl`, and `u/events.jsonl` (read-only; missing files are empty inputs) |
| `cail learn suggest` | implemented | Name the cheapest proven offer for a kind (and optional tier) with at least `--min-landed` landed orders. Defaults read `u/runs.jsonl`, `b/results.jsonl`, and `u/events.jsonl`; with `--json`, no qualifying offer prints `null` and the human output prints `no proven offer yet for kind …`, both exiting 0 |
| `cail learn add` | planned (exits 2 in this slice) | Add a lesson to the journal |
| `cail learn list` | planned (exits 2 in this slice) | List lessons from the journal |
| `cail learn verify` | planned (exits 2 in this slice) | Verify the lesson journal |

## Build and check

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --all-targets --locked -- -D warnings
cargo run --locked -- --version
```
