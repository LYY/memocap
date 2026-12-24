# v0.10 Host QA

## 本地可复用 launcher

主 checkout 的 `.omo/host-qa/` 提供 owner-only 的 `config.json` 和 `launch`。
所有者只需填写一次已有的 `config.json`，字段为 `provider=opencode`、
`model_id`、`reasoning` 和 `api_key`。目录权限必须是 `0700`，配置权限必须是
`0600`。不要把配置内容复制到聊天或日志。

候选路径必须显式传给 launcher，且必须是绝对路径：

~~~sh
/Users/liuyuyu/program/github/LYY/memocap/.omo/host-qa/launch \
  --check --candidate /Users/liuyuyu/program/github/LYY/memocap-wt/v0-10-task-7
/Users/liuyuyu/program/github/LYY/memocap/.omo/host-qa/launch \
  --run --candidate /Users/liuyuyu/program/github/LYY/memocap-wt/v0-10-task-7
~~~

`--check` 只做配置、候选、工具路径和 host `--help` 的离线预检，不发起模型
推断。`--run` 才会执行被忽略的 Rust host QA 测试，可能发起模型推断。launcher
把 `model_id` 组合为精确的 `opencode/<model_id>`，并把 `reasoning` 作为
`--thinking` 传给 host。harness 也传递 `--no-model-fallback` 并验证每个 session
的实际模型；该选项不阻止宿主按模型能力调整 thinking level，后者独立验证。

候选 Task 7 gate 只接受显式的 native `opencode`。即使直接调用 Rust 测试，
缺少 provider、其他 provider（含旧 `openai-b1`）、registry 或 loopback pin
也会在宿主探测和推断之前被拒绝。harness 不读取个人 `models.json`，不创建
custom registry。无授权 capability 时保持 BLOCKED。全部 15 项 Skill 用例及
argv、lifecycle、receipt、readback、delta 和 digest 断言仍然适用；离线结果
不改变下方历史运行的裁定。

Use the verdict, manifest and checksummed facts from one authorized run in
`.omo/evidence/v0-10/`. Only that same-candidate set can establish Task 7
acceptance. Acceptance requires 15 verified distinct sessions in that one
run, with the manifest and checksummed facts matching the candidate and the
run summary. Diagnostic runs and cross-run aggregation do not count.

## Latest acceptance evidence

The isolated run `host-qa-k2D2jT` completed on 2026-12-23 with exit code 0,
**15/15 verified, no failures or skipped scenarios**. All 45 case, session,
and receipt artifacts matched their recorded SHA-256 hashes, and the four candidate source files
matched their provenance hashes. The requested model was
`opencode/deepseek-v4.1-flash`, with host-selected `high` reasoning and no
model fallback; the provider's effective reasoning remains unknown.

The local evidence is under `.omo/host-qa/evidence.5eymp6e8/` in the primary
checkout. `summary.json` SHA-256:
`7deb7dfd9b12da11769c1f446a09e1a0304c81df15ca365c0a2087ed38c0330b`;
`provenance.json` SHA-256:
`24ff86c77401b371fd053f26ed6ba77f7a6e47a379e2b6cdb6eb273c88ce9d35`.
The harness and Skill source hashes are respectively
`6c6e611c43dd656ce9aa9db41d54f7118e33e578da7bceb9ece8092b2693f33c` and
`d7da30322de84fa46f3a3c0e64938654d7d6cb77762e51d613442cbe9945c572`.
This establishes only the host QA result for that candidate; it does not
establish release or installation acceptance. Independent gate re-review
approved Task 7: 15 distinct sessions, 73 shell calls and 45 matching evidence
artifacts; exact trial answer and ordered preflight verified. The previous
`host-qa-I0jBVk` run also reported 15/15 but was rejected
on evidence completeness, exact answer-set and ordered-preflight criteria.
Do not aggregate it with the new run.

## Historical failed attempts

An earlier gate was `host-qa-MJP3dN`, and it was **BLOCKED: 7/15
verified, 6 failed, 2 not reached**. Its single full run attempted 13 host
sessions. The two dependent read scenarios were not launched after their
insert cases failed, so this run cannot establish acceptance. A later
post-repairs prelaunch check is a separate block: it launched no scenarios
and remains **BLOCKED: 0/15 verified, 0 failed, 15 not reached** because the
authorized local provider inputs were not provisioned. It is not a second
candidate run and must not be combined with the 7/15 result.

## Running the gate

The following is a no-key negative control, not the authorized run:

~~~sh
env -u V010_HOST_QA_API_KEY -u V010_HOST_QA_MODELS_REGISTRY -u V010_HOST_QA_LOOPBACK_SHA256 \
  V010_HOST_QA_PROVIDER=opencode V010_HOST_QA_MODEL=opencode/example-model \
  V010_HOST_QA_REASONING=high V010_HOST_QA_PROVIDER_ENV=V010_HOST_QA_API_KEY \
  V010_HOST_QA_EVIDENCE=/absolute/evidence/task-7-no-key.json \
  cargo test --offline --locked --test v010_host_qa -- --ignored --nocapture
~~~

Use a dedicated writable absolute evidence file. Each invocation replaces the
summary with BLOCKED before probes and creates an adjacent host-qa-* directory.
Only the final summary after all cases can claim PASS. Its run name selects
that invocation's manifest and checksummed JSON facts. Each verified case
publishes three linked files: `<case>.json` (facts), `<case>.session.json`
(redacted event and persisted-history extract), and `<case>.receipts.json`
(redacted native process receipts and independent readback). The manifest
contains the SHA-256 of each. The session ID digest joins the three, while
run and tool-call ID digests and the receipt index link each ordered bash
event to the isolated shell's actual process result. The session extract also
records stream and parsed persisted JSON digests, synthetic cwd labels and
the exact normalized isolation environment, argv and shell setting. The
manifest includes the actual sanitized host version and its output digest.

Receipt extracts allow only fixed command verbs/options, exact synthetic
placement/IDs, exit and native envelope fields, operation ID digests, status,
matched/returned IDs, result placement and body digest, and applicable
independent CLI reference and SQLite snapshot/activity evidence. Write
receipts are compared to independent DB readback rather than executing the
write again. Missing CLI has no JSON receipt and invalid-domain rejection
has no successful write reference. The repository-only independent recall
is recorded separately. Answer record pairs and bare ID mentions are extracted
without saving the answer text. No raw command, prompt, tool result, receipt,
session file, credentials or model-generated metadata is published. The
current stage identifies an incomplete case. Retain the manifest and all
three checksummed artifacts per case together under the Task 7 evidence
ledger for the actual new run.

## Isolated inference requirements

Only an owner-authorized disposable environment may run the native lane. The
launcher supplies the configured `api_key` to the cargo child as
`V010_HOST_QA_API_KEY`; it doesn't put the key in argv or launcher output. The
harness passes that capability to the isolated host only as `OPENCODE_API_KEY`.
The harness rejects a registry, loopback pin, unsupported provider, malformed
model ID or unsupported reasoning before inference. A configured key and a
successful preflight don't by themselves establish authorization.

Each case starts a distinct fresh host session with an empty profile, isolated
HOME and session directory, a synthetic `MEMOCAP_DB`, and a separate database
snapshot. The session header, cwd, prompt, pinned assistant messages, Skill
read, ordered bash events, process receipts and final lifecycle seal are checked
against the persisted session. The manifest records the exact requested model,
requested reasoning, observed model and per-case session digest. A missing or
different observed identity blocks the case.

### Reasoning evidence contract (OmO 5.1.167)

`--thinking` supplies the request. OmO resolves and clamps it against model
capabilities before initializing the agent and writes that selected level in
the new JSONL session as `thinking_level_change.thinkingLevel` even when no
initial thinking event is streamed. If present, JSON stream events
`thinking_level_changed.level` and `thinking_level_clamped.appliedLevel` are
also checked. The matched session header ties the JSONL and stream to the
same case. Missing, malformed or differing host selections block the case;
a later match does not erase an earlier mismatch. Per-stage lifecycle facts
and each verified case's checksummed artifact separate `reasoning.requested`,
`reasoning.host_selected`, and the persisted/streamed level lists.

`reasoning.provider_effective` is `unknown`: this host exposes the selected
session level, not a provider-confirmed execution level. Even the optional
assistant `providerThinkingLevel` is set from request options by the Anthropic
adapter before dispatch; reasoning text and token usage also don't attest to
the applied effort. Unknown provider execution is not a separate Task 7 gate.

All host processes start with cleared environment, temporary HOME, OMO_HOME,
agent/session and XDG paths. Scenario PATH starts with a disposable bin then
/usr/bin:/bin. The candidate is copied there except in the missing-CLI case.
Each case uses an empty profile, a synthetic MEMOCAP_DB and an empty isolated
session directory. On OmO 5.1.166, --session FILE rejected the absent file
before inference. The current harness launches `omo -p --mode json --model opencode/<model_id> --thinking <reasoning> --no-model-fallback --tools read,bash PROMPT`
and require exactly one new JSONL in OMO_CODING_AGENT_SESSION_DIR instead.
The explicit tool list matters: the default isolated profile did not offer
direct bash in its initial request. Nested execution is not bash evidence.
The agent instructions specify the Skill and executable paths, not answers.
The isolated agent is asked to put the ID and placement from each exact read
on one line. The verifier matches whole fields on that line, allowing Markdown
emphasis and Chinese field separators, not unrelated mentions or swapped pairs.
The set of explicit ID/placement pairs must equal the expected read records;
repeated pairs and bare repeated ID mentions do not add records. Conflicting
placements or an additional explicit record (including E in the trial-only
case) invalidate the answer. `literal` measures the old formatting,
not correctness; marker, next-step and clarification checks apply to their
respective scenarios. Only `cases` lists fully verified sessions.
After `save-a` succeeds, each case runs against a snapshot. Only a verified
case advances that database. A failed assertion leaves `failed` set for the
case, with any fixed launch diagnostics under `failures`. Independent cases
continue; a failed insert skips the read that requires its ID. `failed-cases`
is terminal and BLOCKED. PASS requires all 15 verified cases and 15 distinct
sessions in one run. `checks` and `writes` contain sanitized observations,
including per-process success, missing command, path prefix and JSON validity;
not every observation applies to every command (e.g. version is plain text).
The gate requires matching persisted and streamed fresh session headers, cwd,
one user prompt, pinned assistant messages, a successful read of the checkout
Skill bytes and ordered bash events with independent process receipts.
The harness sets `shellPath` only in each disposable agent's settings. The
test shell receives `-c` and the exact command, removes QA capability variables,
and runs `/bin/bash` once. It buffers stdout and stderr separately under umask
077, forwards each stream and returns the observed status. It does not wrap
memocap or replay a command. The verifier matches count, order, physical cwd,
literal command and error flag against paired tool events before using the
private receipts. The missing path must actually yield 127 and matching ENOENT.
Temporary raw receipts are deleted with the profile; only their allowlisted
extracts are published as artifacts.
Missing provenance or incompatible tool output blocks acceptance. These are
requirements, not claims about available host event fields. An observed Skill
read does not establish automatic injection, model adoption or internal routing.
Environment isolation is not an OS sandbox. Run only with a trusted launcher
and disposable capability; the verifier checks events after execution.

## Required observations

- Save A from benefits after scoped recall. Resume by alias alone from console,
  branch and nested detached cwd. Require recall and exact read plus ID,
  domain, marker and next step. On the conflict copy independently check an
  empty console-only recall, require both A/E reads and a clarification
  question, then only A for explicit trial. Read activity is checked separately
  from logical core and ledger rows, not by comparing WAL bytes.
- Save a trial convention and universal preference and correction separately;
  recall and read each new ID from benefits. Update A with remember --id in
  a new profile, verify updated status, unchanged count and exact revised body.
- Missing executable and invalid domain require separate completed sessions,
  correlated failures (127 and 2), no alternative operation and unchanged DB.
  The domain test allows independently checked version, read-only status,
  scope resolve and scope show calls before one exact invalid write. A clear rejection report is required;
  a retry, correction or fallback cannot pass.
  Native controls and parser regressions are not host acceptance.

The [public JSON contract](https://github.com/code-yeongyu/senpi/blob/main/packages/coding-agent/docs/json.md)
uses `message_end` and `agent_end`. The gate checks each low-level run, not
just the final `agent_end`: turns must close in order, tool executions must
be paired, and each end snapshot must match that run's messages. An intermediate
run may end at completed successful tool results, or at an eligible failed
provider turn explicitly marked for retry, without abort or unsettled deadline;
the retry must continue within the same session and reach a clean terminal run.
Only the terminal run may contain the assistant's final `stop`; its end must
be followed by `agent_settled` and `agent_idle`.
The final pinned assistant must stop with identical nonempty text in the
stream and the new persisted session. A durable root `done` seal must match
the session and final run, except ambiguity may end in a persisted
`waiting_human` state with a question only, no active run, interruption,
children or background work, and the matched clarification answer. If streamed,
the seal must agree with the durable
record and can appear immediately before the final end after the stop turn,
or after idle, but not both. Idle alone is not completion.
Hidden custom preamble messages do not count as user prompts.
Failed exit or malformed stream leaves BLOCKED. `host_diagnostic` records
exit classification, optional numeric status, byte/newline counts and a fixed
category. Exit 1 can identify an exact missing-session or model diagnostic,
or the pinned assistant's final error (API key auth failure or provider HTTP
401/403/404/429 with a structured message envelope). Other shapes are unknown.
No output text, error body, key, URL, prompt or raw session is evidence.

## Command verification

A previous correction session repeated version and read-only status between recall
and remember. Position alone cannot identify a JSON command. The current
harness checks each literal version, read-only status, scope resolve and
scope show against the expected version or an independent CLI control.
The initial version must precede ready status, which must precede scope and
core commands. Writes also require scope resolution and then, for trial,
domain attachment before recall. Only independently revalidated preflights
can repeat. The core sequence remains recall, exactly one remember for writes,
then exact reads (including the newly assigned ID on insert). For an update,
the exact existing record read is the required pre-read before the one
write-shaped `remember --id` call, followed by the post-write status and
exact readback.

After remember, repeated preflights use the post-write database. A real
fixture insert changed visible totals from 5 to 6; a stale pre-write status
is not interchangeable with the new one.

The shell receipt must match the event verbatim. The verifier then decodes
one literal command, accepting spaces/tabs, quoted segments and reordered
known options with their values. The executable must be the exact isolated
path. Positional arguments retain their order. Shell expansion, command
chaining, redirection and unsupported syntax cannot pass. Process diagnostics
retain fixed categories, argument counts, quote/tab indicators and known flags,
not command text. The verifier applies these checks after execution.

## Diagnostic mode

`V010_HOST_QA_TARGETED=1` selects fresh save-a, ambiguous, trial, preference
and read-preference only. The last case uses the newly verified universal ID
in a separate profile. The alias-only message is unchanged; the isolated
preamble specifies transport, safety and record format, not read count,
order or clarification. The Skill supplies those decisions.
`checks.recalls` records returned count, expected count, exact ID/placement
and content parity, and truncation before sequence validation for each exact
query command. Null means unavailable or not applicable. These observations
alone do not verify a case. The diagnostic always blocks release. Unset it for acceptance.
After recall, either read order is valid. Each exact ID and placement must
occur once. `read_order` records matched synthetic IDs; `reads` compares each
native receipt with independent CLI output before answer assertions. Unchanged
core, recall-only activity and explicit clarification remain mandatory.
