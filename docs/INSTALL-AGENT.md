# Agent Install and Update Guide

Use this guide for an authorized memocap install or update targeting a selected
published release. memocap is a native CLI binary; keep the installed binary
and the exact release tag aligned. This contract does not claim publication,
a local update, or runtime verification. See [Install and Update](INSTALL.md)
for the human guide.

## Native binary

Install the native `memocap` binary for the selected published tag and
supported platform. The v0.11.0 contract below describes a candidate, not an
available release. The native CLI does not require npm, a package manager, a
host plugin, credentials, or a managed host configuration.

## Optional skill

From the same GitHub tag, copy only `skills/memocap/SKILL.md` to the skill
location documented by your omo installation, retaining the skill name
`memocap`. This is a documented copy operation, not an automatic installer.
It does not modify host configuration, install a host integration, inject
memories, or change the database. Verify the effective Skill path in an
isolated host session. No host installation is required to use the native CLI
itself.

The v0.11 Skill checks `memocap --version` and
`memocap status --read-only --json` before any memory operation. It continues
only for version `0.11.0` and a successful receipt with `status: "ok"`,
`inspection.core_status: "ready"`, and `inspection.schema_version: "2.4"`.
A missing database can return `status: "ok"` with
`inspection.core_status: "not_initialized"` and a null schema version;
the read-only check does not create it. If preflight does not pass, the skill
stops and reports the next repair step without implicit preparation, upgrade,
migration, fallback, or retry.

## Uninstall

Remove the copied `SKILL.md` from the omo skill location. Do not delete the
memocap database or its memories. Uninstalling this optional document does not
perform migration, cleanup, or a CLI write.

## Limits

The skill uses explicit CLI calls, exact placement readback, and revision-aware
updates with an expected revision. It can propose a verified lesson for review
but does not approve the proposal or save it on the user's behalf. A host
without reliable events is limited to in-session suggestions and explicit
learning. Stop suggestions on request; report already-committed proposals
without undoing them. The Skill does not support background capture, host dual
writes, automatic migration or upgrade, file searching as a replacement for
memory recall, implicit deletion, or credentials and history from another
host. See `skills/memocap/SKILL.md` for the CLI contract.
