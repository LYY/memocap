[中文](README-CN.md)

# memocap

[Development guide](docs/DEVELOPMENT-GUIDE.md) · [Local core baseline](docs/LOCAL-CORE-BASELINE.md) · [Personal memory roadmap](docs/PERSONAL-MEMORY-ROADMAP.md). These proposals are in Chinese. The guide below describes the v0.11.0 candidate, not a published release. Use `memocap --version` to check your installed binary.

memocap is a local-first SQLite memory CLI. It stores explicit memories in
repository, attached-domain, or universal placements, then recalls them across
the authorized personal library. A selected repository provides task context and
the default write origin, not a boundary for library recall.

memocap is a standalone native executable with no Node.js, npm, plugin, or
OpenCode host dependency. Database lifecycle behavior is defined by the
[schema versioning contract](docs/SCHEMA-VERSIONING.md). Installation and native
release verification are documented in [INSTALL.md](docs/INSTALL.md) and
[RELEASE-TRUST.md](docs/RELEASE-TRUST.md). The legacy remote HTTP service and
container deployment are retired; see [DEPLOYMENT.md](docs/DEPLOYMENT.md) for
local deployment and operations.

## Install

Choose a published [GitHub Release](https://github.com/LYY/memocap/releases)
and its native asset for your platform. Native releases using this naming
contract publish `memocap-linux-x86_64` and `memocap-macos-arm64`, each with a
same-named `.sha256` manifest. Published v0.9.1 and v0.9.2 retain their original
asset names, `memocap-x86_64-unknown-linux-gnu` and
`memocap-aarch64-apple-darwin`.

For example, install v0.10.1 as shown below. For another release, set both
`version` and `asset` to the selected release version and actual asset name.

```sh
version=0.10.1
asset=memocap-linux-x86_64   # or memocap-macos-arm64 on macOS arm64
base="https://github.com/LYY/memocap/releases/download/v${version}"
# On Linux, use sha256sum --check if shasum is unavailable.
curl --fail --location --silent --show-error -o "$asset" "${base}/${asset}" &&
  curl --fail --location --silent --show-error -o "${asset}.sha256" "${base}/${asset}.sha256" &&
  shasum -a 256 --check "${asset}.sha256" &&
  install -m 0755 "$asset" "$HOME/.local/bin/memocap" &&
  memocap --version
```

Requires macOS arm64 or Linux x86_64. A downloaded binary is the complete CLI;
no plugin, skill, launcher, installer script, or package manager is required.
See [the installation guide](docs/INSTALL.md)
for data locations, upgrades, backups, and recovery, and
[the release trust contract](docs/RELEASE-TRUST.md) for release
verification.

## Local Workbench

```sh
memocap web
```

Open the printed `http://127.0.0.1:<port>` URL in your browser. The native
binary serves all page assets; no Node.js, host, login, or pairing is needed.
Use Inbox to review proposals, and Memories to correct records or inspect
revision history. Check the exact placement, evidence and change before
confirming. Browsing, searching and previews do not write memories; stale edits
fail without overwriting newer content. Analytics shows observed counts and
denominators, not unrecorded history. Activity's separate time-range clear
deletes activity, not memories. Permanent memory deletion is CLI-only.

This is a single-user loopback service, not an authenticated network service:
trust local users and processes with access to the machine. Do not expose the
port via a proxy or tunnel. Stop the server with Ctrl-C when finished. See
[the installation guide](docs/INSTALL.md#local-workbench-v011) for details.

## Optional agent Skill

For a supported agent host, manually copy `skills/memocap/SKILL.md` from the
source tag matching your installed binary into a Skill directory recognized by
that host. It guides explicit saves, independent readback, and alias-based
continuation through the native CLI. It can suggest a verified lesson for Inbox
review, but a suggestion is not a save. Without reliable host events, only
in-session suggestions and explicit learning are available. It is optional,
not a background capture service or a managed installation. Delete the
manually copied `SKILL.md` to uninstall it; no memory data or host
configuration is removed. See
[copy and removal instructions](docs/INSTALL.md#optional-agent-skill-v011).

## Command matrix

The following matrix is the current CLI surface. Placement selectors are
mutually exclusive. `<PLACEMENT>` is `repository:<64 lowercase hex>`,
`domain:<DOMAIN>`, or `universal`.

Global `--repo <PATH>` selects a concrete repository instead of the working
directory; repeat it for recall or `scope resolve`, up to eight targets. Alternatively use
`--repository-id <ID>` for explicit ID-only selection, mutually exclusive with
`--repo`. Writes have one target. Global `--json` returns a format-1 receipt for
automation. Package version, core schema `2.4`, and receipt format `1` are
independent identities.

```text
memocap remember [--type <TYPE>] [--tags <TAGS>] [--force] [--domain <DOMAIN> | --universal] [--topic <TOPIC>] <CONTENT>
memocap recall [--match all|any] [--limit <LIMIT>] [--type <TYPE>] [--max-chars <MAX_CHARS>] [--library | --placement <PLACEMENT>...] [--domain <DOMAIN> | --universal] <QUERY>
memocap read <ID> --placement <PLACEMENT> [--state <STATE>]
memocap history <ID> --placement <PLACEMENT>
memocap revise <ID> --placement <PLACEMENT> --expected-revision <REVISION> [--expected-hash <HASH>] --action <ACTION> --operation-id <UUID>
memocap operation result <UUID>
memocap capture <propose|list|show|preview|review|stats>
memocap list [--limit <LIMIT>] [--offset <OFFSET>] [--placement <PLACEMENT> | --domain <DOMAIN> | --universal] [--state <STATE>]
memocap forget <ID> --placement <PLACEMENT> --preview
memocap forget <ID> --placement <PLACEMENT> --confirm <DIGEST> --expected-revision <REVISION> --operation-id <UUID>
memocap organize <page|read|apply|maintain>
memocap scope show
memocap scope resolve --json
memocap scope list --all
memocap scope domain create <DOMAIN>
memocap scope domain attach <DOMAIN> [--before <DOMAIN>]
memocap scope domain detach <DOMAIN>
memocap scope domain list [--all]
memocap scope domain delete <DOMAIN>
memocap scope copy --id <ID> --from <PLACEMENT> --to <PLACEMENT> [--operation-id <OPERATION_ID>] [--note <NOTE>]
memocap scope move --id <ID> --from <PLACEMENT> --to <PLACEMENT> --yes [--operation-id <OPERATION_ID>] [--note <NOTE>]
memocap status [--read-only]
memocap activity list [--writes] [--limit <LIMIT>] [--offset <OFFSET>] [--repository <ID>] [--session <ID>] [--operation <ID>]
memocap activity show <OPERATION_ID>
memocap activity prepare --json
memocap web
```

`scope domain create` registers a reusable domain ID. `attach` binds that
registered domain to the current repository, and `--before` changes its stack
position. `detach` removes only the current repository binding. `list` shows
current attachments; `list --all` shows the registry. `delete` removes an
unused registry entry.

Without a selector, `remember` writes to the current repository scope. `--domain`
requires an attached domain. `--universal` selects universal memory. `recall`
searches the whole personal library by default; `--library` states that scope
explicitly. Repeat `--placement` to search only the exact listed origins, or use
`--domain` or `--universal` for one exact origin. These filters are mutually
exclusive and are never widened. Repository targets provide context and the
default write origin, not a library-read boundary. By contrast, `list` without a
selector uses the current visible stack; `list --state` requires exact
`--placement`. Permanent deletion requires the exact placement, preview digest
and revision, and does not remove backup copies.

Old `memocap install/uninstall`, legacy scope syntax, OpenCode host plugins,
launchers, setup installers, unversioned HTTP routes, the terminal menu, the
remote HTTP service (`serve`), remote operation recovery, and container
deployment are removed. Legacy remote address configuration is rejected before
local access.

## Recall, full reads, and permissions

Native `memocap recall` searches the whole personal library by default, including
repository, domain, and universal placements in the local SQLite database.
`--repo` and
`--repository-id` select repository context and the default write origin; they do
not narrow this default read. Use `--library` to state the broad scope explicitly,
or repeat `--placement` to limit search to exact origins. `--domain` and
`--universal` are exact single-origin filters and cannot be combined with each
other or with the other recall filters. An explicit filter is never silently
replaced with a broader search.

Direct CLI access follows the operating-system account's file permissions.
Placements and repository IDs select context or data origins; they are not
authorization rules.
Permission to read a memory does not grant permission to open its source files.

Use `memocap read <ID> --placement <PLACEMENT>` to read one complete, current body
by exact ID and origin. Native `--max-chars` keeps only a relevance-ordered
prefix of complete records. If the next body, including the first, does not fit,
it and later bodies are omitted. CJK recall uses bounded overlapping lexical
fragments against current memory text. This is lexical retrieval, not semantic
ranking; semantic ranking is not part of this build.

### Save, correct, and verify

Run the following only against a fresh, isolated database: set `MEMOCAP_DB`
to an unused absolute path in a scratch directory. The IDs below assume an
empty library. To replace an existing record, use an exact read followed by
`revise`, not the former `remember --id`. If confirmation is uncertain, use
`operation result` and an exact read rather than replaying the write.

<!-- example:v011-save-revise -->

```sh
: "${MEMOCAP_DB:?Set an isolated database path first}"
memocap --json activity prepare
memocap --json status --read-only
memocap --json remember --universal 'Use the local fixture for smoke tests.'
memocap --json read 1 --placement universal
memocap --json revise 1 --placement universal --expected-revision 1 --action edit --operation-id 00000000-0000-4000-8000-000000000811 <<'MEMOCAP_JSON'
{"reason":"clarify fixture access","body":"Use the read-only local fixture for smoke tests."}
MEMOCAP_JSON
memocap --json operation result 00000000-0000-4000-8000-000000000811
memocap --json read 1 --placement universal
```

This stale edit is expected to exit nonzero without changing the record:

<!-- example:v011-stale-revision -->

```sh
: "${MEMOCAP_DB:?Set an isolated database path first}"
memocap --json revise 1 --placement universal --expected-revision 1 --action edit --operation-id 00000000-0000-4000-8000-000000000812 <<'MEMOCAP_JSON'
{"reason":"stale example","body":"This must not replace the current revision."}
MEMOCAP_JSON
```

Read back the current record and both revisions:

<!-- example:v011-read-history -->

```sh
: "${MEMOCAP_DB:?Set an isolated database path first}"
memocap --json read 1 --placement universal
memocap --json history 1 --placement universal
```

## Receipts, inventory, and activity

Native recall defaults to `--match all`; `any` matches at least one normalized
term. Results are ranked across the authorized search scope before result-count
and body-size budgets are applied, rather than being promoted by placement order.
Sharing a topic across origins does not automatically replace or suppress another
record. A source origin alone does not prove applicability; when applicability is
unknown, preserve that uncertainty and check current authoritative information
before acting. Verify linked source documentation before execution; a source
pointer grants no file access. Receipts expose targets, discovery, searched
placements, query terms, matched/returned IDs, completeness, truncation, errors,
and activity outcome.

Inventory is separate from default recall. `memocap list` and the
visible-source counts in `status` retain the current visible-stack labels and
topic visibility. Use `scope list --all` for an intentional full
placement inventory, then
`list --placement <PLACEMENT> --limit 20 --offset 0` for exact paged rows.
`status --read-only --json` checks core and activity compatibility without
logical writes: it does not write data or schema, initialize or migrate the main
database, prune history, or record activity. Ordinary memory commands such as
`memocap list` use a read-write open and can initialize a missing database,
but never upgrade an existing one. `activity list/show` use read-only access
and do not prepare the database. SQLite `READ_ONLY` connections may still
coordinate WAL/SHM sidecars; ordinary WAL inspection needs no owner snapshot.
`activity prepare --json` explicitly prepares the local main database, creating
schema `2.4` or upgrading the exact supported `2.3` schema. Preparation can prune
retained activity separately from the migration. See the
[schema versioning contract](docs/SCHEMA-VERSIONING.md) for the full boundary.

Activity and repository hints are retained operational metadata in the main
SQLite database, not a complete audit log. Recall/injection retention is 30 days
and 10,000 events; write metadata is capped at 1,000 events. Gaps can follow
expiry, pruning, or recording failure. A successful core write stays successful
if activity fails; report its warning and never replay the write to repair
history. An existing `<core filename>.activity.sqlite` file is left untouched
and its history is not imported. Any later discard is a separate, user-authorized
choice after old writers are quiescent.

## Memory organization

Organization is a local-only feature. Legacy remote address configuration is
rejected before local or network access; organization does not fall back to
local storage or add remote organization support.
`memocap organize page` scans the complete candidate set before reporting a
completed scan. `memocap organize read` previews exact IDs, placements, original
content, proposed actions, replacement content, rationale, evidence, and scope.
`memocap organize apply` changes one confirmed group at a time; no memory changes
until a concrete group is confirmed. Conflicts require a new review. An uncertain
write is read before any further action and is never replayed to verify it.
`memocap organize maintain` executes an already-authorized local maintenance
group with strict JSON input. Each group commits or rolls back atomically and is
read back after commit.

Keep, refine, and same-placement merge mark surviving records organized only
after the confirmed transaction commits. Delete removes the record. Declined,
failed, conflicted, or evidence-pending records remain unchanged. New memories
and copies start unorganized; moves and ordinary edits preserve organization
state.

Historical host-plugin `/memory organize` and `/memory learn` workflows are
retired with the plugin. Use `memocap remember` for explicit saves and the native
`memocap organize` commands above for organization.

## Scope and visible stack

`scope show` prints the active scope, the repository ID, its resolution source,
and attached domains in persisted order:

```text
memocap scope show
```

Repository identity is stable when a supported Git remote is available. An
ambiguous or unsupported remote uses the Git common directory. Outside Git,
memocap uses the canonical non-Git directory path. The printed repository ID
is opaque and is not a user-selected ACL or tenant name.

Schema `2.4` retains optional identity descriptions and location observations
separately from the ID. Returned `repository_context` is keyed by full repository
ID; an unknown description is `identity: null` and missing locations are `[]`.
Names and remotes can repeat without merging identities. Observations never
prove a path still exists and are never scanned during context reads. A missing
description or checkout does not invalidate repository memory:

```sh
memocap --repository-id 'repository:<64 lowercase hex>' recall 'project convention' --json
```

`scope resolve --json` resolves only the explicit path or ID for permission
checks without opening storage or writing Git. Targets stay frozen throughout
each call; descriptions and locations never widen them. The selected repository
is context and a default write origin, not a boundary for default library recall.
Accessing source files still requires a valid path and permission. Historical enrichment is a separate,
confirmed one-time plan after publication and local installation, using normal
interfaces where sufficient.

The visible stack used by inventory and visibility reporting is ordered as
follows:

1. Current repository.
2. Attached domains, in their persisted attachment order.
3. Universal memory.

This ordering does not constrain default recall, which searches the whole
authorized library and ranks results before budgets. `list` retains
addressable records and annotates their current topic/replacement visibility.
`status` reports addressable and effective counts for every source and in total.
Topic labels can affect these inventory annotations; recall does not use those
annotations to suppress candidates.

`--topic` labels a record within its placement. Updating an existing record
requires `revise` with its exact placement and expected revision; a topic alone
does not replace its content. A shared
topic across placements does not copy or delete records or suppress them in recall.

## Copy, move, and provenance

Copy and move require exact placements. Copy preserves the source record and
creates a destination record. Move retains the memory ID while changing its
placement. `scope move` requires `--yes` because it is destructive at the
source placement:

```sh
memocap scope copy --id 7 --from repository:<REPOSITORY_HASH> --to domain:rust/cli --note "shared crate guidance"
memocap scope move --id 8 --from domain:rust/cli --to universal --yes
```

The first transfer writes immutable first-transfer provenance. Later copy or
move events are recorded separately in the operation ledger. A supplied or
derived operation ID makes an exact committed request idempotent across fresh
processes and attachment changes. Reusing an operation ID with a different
request conflicts without mutation.

## Local target

The CLI opens the local SQLite database and does not use the network. Setting a
non-empty legacy remote address in `MEMOCAP_ADDR`, `MEMOCAP_URL`, or
`MEMOCAP_ADDRESS` is rejected before target resolution, Git configuration
writes, or command execution, without echoing configured values. Setting only
`MEMOCAP_TOKEN` keeps the local target.

The retired remote service and container deployment are not part of the native
CLI. Local copy/move fingerprints, idempotency ledger, historical source values,
and format-1 receipt decoding remain available.

## Policy boundaries

The CLI validates repository IDs, domain registries, current repository
attachments, exact placements, and operation fingerprints. CLI access follows
the operating-system account's file permissions. Placement and domain selection
choose data origins, not authorization. Do not store secrets or credentials as memory
content; runtime receipts mask obvious password assignments, bearer values, and
private-key blocks in displayed error text and omit affected activity query
terms.

## Schema and data loss

Read [SCHEMA-VERSIONING.md](docs/SCHEMA-VERSIONING.md) before opening an older
database. New databases use schema `2.4`. Only the exact supported `2.3` schema
can upgrade via `activity prepare`; older, unknown, future or malformed databases
are refused, never reset. First make a WAL-aware backup. Preparation may prune
expired activity separately after migration. Stop suggestions before recovery
and preserve post-upgrade data separately from the original backup. v0.10.1 is
not expected to open `2.4`; never replace a newer database with an older backup to
downgrade. Package version, schema `2.4`, and receipt format `1` are independent.

## Comparison

| Project | How memories are saved | Client |
| --- | --- | --- |
| ClawHub memocap | value store + statement check | OpenClaw only |
| claude-mem | automatic session capture | Claude |
| agentmemory | automatic capture, multi-client MCP | multi-client MCP |
| pi-memory | markdown | Pi only |
| this repo | confirmed explicit save + whole-library recall | native CLI, local SQLite |

## Source build

For a source checkout, build the native CLI locally:

```sh
git clone https://github.com/LYY/memocap
cd memocap
cargo build --locked --bin memocap
```
