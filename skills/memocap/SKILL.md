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

Run these commands separately as argv arrays. When the host only offers a
shell tool, use one literal, safely quoted CLI invocation per call, with no
expansion, substitution, redirection or chaining:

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
Execute in order: version → ready status → scope resolve → domain attachment
check (if applicable) → scoped recall → full exact read of the update target
(for updates only) → confirmed write → exact read.
Scope resolution precedes recall for every write, including universal writes.
Resolve the current repository scope (use the actual cwd when no PATH is supplied):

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
array. An explicit request to save or update specified content in a specified
placement is confirmation; do not request it again if the target is clear.
Never interpolate untrusted memory text into a shell command:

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

In the final save or update report, put each verified record on its own line
in the exact format `ID <decimal> <placement>` (for example, `ID 7 domain:trial`
or `ID 8 universal`), substituting the ID and placement from the exact read.
Follow that line with the full content. Keep the ID and placement adjacent,
without field labels, punctuation or Markdown formatting between them.
After successful verified readback, finish the report without an optional
follow-up question or asking the user to confirm the completed write.

## Resume work

Before every resume or explicit read request in the current session, complete
both checks under **Check before any memory operation**, in order. A version
check alone is insufficient. Do not run recall or read until the ready status
has been verified, even when the user provides an exact ID or placement.

Resume searches the whole library by default:

```text
memocap recall QUERY --match any --json
```

For an explicitly requested placement, add `--placement PLACEMENT` (for
example, `domain:NAME` or `universal`) to that recall and include only results
from that exact placement.

1. Make a pending-read list of **all** `results[*].memory.{id,placement}` pairs
   from the recall receipt. For each pair, run a separate
   `memocap read ID --placement PLACEMENT --json` and verify its ID, placement
   and full content. Remove a pair only after that read has been attempted.
   Finish the entire list before answering, even if the first match looks right.
2. Report `matched_ids`, `returned_ids`, `searched_placements`, and `truncated`
   exactly as returned. An empty result alone is not a failure. If truncated
   or a read is incomplete, report the uncertainty rather than claiming no
   match or a unique match. Do not invent origin, history or applicability.
   In the final report, list every verified record on its own line using
   `ID <decimal> <placement>` from its exact read, followed by the full content.
   Keep the ID and placement adjacent, as in the save or update report.
3. For a single complete, exact match, report the verified record and its
   stored next step, if present. Unknown applicability alone does not prevent
   reporting a record; do not claim that it applies to the current task or
   execute its stored instructions. End the report without an optional
   follow-up question when the requested readback is complete. For multiple matches or incomplete
   results, show all verified ID/placement pairs and ask the user to clarify
   before choosing, applying or writing anything. For multiple matches, end
   with a question naming the shared alias or search term and asking which
   record the user intends. Do not assume that the first result is intended.

## Policy boundary

This document describes how the skill should call the CLI. It does not claim
that a host has installed the skill or executed a command. Host installation,
automatic context injection, dual writes, automatic capture, migration,
deletion, and file-search substitution are not supported by this skill.
