# Deployment and Operations

Package `0.9.0` ships one local native CLI. The 0.8.0 remote HTTP service,
`serve` command, remote operation recovery command, and container deployment
were removed; the historical 0.8.0 remote deployment documentation remains in
source history. This guide describes local deployment and operation.

## Local trust boundary

The CLI opens the local SQLite database selected by the environment and does not
use the network. Access follows the operating-system account's file permissions.
Runtime validation checks repository IDs, registered and attached domains, exact
placements, and operation fingerprints. Namespace selection uses the default
visible stack or an explicit `--domain`, `--universal`, or transfer placement.
Placement and domain selection choose data origins, not authorization.

Do not store secrets or credentials as memory content. Runtime receipts mask
obvious password assignments, bearer values, and private-key blocks in displayed
error text and omit affected activity query terms.

## Data locations and legacy configuration

Data locations are selected by `MEMOCAP_DB`, otherwise `MEMOCAP_DATA_DIR`, or
`MEMOCAP_HOME`, or `$HOME/.memocap/memocap.db`. Back up an existing database with
SQLite's backup API or another WAL-aware method before upgrading; a raw file copy
while WAL is active can omit committed data.

Setting a non-empty legacy remote address in `MEMOCAP_ADDR`, `MEMOCAP_URL`, or
`MEMOCAP_ADDRESS` is rejected before target resolution, Git configuration
writes, or command execution, without echoing configured values. Setting only
`MEMOCAP_TOKEN` keeps the local target; there is no remote fallback or network
request.

## Domain lifecycle

A domain registry entry is reusable metadata. An attachment binds that entry to
the current repository and gives it an ordered visible-stack position.

```sh
memocap scope domain create rust/cli
memocap scope domain attach rust/cli
memocap scope domain list
memocap scope show
memocap scope domain detach rust/cli
memocap scope domain delete rust/cli
```

Use `--before <DOMAIN>` on attach to insert before an existing attachment. Use
`scope domain list --all` to inspect every registered domain, including domains
not attached to the current repository. A domain must be registered before it
can be attached. Domain deletion is for an unused registry entry and does not
delete memory as a substitute for `forget`.

The `scope show` output includes `active_scope`, `repository_id`, `source`, and
the ordered `attached_domains` list. Repository identity comes from a stable
supported Git remote when possible, falls back to the Git common directory for
ambiguous or unsupported remotes, and uses the canonical non-Git directory path
outside Git.

Optional identity descriptions and location observations are keyed by this ID.
`repository_context` contains only the current operation's IDs. A description
can be null and locations can be empty without invalidating memory. A location
never proves current filesystem access. Names and remotes do not merge IDs,
authorize selection, or widen targets.

## Placements and visible stack

Memory placements are:

| Placement | Selector | Meaning |
| --- | --- | --- |
| Repository | `repository:<64 lowercase hex>` | Current repository memory. Default for unselected writes. |
| Domain | `domain:<DOMAIN>` or `--domain <DOMAIN>` | Reusable memory for a domain already attached to this repository. |
| Universal | `universal` or `--universal` | Stable knowledge shared across repositories and domains. |

Default recall searches the whole personal library across placements. Use
`--placement`, `--domain`, or `--universal` for exact-origin filters; explicit
filters are never widened. `list` without a selector uses the current visible
stack: repository, attached domains in persisted order, then universal. `status`
reports addressable and effective counts for every source and in total. Topic
labels annotate inventory and do not suppress recall candidates. Deleting a
record affects only its exact placement.

## Copy, move, and provenance

Use exact placements for transfers:

```sh
memocap scope copy \
  --id 7 \
  --from repository:<REPOSITORY_HASH> \
  --to domain:rust/cli \
  --note 'shared crate guidance'

memocap scope move \
  --id 8 \
  --from domain:rust/cli \
  --to universal \
  --yes
```

Copy preserves the source memory and creates a destination memory. Move retains
the memory ID and changes its placement. Source and destination must differ.
The first transfer provenance is immutable. Later transfer events are separate
operation-ledger rows.

An operation ID may be supplied, or one is derived from the canonical request.
An exact committed request replays its stored result without another mutation,
even after a fresh process or a domain attachment change. Reusing the same
operation ID with a changed request fingerprint returns a conflict and does
not mutate storage. Historical source values and format-1 receipt decoding are
preserved locally. The retired remote service's recovery command is not part of
this CLI; after an uncertain write, read the exact ID and placement before any
further action instead of replaying blindly.

## Inventory and retained activity

Use explicit repository paths or `--repository-id <ID>` for selected targets;
these selectors are mutually exclusive. Repeat a selector only for recall, up
to eight targets; writes remain single-target. Default recall is AND matching
(`--match all`); use `--match any` explicitly for OR matching. Receipts report
actual targets, query terms, matched/returned IDs, limits, and errors.

Full inventory is an explicit operator action. Counts come from core storage;
activity history cannot reconstruct authoritative inventory:

```sh
memocap scope list --all --json
memocap list --placement domain:rust/cli --limit 20 --offset 0 --json
memocap activity list --writes --limit 20 --offset 0 --json
memocap activity show '<OPERATION_UUID>' --json
```

Activity events, repository identities, and location observations share the main
database with core memories. Old metadata/hints remain stored without runtime
fallback or automatic enrichment. Events store operational metadata, not full
prompts or memory content. Recall/injection events are bounded to 30 days and
10,000 entries; write metadata to 1,000 entries. Expiry, pruning, recording
failure, or a crash after commit can leave gaps. A missing retained operation is
`not_found_or_expired`, not proof that a write never happened.

An old `.activity.sqlite` file is left untouched by generic preparation; its
history is not imported. An owner-directed cleanup, if chosen, is separate from
upgrade and must wait until old writers are quiesced. To prepare a local database,
run `memocap activity prepare --json` against the selected `MEMOCAP_DB` or data
directory. This prepares the whole main schema: it creates a missing schema
`2.3` or upgrades exact schema `2.2`, and may prune retained activity. Before
any preparation that mutates an existing database, use SQLite's backup API or
another WAL-aware backup method. Inspect afterward with
`memocap status --read-only --json` and require `ready`/`2.3` with activity ready.
If recording fails after a successful core write, preserve its success and
report the activity warning; never repeat the write to obtain a history entry.

## Schema and recovery maintenance

Schema policy is authoritative in [SCHEMA-VERSIONING.md](SCHEMA-VERSIONING.md).
The target baseline is schema `2.3` in the main database. Read-only status
reports an exact `2.2` database as `upgrade_needed` without migrating it. A
read-write open or explicit local preparation applies only exact `2.2` to
`2.3`, adding `capture_review` to the activity phase CHECK constraint while
retaining existing data, organization state, identity/location metadata, FTS,
provenance, operation ledger, and activity. Schemas `2.1`, `2.0`, `1.0`,
pre-versioned, malformed, unknown, and future versions are refused without
reset; there is no migration chain or older-consumer promise.

The binary update from package `0.8.0` to `0.9.0` retains schema `2.3`. After
replacing the binary, the exact `0.9.0` CLI must independently read back
`ready`/`2.3` with activity ready. A valid ready `2.3` database needs no schema
preparation for this package update. It preserves database data, unrelated
configuration, and existing permissions. `memocap status --read-only --json`
does not initialize, migrate, prune, or record activity. This binary update
path does not promise old-binary interoperability or recovery from superseded
installation formats.

Before upgrading, use SQLite's backup API or another WAL-aware backup method.
Switching to an older binary is not a downgrade or backup restore. Never overwrite
newer schema `2.3` data with an older backup. For ordinary deletion, use the exact
`forget` placement and ID. For a transfer, record its operation ID in the
operator log.
