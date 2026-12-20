# Agent Install and Update Guide

Use this guide for an authorized memocap install or update targeting package
`0.9.1` and tag `v0.9.1`. memocap is a native CLI binary; keep the installed
binary and the exact release tag aligned. This contract does not claim
publication, a local update, or runtime verification. See
[Install and Update](INSTALL.md) for the human guide.

## Authorization and preflight

Confirm the user's target platform and install directory before changing
installed state. Installation does not authorize memory writes, changes to
unrelated tools, or cleanup of user files outside the agreed scope. Never run
destructive commands such as `sudo`, global package removal, or database reset
without separate authorization.

Supported targets are only:

- `x86_64-unknown-linux-gnu`
- `aarch64-apple-darwin` (macOS arm64)

```sh
uname -s
uname -m
command -v memocap || true
memocap --version || true
```

No Node.js, npm, OpenCode host, or background service is required. If an older
`memocap` launcher or package-manager shim exists on `PATH`, identify it first;
the native binary must win resolution.

## Install

Download the platform asset and its `.sha256` manifest from the release URL,
verify the checksum, install the binary into a directory on `PATH`, and confirm
the reported version:

```sh
version=0.9.1
target=x86_64-unknown-linux-gnu   # aarch64-apple-darwin on macOS arm64
base="https://github.com/LYY/memocap/releases/download/v${version}"
# On Linux, use sha256sum --check if shasum is unavailable.
curl --fail --location --silent --show-error -o "memocap-${target}" "${base}/memocap-${target}" &&
  curl --fail --location --silent --show-error -o "memocap-${target}.sha256" "${base}/memocap-${target}.sha256" &&
  shasum -a 256 --check "memocap-${target}.sha256" &&
  install -m 0755 "memocap-${target}" "$HOME/.local/bin/memocap" &&
  "$HOME/.local/bin/memocap" --version
```

A failed checksum verification is a stop condition: do not execute the
download. Confirm the binary path, version output, and platform before reporting
success. Do not install a launcher, plugin, skill, or npm package.

## Data and upgrades

Data locations are selected by `MEMOCAP_DB`, otherwise `MEMOCAP_DATA_DIR`, or
`MEMOCAP_HOME`, or `$HOME/.memocap/memocap.db`. Setting a non-empty legacy
remote address in `MEMOCAP_ADDR`, `MEMOCAP_URL`, or `MEMOCAP_ADDRESS` is
rejected before local access without echoing configured values; unset it to use
the local database. Back up an existing database with SQLite's backup API or
another WAL-aware method before upgrading; a raw file copy can omit committed
WAL data. Never reset a database or restore an older backup over newer data.

After replacing the binary, verify compatibility without logical writes:

```sh
memocap --version
memocap status --read-only --json
```

`status --read-only --json` does not initialize or migrate the database, prune
history, or record activity. If it reports exact schema `2.2` as
`upgrade_needed`, an explicitly authorized local administrator may run
`memocap activity prepare --json`, which creates `2.3` or upgrades exact `2.2`
and may prune retained activity. Unsupported schemas
`2.1`, `2.0`, `1.0`, future, malformed, and pre-versioned databases are refused
unchanged. See the [schema contract](SCHEMA-VERSIONING.md).

If a core write succeeds while activity recording fails, report the core success
and the activity warning separately. Never replay `remember` to repair activity
history. Old `.activity.sqlite` files remain untouched and are not imported.

## Read back and report

Report the resolved binary path, `memocap --version` output, install target
platform, schema/activity readiness from `status --read-only --json`, any backup
location, and any old shim or legacy OpenCode configuration entry left for the
user to review. Native installation has no plugin, skill, configuration write,
manifest, or host restart step. Do not claim the user's memory database was
migrated unless preparation actually ran with authorization and was read back.

## Manual retirement of old installation artifacts

Legacy npm/OpenCode installations are retired. Only if the user asks, list for
review:

- former OpenCode plugin entries and managed skill directories;
- npm/pnpm global packages or shims for `@lyy-gh/memocap` and `memocap-setup`;
- old launcher wrappers or PowerShell installer outputs.

Do not delete databases, activity files, backups, or unrelated configuration as
part of this cleanup. Use the native CLI commands in the [README](../README.md)
for saving, recalling, and organizing memories; there is no host slash command.
