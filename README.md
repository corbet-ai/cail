# cail: Learning

<!-- ccid:security:begin (rendered by ccid render; do not edit by hand) -->
**Security and dependencies:** watched by Renovate (with OSV vulnerability alerts); an update is merged only when its tests pass. See the [security policy](SECURITY.md).
<!-- ccid:security:end -->

`cail` turns `cai` run and verdict journals plus a lesson journal into cost-per-accepted-result feedback per kind, tier, and offer, and into lesson suggestions. It reads the `cai` journals and owns the lesson journal.

## Commands

| Command | Status | Description |
|---|---|---|
| `cail learn report` | partial: attempts/pass/cost-per-passed-gate; landed columns in slice 03 | Report cost per accepted result per kind, tier, and offer. Defaults read `u/runs.jsonl` and `b/results.jsonl` (read-only; missing files are empty inputs) |
| `cail learn suggest` | planned (exits 2 in this slice) | Suggest a lesson from repeated gate failures |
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
