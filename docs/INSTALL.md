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

Native releases using this naming contract publish exactly two native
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

The example uses the published v0.10.1 release while v0.11.0 is a candidate.
To install a different published release, select its
published version and actual asset name together from the
[GitHub Releases page](https://github.com/LYY/memocap/releases).

```sh
version=0.10.1
asset=memocap-linux-x86_64   # memocap-macos-arm64 on macOS arm64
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

## Local Workbench (v0.11)

Run `memocap web` from the same environment that selects your desired local
database (see [data locations](#data-locations)). Open the URL printed by the
command, which has the form `http://127.0.0.1:<port>`. The server chooses an
available port and serves its embedded HTML, CSS and JavaScript. No project
checkout, Node.js, agent host, login, or pairing is needed. Reload the page
while the server is running or stop the server with Ctrl-C.

The Workbench lets you inspect the library through Memories, Search, Activity
and Analytics. Browsing and search do not create or migrate a database or
record activity. Missing, incompatible, unreadable and corrupt databases are
reported rather than silently repaired. For activity cleanup, review the exact
time range and preview before confirming permanent deletion of those activity
rows; the memory data, operation ledger and backups are not cleanup targets.
Historical fields and diagnostic signals that were not observed remain unknown.
The v0.11 Workbench also provides Inbox review, lifecycle filters, revision
history, and review statistics. A conflict keeps the local proposal visible
until the current revision is read and a new preview is made. It never treats
an unknown result as a successful save.

The service listens only on IPv4 loopback (`127.0.0.1`). It has no user login
or per-user authorization boundary: trust local users and processes with access
to this machine. Browser request protections are not a substitute for that
trust. Do not expose the service through reverse proxies, port forwarding or
tunnels, and stop it when no longer needed.

## Optional agent Skill (v0.11)

The binary works without any Skill. If your agent host supports manually
installed Skills, use the source file matching the binary's release tag:

1. Run `memocap --version` and identify its exact published tag (for example,
   `v0.10.1` for the installation example above). Do not use a candidate
   Skill with a different released binary.
2. Open the [repository tags](https://github.com/LYY/memocap/tags), select
   that tag, and retrieve `skills/memocap/SKILL.md` from it, not from the
   moving default branch. Review the file before installing it.
3. In the host's documented user or project Skill location, create a
   `memocap` directory and copy the matching `SKILL.md` into it. Check that
   the host discovers that copy, without a second same-named Skill. Ensure
   the native `memocap` executable is on the host's `PATH`.
4. To remove the optional Skill, remove just that manually copied file (and
   its directory if empty) using your host's normal procedure. Do not remove
   the executable, memory database, backups or other host configuration.

The Skill guides explicit saves and updates with independent readback, plus
alias-based recall and exact placement reads. The v0.11 Skill can suggest a
verified lesson for review, not save it in the background. To stop suggestions,
tell the host to stop or remove the optional Skill copy; neither action deletes
records or already-submitted proposals. It does not configure the host. When
updating the binary, use the matching tagged Skill again if you keep using it.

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

Package version `0.11.0`, database schema `2.4`, and receipt format `1` are
separate identities. New databases use schema `2.4`. Only the exact schema `2.3`
can upgrade to `2.4`; preparation creates one baseline revision per memory
without rebuilding existing tables. Schemas `2.2` and older, pre-versioned,
malformed, unknown, and future databases are refused without reset. See
[SCHEMA-VERSIONING.md](SCHEMA-VERSIONING.md)
for the exact compatibility contract.

An existing database at schema `2.3` is reported as `upgrade_needed` without
change until explicitly prepared by a local administrator. Verify the new
binary and inspect the explicitly selected database. Run `activity prepare`
only after confirming the target and its WAL-aware backup:

```sh
memocap --version
memocap status --read-only --json
memocap activity prepare --json
```

`status --read-only --json` checks core and activity compatibility without
logical writes: it does not initialize or migrate the database, prune history, or
record activity. Read the reported `status`, `readiness`, and `runtime` fields.
`activity prepare --json` explicitly prepares the local main database (creating
`2.4` or upgrading exact `2.3`) and may separately prune retained activity.

Activity is bounded operational history: recall/injection events retain at most
30 days and 10,000 events; write metadata is capped at 1,000 events. Gaps are
possible. If activity fails after a core memory write succeeds, report core
success plus its activity warning; never repeat the memory write to fill history.
Old `.activity.sqlite` files remain untouched and are not imported.

The v0.10.1 binary is not expected to open schema `2.4`. To recover, first
stop suggestions and writes. Preserve a separate WAL-aware snapshot of the
current database, including all post-upgrade data, and keep the original `2.3`
backup untouched. Inspect a copy of the `2.3` backup under a separate explicit
database path with v0.10.1 if needed. A binary rollback neither converts the
database nor restores it; never overwrite newer data with the original backup.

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
initialized schema `2.4` database with ready activity from a missing database
(`not_initialized`), exact schema `2.3` (`upgrade_needed`), or unavailable
activity (`activity_not_initialized` / `activity_degraded`). SQLite read-only
connections may coordinate WAL/SHM sidecars; normal WAL inspection needs no
owner snapshot.
