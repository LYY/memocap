# Frozen memocap 0.10.1 fixtures

Source: `v0.10.1` / `50cf3683adac112a5f3ded54f0639521346517a6`, package
`0.10.1`, database schema `2.3`, CLI receipt format `1`. All content and all
repositories are synthetic. No network, model, installation, or existing
database is used by the capture. The SQLite files are inputs to migration
tests; never open them in place for migration or mutation.

| SQLite file | Contents |
| --- | --- |
| `empty.sqlite` | Initialized via `activity prepare`; zero memories or events; unmodified prior schema |
| `seeded.sqlite` | A–D, convention, preference, correction, convention source, and one unrelated fixture extension row |
| `wal.sqlite` | Independent snapshot of the same seeded source after E and a committed, uncheckpointed extension BLOB; standalone, no sidecars required |

`ids.json` maps labels to actual successful CLI receipts, not guessed row IDs.
A is in `domain:trial`; E intentionally has the same topic and alias in `other`.
B and C describe the same condition under different environments. D is the
unverified legacy claim, with no transfer provenance and no evidence of
verification. The real transfer from `settlement` keeps the original and
creates a `domain:trial` convention, exercising both provenance and the ledger.
The generator resolves four separate repositories; ordinary `console`, its
branch worktree, and a nested directory in its detached worktree share an ID.

Each same-name JSON file records SQLite DDL (tables, indexes, FTS and triggers),
ordered logical rows, repository identities/locations, FTS `MATCH` results,
integrity and foreign-key checks. `activity` records `event_json` as uppercase
hex of its exact stored bytes; it is not parsed and reserialized. The queries
record semantic FTS results, not physical FTS segment layouts. An unrelated
`fixture_extension` table in the seeded variants is the only added schema
object (plus its autoindex). No required prior DDL is patched or replayed.

## Regenerate

From the execution checkout, run this in Bash with Rust, Git and `uv` available.
Use a fresh, task-owned directory; `OUT` must not exist. For long runs, register
the scratch path and process with your runner so it can clean up after a kill.

```bash
set -euo pipefail
scratch=$(mktemp -d "${TMPDIR:-/tmp}/memocap-v011-capture.XXXXXXXX")
trap 'rm -rf -- "${scratch:?}"' EXIT
prior="$scratch/prior"
mkdir "$prior"
test "$(git rev-parse 'v0.10.1^{commit}')" = 50cf3683adac112a5f3ded54f0639521346517a6
git archive v0.10.1 | tar -xf - -C "$prior"
(cd "$prior"; CARGO_TARGET_DIR="$scratch/target" cargo build --locked --bin memocap)
UV_CACHE_DIR="$scratch/uv-cache" uv run --offline --no-project \
  tests/fixtures/v011/capture.py "$scratch/target/debug/memocap" "$scratch/OUT"
```

The capture takes SQLite online backups while connections are still open.
For the live-WAL variant it checkpoints first, disables auto-checkpoint on the
fixture extension writer, commits the BLOB, and checks that the main file
remains byte-identical and that WAL contains frames before taking the backup.
The product CLI's separate write of E need not itself stay uncheckpointed.
The backup rewrites only checkout observations to `/__memocap_fixture__/…`,
then compacts the copied file to remove superseded path bytes. The frozen
inputs deliberately preserve the original CLI timestamps and operation/event
bytes. Reruns must match the topology, IDs, DDL, logical content, placements,
extension rows and FTS checks; wall-clock timestamps, generated operation
IDs, measured durations and whole-file hashes are not expected to match.
Review each regenerated SQLite/JSON pair together before replacing a pair.
