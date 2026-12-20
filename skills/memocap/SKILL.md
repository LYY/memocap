---
name: memocap
description: Save or update a memory on explicit request, or resume work from exact Memocap CLI readback.
---

# memocap

Version: 0.10.0

This skill is an optional, explicit entry point for the native `memocap` CLI.
It does not install a host plugin, inject context automatically, capture files,
or migrate, delete, or search files in place of the CLI.

## Check before any memory operation

Run these commands as separate argv arrays, not through a shell string:

```text
memocap --version
memocap status --read-only --json
```

Continue only when the version is `0.10.0` and the status command exits
successfully with `status: "ok"`, `inspection.core_status: "ready"`, and
`inspection.schema_version: "2.3"`. A missing database can exit successfully
with `inspection.core_status: "not_initialized"` and a null schema version;
this is not ready and the check does not create the database.

Otherwise stop and report the observed error or status. Ask the user to install
the matching binary, select or repair the database, or configure local-only use
by unsetting denied legacy variables, as appropriate, then rerun preflight.
Do not implicitly prepare, upgrade, migrate, or fall back to another store.

## Save or update a memory

Only save after the user explicitly asks to remember or update something.
First resolve the current repository scope:

```text
memocap --repo PATH scope resolve --json
```

Use the resolved exact repository placement for repository-only memory. To
verify whether a domain is attached at `PATH`, inspect the actual domain list:

```text
memocap --repo PATH scope show --json
```

If the requested domain is absent from `domains`, stop and report that the
domain is not attached; do not widen to the repository or universal placement.
For an attached domain, query that exact domain placement. For universal
memory, request universal placement explicitly:

```text
memocap --repo PATH recall QUERY --placement PLACEMENT --match any --json
```

Show existing matches, their IDs, names or aliases, and placements before
choosing an insert or update target. If more than one candidate applies, show
all placements and ask the user which one applies. Do not infer applicability
from a file name, branch name, or an unknown response.

Write only after explicit confirmation, with structured arguments or an argv
array. Never interpolate untrusted memory text into a shell command:

```text
memocap --repo PATH remember CONTENT --type TYPE --topic TOPIC --tags TAGS --domain NAME --json
memocap --repo PATH remember CONTENT --type TYPE --topic TOPIC --tags TAGS --json
memocap --repo PATH remember CONTENT --universal --id ID --json
```

Omit both placement flags for repository-only memory. Use either `--domain
NAME` or `--universal` when an explicit non-repository placement is intended,
never both. Preserve the existing
topic, tags, content, stable alias, repository or worktree and branch or
detached state, environment and version, evidence time, and ruled-out
hypotheses. Include the next step and a full read before taking action. Pass
newlines, quotes, shell metacharacters, and other user text as one literal argv
value. If the host cannot pass text safely, fail with an explanation instead
of writing a different value.

After a write, report `status`, `returned_ids`, and the placement from
`results[*].memory.placement`. If result materialization failed, report the
placement from `searched_placements` and mark the readback as incomplete.
For an update, use the same ID and confirm that the database did not gain a
duplicate.

Read the committed value separately:

```text
memocap read ID --placement PLACEMENT --json
```

Compare the returned body, ID, and placement with the requested value. An
activity warning does not justify repeating the core write. If the write or
response is unknown, use the known ID and exact placement for readback. If the
ID was lost, search only the intended placement for a matching candidate,
then verify its exact body, ID, and placement with `read`. If there is no
unambiguous readback, report the outcome as unknown. Never retry automatically
or write to another store.

## Resume work

Resume searches the whole library by default:

```text
memocap recall QUERY --match any --json
```

Read every candidate by its exact ID and placement before applying it. A
truncated result is not an empty result, and an empty result is not evidence
that an operation failed. Report `matched_ids`, `returned_ids`,
`searched_placements`, and `truncated` exactly as returned. Do not invent an
origin, history, or applicability. If more than one candidate remains
applicable or applicability is unknown, present each candidate's name or alias
and exact placement, then ask the user to clarify before applying any one of
them. Do not write, update, or infer applicability while waiting for that
clarification. Domain queries must use the exact domain placement and must not
include memories from another placement.

## Policy boundary

This document describes how the skill should call the CLI. It does not claim
that a host has installed the skill or executed a command. Host installation,
automatic context injection, dual writes, automatic capture, migration,
deletion, and file-search substitution are not supported by this skill.
