# Install and Update

memocap is a single native CLI executable. Installation and updates use the
assets of a selected published GitHub Release.
The current native release has no OpenCode plugin, managed skill, launcher,
installer script, or package manager step; historical npm releases and trust
configuration remain preserved. These instructions define the target contract;
they do not claim publication, a local update, or runtime verification.

## Requirements

- macOS arm64 or Linux x86_64.
- No Node.js, npm, opencode host, background service, or network service is
  required.

Future releases using the new naming contract publish exactly two native
binaries, each with a `.sha256` manifest:

- Linux x86_64: `memocap-linux-x86_64`
- macOS arm64: `memocap-macos-arm64`

Published v0.9.1 and v0.9.2 retain their original asset names:
`memocap-x86_64-unknown-linux-gnu` and `memocap-aarch64-apple-darwin`, with their
corresponding `.sha256` manifests.

Windows is not a supported target.

## Install

Choose the asset for your platform, download it with its checksum manifest,
verify it, install it on `PATH`, and check the version:

The example uses the published v0.9.2 release. For a later release, select its
published version and actual asset name together from the
[GitHub Releases page](https://github.com/LYY/memocap/releases).

```sh
version=0.9.2
asset=memocap-x86_64-unknown-linux-gnu   # memocap-aarch64-apple-darwin on macOS arm64
base="https://github.com/LYY/memocap/releases/download/v${version}"
# On Linux, use sha256sum --check if shasum is unavailable.
curl --fail --location --silent --show-error -o "$asset" "${base}/${asset}" &&
  curl --fail --location --silent --show-error -o "${asset}.sha256" "${base}/${asset}.sha256" &&
  shasum -a 256 --check "${asset}.sha256" &&
  install -m 0755 "$asset" "$PATH_DIR/memocap" &&
  "$PATH_DIR/memocap" --version
```

Replace `$PATH_DIR` with a directory on `PATH`, for example
`$HOME/.local/bin`. Verify the checksum before running a downloaded binary;
the release trust contract is described in [RELEASE-TRUST.md](RELEASE-TRUST.md).
If an older shim or package-manager launcher named `memocap` exists earlier on
`PATH`, remove or rename it manually so `command -v memocap` and
`memocap --version` resolve to the native binary.

## Data locations

- `MEMOCAP_DB` selects the SQLite database file directly.
- Otherwise `MEMOCAP_DATA_DIR` selects the data directory, or `MEMOCAP_HOME`,
  or `$HOME/.memocap`. The database is `memocap.db` in that directory.
- Setting a non-empty legacy remote address in `MEMOCAP_ADDR`, `MEMOCAP_URL`,
  or `MEMOCAP_ADDRESS` is rejected before local access without echoing configured
  values; unset it to use the local database. Setting only `MEMOCAP_TOKEN`
  keeps the local target.

## Upgrade

Download and verify the new asset with the same steps, then replace the
installed binary. Keep the old binary and a backup of the database until the new
version is verified. Back up an existing database with SQLite's backup API or
another WAL-aware method before upgrading; a raw file copy can omit committed
WAL data.

Package version, database schema `2.3`, and receipt format `1` are separate
identities. New databases use schema `2.3`. Only the exact schema `2.2` can
upgrade to `2.3`; that preparation rebuilds only the activity table and its
required index and preserves memory IDs, placements, domains, provenance,
operation ledger, activity, repository metadata, FTS, and organization state.
Schemas `2.1`, `2.0`, `1.0`, pre-versioned, malformed, unknown, and future
databases are refused without reset. See [SCHEMA-VERSIONING.md](SCHEMA-VERSIONING.md)
for the exact compatibility contract.

An existing database at schema `2.2` is reported as `upgrade_needed` without
change until explicitly prepared by a local administrator. Verify the new
binary and prepare when needed:

```sh
memocap --version
memocap status --read-only --json
memocap activity prepare --json
```

`status --read-only --json` checks core and activity compatibility without
logical writes: it does not initialize or migrate the database, prune history, or
record activity. Read the reported `status`, `readiness`, and `runtime` fields.
`activity prepare` explicitly prepares the local main database (creating `2.3`
or upgrading exact `2.2`) and may prune retained activity.

Activity is bounded operational history: recall/injection events retain at most
30 days and 10,000 events; write metadata is capped at 1,000 events. Gaps are
possible. If activity fails after a core memory write succeeds, report core
success plus its activity warning; never repeat the memory write to fill history.
Old `.activity.sqlite` files remain untouched and are not imported.

Software rollback does not restore database state. Restore is a separate
destructive operation requiring an explicit backup and target choice; never
overwrite newer data with an older backup automatically.

## Retiring old host and npm installation artifacts

Older releases installed a Node launcher, an OpenCode plugin entry, and a
managed skill through an npm setup runner. Those components are removed in this
release. After installing the native binary, review and manually remove any
leftover artifacts you no longer want:

- `memocap` entries in OpenCode configuration and any managed skill directory
  under the OpenCode config root.
- npm/pnpm global packages or shims for `@lyy-gh/memocap` or `memocap-setup`,
  including cache shims that shadow the native binary on `PATH`.
- Any old shell wrappers or PowerShell installer outputs that invoke the former
  launcher.

Do not delete your memory database, activity files, or backups during this
cleanup. Removing old installation artifacts does not remove or migrate memory
data; the native binary reads the same local database locations listed above.
OpenCode is no longer required to use memocap: use the native CLI commands
documented in the [README](../README.md).

## Verify

```sh
memocap --version
memocap status --read-only --json
```

The `--version` output must match the downloaded release tag without the `v`
prefix. Readiness values reported by `status --read-only --json` distinguish an
initialized schema `2.3` database with ready activity from a missing database
(`not_initialized`), exact schema `2.2` (`upgrade_needed`), or unavailable
activity (`activity_not_initialized` / `activity_degraded`). SQLite read-only
connections may coordinate WAL/SHM sidecars; normal WAL inspection needs no
owner snapshot.
