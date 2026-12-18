import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../", import.meta.url));
const fixtures = path.join(root, "tests/retrieval-evaluation");
const evaluate = path.join(root, "scripts/evaluate-cli.mjs");
const compare = path.join(root, "scripts/compare-cli.mjs");
const expectedFile = path.join(fixtures, "cli-08.expected.json");
const CASE_FIELDS = ["id", "status", "queryTerms", "candidates", "returned", "complete", "truncated", "selectorLeakage"];
const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");
const loadJson = (name) => JSON.parse(readFileSync(path.join(fixtures, name), "utf8"));
const frozen = loadJson("freeze.json");
const corpus = loadJson("corpus.json");
const tuningQueries = loadJson("tuning.queries.json");
const holdoutQueries = loadJson("holdout.queries.json");
const logicalIds = new Set(corpus.records.map((record) => record.id));
const expandedContent = (record) => record.content
  + (record.repeat ? record.repeat.text.repeat(record.repeat.count) : "")
  + (record.suffix ?? "");

function workspace(t) {
  const directory = mkdtempSync(path.join(tmpdir(), "memocap-cli-test-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  return directory;
}

function runNode(script, args, options = {}) {
  return spawnSync(process.execPath, [script, ...args], {
    cwd: root,
    encoding: "utf8",
    timeout: 30000,
    maxBuffer: 4 * 1024 * 1024,
    ...options,
  });
}

function fakeSource(behaviorPath, logPath) {
  return `#!${process.execPath}
const fs = require("node:fs");
const path = require("node:path");
const behaviorPath = ${JSON.stringify(behaviorPath)};
const logPath = ${JSON.stringify(logPath)};
const argv = process.argv.slice(2);
const env = process.env;
fs.appendFileSync(logPath, JSON.stringify({
  argv,
  cwd: process.cwd(),
  env: {
    HOME: env.HOME ?? null,
    MEMOCAP_HOME: env.MEMOCAP_HOME ?? null,
    MEMOCAP_DB: env.MEMOCAP_DB ?? null,
    MEMOCAP_DATA_DIR: env.MEMOCAP_DATA_DIR ?? null,
    XDG_CONFIG_HOME: env.XDG_CONFIG_HOME ?? null,
    GIT_DIR: env.GIT_DIR ?? null,
    GIT_WORK_TREE: env.GIT_WORK_TREE ?? null,
    MEMOCAP_ADDR: env.MEMOCAP_ADDR ?? null,
    MEMOCAP_URL: env.MEMOCAP_URL ?? null,
  },
}) + "\\n");
const behavior = fs.existsSync(behaviorPath) ? JSON.parse(fs.readFileSync(behaviorPath, "utf8")) : {};
const flag = (name) => { const index = argv.indexOf(name); return index < 0 ? undefined : argv[index + 1]; };
const command = argv[0];
const statePath = path.join(env.MEMOCAP_DATA_DIR, "fake-state.json");
const load = () => fs.existsSync(statePath) ? JSON.parse(fs.readFileSync(statePath, "utf8")) : { nextId: 1, memories: [] };
const save = (state) => fs.writeFileSync(statePath, JSON.stringify(state));
const base = { format_version: 1, package_version: "0.8.0", status: "ok", backend: "local", query_terms: [], matched_ids: [], returned_ids: [], results: [], truncated: false };
if (command === "recall") {
  if (behavior.exitStatus) {
    process.stderr.write("synthetic failure\\n");
    process.exit(behavior.exitStatus);
  }
  if (behavior.invalidJson) {
    process.stdout.write("{not json");
    process.exit(0);
  }
  const state = load();
  const prompt = argv[1];
  const universal = argv.includes("--universal");
  const limit = Number(flag("--limit"));
  const maxChars = Number(flag("--max-chars"));
  const tokens = prompt.toLowerCase().split(/\\s+/u).filter(Boolean);
  let memories = state.memories;
  if (universal && !behavior.leakUniversal) memories = memories.filter((memory) => memory.universal);
  const scored = memories
    .map((memory) => ({ memory, score: tokens.reduce((count, token) => count + (memory.content.toLowerCase().includes(token) ? 1 : 0), 0) }))
    .filter((entry) => entry.score > 0)
    .sort((left, right) => right.score - left.score || left.memory.id - right.memory.id)
    .map((entry) => entry.memory);
  const matched = scored.map((memory) => memory.id);
  const selected = scored.slice(0, limit);
  const returned = [];
  let remaining = maxChars;
  for (const memory of selected) {
    const chars = [...memory.content].length;
    if (chars > remaining) break;
    remaining -= chars;
    returned.push(memory);
  }
  const receipt = {
    ...base,
    status: returned.length ? "ok" : "empty",
    query_terms: prompt.split(/\\s+/u).map((term) => term.replaceAll('"', "")).filter(Boolean),
    matched_ids: behavior.unknownId ? [999] : matched,
    returned_ids: behavior.unknownId ? [999] : returned.map((memory) => memory.id),
    results: (behavior.unknownId ? [{ id: 999, content: "ghost", placement: "universal" }] : returned)
      .map((memory) => ({ memory: { id: memory.id, content: memory.content, placement: memory.placement } })),
    truncated: returned.length < matched.length,
  };
  if (behavior.omitMatchedIds) delete receipt.matched_ids;
  process.stdout.write(JSON.stringify(receipt));
  process.exit(0);
}
if (command === "remember") {
  const state = load();
  const content = argv[1];
  const repo = flag("--repo");
  const universal = argv.includes("--universal");
  const domain = flag("--domain");
  const topic = flag("--topic") ?? "";
  const id = state.nextId++;
  const placement = universal ? "universal" : domain ? "domain:" + domain : "repository:" + path.basename(repo);
  state.memories.push({ id, content, placement, universal, domain: domain ?? null, topic, repo: path.basename(repo) });
  save(state);
  process.stdout.write(JSON.stringify({
    ...base,
    operation: "remember",
    status: "inserted",
    matched_ids: [id],
    returned_ids: [id],
    results: [{ memory: { id, content, placement } }],
  }));
  process.exit(0);
}
if (command === "list") {
  const state = load();
  const placement = flag("--placement");
  const limit = Number(flag("--limit"));
  const memories = state.memories.filter((memory) => memory.placement === placement).slice(0, limit);
  let results = memories.map((memory) => ({ memory: { id: memory.id, content: memory.content, placement: memory.placement } }));
  if (behavior.corruptReadback && results.length) {
    results = results.map((entry, index) => index === 0
      ? { memory: { ...entry.memory, content: entry.memory.content + " corrupted" } } : entry);
  }
  if (behavior.unknownReadbackId && results.length) {
    results = results.map((entry, index) => index === 0
      ? { memory: { ...entry.memory, id: 999 } } : entry);
  }
  process.stdout.write(JSON.stringify({
    ...base,
    operation: "list",
    status: results.length ? "ok" : "empty",
    matched_ids: results.map((entry) => entry.memory.id),
    returned_ids: results.map((entry) => entry.memory.id),
    results,
  }));
  process.exit(0);
}
if (command === "status" || command === "scope") {
  process.stdout.write(JSON.stringify({ ...base, operation: command === "scope" ? "domain" : "status", status: "ok" }));
  process.exit(0);
}
process.stdout.write(JSON.stringify({ ...base, status: "failed" }));
process.exit(2);
`;
}

function installFake(directory, behavior = {}) {
  const behaviorPath = path.join(directory, "behavior.json");
  const logPath = path.join(directory, "invocations.jsonl");
  const binary = path.join(directory, "fake-memocap");
  writeFileSync(binary, fakeSource(behaviorPath, logPath));
  chmodSync(binary, 0o755);
  writeFileSync(behaviorPath, JSON.stringify(behavior));
  return {
    binary,
    behaviorPath,
    setBehavior: (next) => writeFileSync(behaviorPath, JSON.stringify(next)),
    invocations: () => existsSync(logPath)
      ? readFileSync(logPath, "utf8").trim().split("\n").filter(Boolean).map((line) => JSON.parse(line))
      : [],
  };
}

function baseReport() {
  return {
    formatVersion: 1,
    split: "tuning",
    queryMode: "raw",
    budget: { limit: 3, maxChars: 6000 },
    sourceCommit: "1111111111111111111111111111111111111111",
    binarySha256: "a".repeat(64),
    packageVersion: "0.8.0",
    fixtureFreeze: structuredClone(frozen),
    cases: [
      { id: "case-a", status: "ok", queryTerms: ["alpha"], candidates: ["x", "y"], returned: ["x", "y"], complete: ["x"], truncated: true, selectorLeakage: [] },
      { id: "case-b", status: "empty", queryTerms: ["beta"], candidates: [], returned: [], complete: [], truncated: false, selectorLeakage: [] },
      { id: "case-c", status: "ok", queryTerms: ["gamma"], candidates: ["x"], returned: ["x"], complete: ["x"], truncated: false, selectorLeakage: [] },
    ],
  };
}

function compareReports(directory, left, right) {
  const leftPath = path.join(directory, "left.json");
  const rightPath = path.join(directory, "right.json");
  writeFileSync(leftPath, typeof left === "string" ? left : JSON.stringify(left));
  writeFileSync(rightPath, typeof right === "string" ? right : JSON.stringify(right));
  return runNode(compare, [leftPath, rightPath]);
}

test("evaluator isolates the environment, seeds in corpus order, runs raw recalls, and reports logical cases", (t) => {
  const directory = workspace(t);
  const fake = installFake(directory);
  const output = path.join(directory, "report.json");
  const result = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", output], {
    env: {
      ...process.env,
      GIT_DIR: "/leak/git",
      GIT_WORK_TREE: "/leak/worktree",
      MEMOCAP_ADDR: "http://leak.invalid",
      MEMOCAP_URL: "http://leak.invalid",
      MEMOCAP_HOME: "/leak/memocap",
      XDG_CONFIG_HOME: "/leak/config",
    },
  });
  assert.equal(result.status, 0, `${result.stderr}\n${result.stdout}`);
  const report = JSON.parse(readFileSync(output, "utf8"));
  assert.equal(report.formatVersion, 1);
  assert.equal(report.split, "tuning");
  assert.equal(report.queryMode, "raw");
  assert.deepEqual(report.budget, { limit: 3, maxChars: 6000 });
  assert.deepEqual(report.fixtureFreeze, frozen);
  assert.equal(report.binarySha256, sha256(fake.binary));
  assert.equal(report.packageVersion, "0.8.0");
  assert.deepEqual(report.cases.map((row) => row.id), tuningQueries.map((query) => query.id));

  for (const row of report.cases) {
    assert.deepEqual(Object.keys(row).sort(), [...CASE_FIELDS].sort());
    assert.ok(Array.isArray(row.queryTerms));
    assert.ok(row.candidates === null || Array.isArray(row.candidates));
    assert.ok(Array.isArray(row.returned));
    assert.ok(Array.isArray(row.complete));
    assert.equal(typeof row.truncated, "boolean");
    assert.deepEqual(row.selectorLeakage, []);
    for (const field of ["candidates", "returned", "complete", "selectorLeakage"]) {
      if (row[field] === null) continue;
      for (const id of row[field]) assert.ok(logicalIds.has(id), `Non-logical ID in ${row.id}.${field}: ${id}`);
    }
    assert.ok(row.returned.every((id) => row.complete.includes(id)));
    assert.ok(row.returned.length <= 3);
  }
  const emptyCase = report.cases.find((row) => row.id === "t-noanswer");
  assert.equal(emptyCase.status, "empty");
  assert.deepEqual(emptyCase.returned, []);
  assert.ok(report.cases.filter((row) => row.id !== "t-noanswer").every((row) => row.status !== "failed"));

  const invocations = fake.invocations();
  const remembers = invocations.filter((entry) => entry.argv[0] === "remember");
  assert.equal(remembers.length, corpus.records.length);
  corpus.records.forEach((record, index) => {
    const argv = remembers[index].argv;
    assert.equal(argv[1], expandedContent(record), `Seed order/content mismatch for ${record.id}`);
    assert.ok(argv.includes("--force"));
    assert.equal(argv[argv.indexOf("--repo") + 1].split(path.sep).pop(), record.origin === "B" ? "B" : "A");
    assert.equal(argv.includes("--universal"), record.origin === "universal");
    assert.equal(argv.includes("--domain"), record.origin === "domain");
    if (record.topic) assert.equal(argv[argv.indexOf("--topic") + 1], record.topic);
  });

  const recalls = invocations.filter((entry) => entry.argv[0] === "recall");
  assert.equal(recalls.length, tuningQueries.length);
  tuningQueries.forEach((query, index) => {
    const entry = recalls[index];
    assert.deepEqual(entry.argv, [
      "recall", query.prompt, "--repo", path.join(entry.env.HOME, query.context),
      "--match", "any", "--limit", "3", "--max-chars", "6000", "--json",
    ], query.id);
  });

  const canonicalTmp = realpathSync(tmpdir());
  for (const entry of invocations) {
    assert.equal(entry.cwd, path.join(canonicalTmp, path.basename(entry.env.HOME)));
    assert.equal(entry.env.HOME, entry.env.MEMOCAP_HOME);
    assert.equal(entry.env.MEMOCAP_DB, path.join(entry.env.HOME, "fixture.db"));
    assert.equal(entry.env.MEMOCAP_DATA_DIR, path.join(entry.env.HOME, "data"));
    assert.equal(entry.env.XDG_CONFIG_HOME, path.join(entry.env.HOME, "config"));
    assert.equal(entry.env.GIT_DIR, null);
    assert.equal(entry.env.GIT_WORK_TREE, null);
    assert.equal(entry.env.MEMOCAP_ADDR, null);
    assert.equal(entry.env.MEMOCAP_URL, null);
    assert.notEqual(entry.env.HOME, process.env.HOME);
    assert.notEqual(entry.env.MEMOCAP_HOME, "/leak/memocap");
  }
  assert.equal(existsSync(invocations[0].env.HOME), false, "sandbox must be removed after evaluation");
});

test("missing candidate visibility is recorded as null", (t) => {
  const directory = workspace(t);
  const fake = installFake(directory, { omitMatchedIds: true });
  const output = path.join(directory, "report.json");
  const result = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", output]);
  assert.equal(result.status, 0, `${result.stderr}\n${result.stdout}`);
  const report = JSON.parse(readFileSync(output, "utf8"));
  assert.ok(report.cases.length > 0);
  assert.ok(report.cases.every((row) => row.candidates === null));
});

test("explicit universal selector is preserved and selector leakage fails the run", (t) => {
  const directory = workspace(t);
  const fake = installFake(directory);
  const output = path.join(directory, "all.json");
  const ok = runNode(evaluate, ["--binary", fake.binary, "--split", "all", "--output", output]);
  assert.equal(ok.status, 0, `${ok.stderr}\n${ok.stdout}`);
  const report = JSON.parse(readFileSync(output, "utf8"));
  assert.equal(report.split, "all");
  assert.deepEqual(report.cases.map((row) => row.id), [...tuningQueries, ...holdoutQueries].map((query) => query.id));
  const selectorQuery = holdoutQueries.find((query) => query.id === "h-origin-filter");
  const recalls = fake.invocations().filter((entry) => entry.argv[0] === "recall");
  const selectorIndex = [...tuningQueries, ...holdoutQueries].findIndex((query) => query.id === "h-origin-filter");
  const selectorInvocation = recalls[selectorIndex];
  assert.equal(selectorInvocation.argv[1], selectorQuery.prompt);
  assert.ok(selectorInvocation.argv.includes("--universal"));
  assert.ok(!selectorInvocation.argv.includes("--targets-json"));
  const betaInvocation = recalls.find((entry) => entry.argv[1] === selectorQuery.prompt && entry !== selectorInvocation);
  assert.ok(!betaInvocation.argv.includes("--universal"));
  const selectorRow = report.cases.find((row) => row.id === "h-origin-filter");
  assert.deepEqual(selectorRow.selectorLeakage, []);
  for (const id of [...selectorRow.returned, ...(selectorRow.candidates ?? [])]) {
    assert.equal(corpus.records.find((record) => record.id === id).origin, "universal");
  }

  fake.setBehavior({ leakUniversal: true });
  const leakOutput = path.join(directory, "leak.json");
  const leak = runNode(evaluate, ["--binary", fake.binary, "--split", "all", "--output", leakOutput]);
  assert.notEqual(leak.status, 0);
  assert.match(`${leak.stderr}\n${leak.stdout}`, /h-origin-filter/);
  assert.match(`${leak.stderr}\n${leak.stdout}`, /selector leakage/);
  assert.match(`${leak.stderr}\n${leak.stdout}`, /alpha-conflict/);
  assert.equal(existsSync(leakOutput), false);
});

test("unknown IDs, failing exits and malformed receipts name the case and exit status", (t) => {
  const directory = workspace(t);
  const fake = installFake(directory);

  fake.setBehavior({ unknownId: true });
  const unknown = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", path.join(directory, "unknown.json")]);
  assert.notEqual(unknown.status, 0);
  assert.match(`${unknown.stderr}\n${unknown.stdout}`, /t-issue/);
  assert.match(`${unknown.stderr}\n${unknown.stdout}`, /999/);

  fake.setBehavior({ exitStatus: 7 });
  const failed = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", path.join(directory, "exit.json")]);
  assert.notEqual(failed.status, 0);
  assert.match(`${failed.stderr}\n${failed.stdout}`, /t-issue/);
  assert.match(`${failed.stderr}\n${failed.stdout}`, /7/);

  fake.setBehavior({ invalidJson: true });
  const malformed = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", path.join(directory, "json.json")]);
  assert.notEqual(malformed.status, 0);
  assert.match(`${malformed.stderr}\n${malformed.stdout}`, /t-issue/);
  assert.match(`${malformed.stderr}\n${malformed.stdout}`, /JSON/i);
});

test("seed readback mismatches and unknown readback IDs fail", (t) => {
  const directory = workspace(t);
  const fake = installFake(directory, { corruptReadback: true });
  const mismatch = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", path.join(directory, "mismatch.json")]);
  assert.notEqual(mismatch.status, 0);
  assert.match(`${mismatch.stderr}\n${mismatch.stdout}`, /Seed readback/);
  assert.match(`${mismatch.stderr}\n${mismatch.stdout}`, /issue-route/);

  fake.setBehavior({ unknownReadbackId: true });
  const unknown = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", path.join(directory, "unknown-readback.json")]);
  assert.notEqual(unknown.status, 0);
  assert.match(`${unknown.stderr}\n${unknown.stdout}`, /unknown memory ID/i);
  assert.match(`${unknown.stderr}\n${unknown.stdout}`, /999/);
});

test("a missing binary fails without producing output and an existing output is not overwritten", (t) => {
  const directory = workspace(t);
  const missingOutput = path.join(directory, "missing.json");
  const missing = runNode(evaluate, ["--binary", path.join(directory, "absent-binary"), "--split", "tuning", "--output", missingOutput]);
  assert.notEqual(missing.status, 0);
  assert.equal(existsSync(missingOutput), false);
  assert.match(`${missing.stderr}\n${missing.stdout}`, /absent-binary|ENOENT/);

  const fake = installFake(directory);
  const staleOutput = path.join(directory, "stale.json");
  writeFileSync(staleOutput, "stale\n");
  const stale = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", staleOutput]);
  assert.notEqual(stale.status, 0);
  assert.equal(readFileSync(staleOutput, "utf8"), "stale\n");
  assert.match(`${stale.stderr}\n${stale.stdout}`, /EEXIST|exists/);
});

test("evaluator cleans only its own temporary sandbox on success and failure", (t) => {
  const directory = workspace(t);
  const tempRoot = path.join(directory, "tmp");
  spawnSync("mkdir", [tempRoot]);
  writeFileSync(path.join(tempRoot, "keep.txt"), "keep\n");
  const fake = installFake(directory);
  const success = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", path.join(directory, "ok.json")], {
    env: { ...process.env, TMPDIR: tempRoot },
  });
  assert.equal(success.status, 0, `${success.stderr}\n${success.stdout}`);
  assert.deepEqual(readdirSync(tempRoot), ["keep.txt"]);

  fake.setBehavior({ exitStatus: 9 });
  const failure = runNode(evaluate, ["--binary", fake.binary, "--split", "tuning", "--output", path.join(directory, "fail.json")], {
    env: { ...process.env, TMPDIR: tempRoot },
  });
  assert.notEqual(failure.status, 0);
  assert.deepEqual(readdirSync(tempRoot), ["keep.txt"]);
  assert.equal(readFileSync(path.join(tempRoot, "keep.txt"), "utf8"), "keep\n");
});

test("help and invalid split are handled before touching the binary", () => {
  const help = runNode(evaluate, ["--help"]);
  assert.equal(help.status, 0);
  assert.match(help.stdout, /--binary/);
  const split = runNode(evaluate, ["--binary", "/missing/binary", "--split", "invalid"]);
  assert.notEqual(split.status, 0);
  assert.match(`${split.stderr}\n${split.stdout}`, /Invalid split/);
});

test("retired evaluator options and fixed-budget overrides fail before launching the binary", (t) => {
  const directory = workspace(t);
  const fake = installFake(directory);
  const output = path.join(directory, "report.json");
  for (const [option, value] of [
    ["--protocol", path.join(directory, "missing-protocol.mjs")],
    ["--query-mode", "plugin"],
    ["--recall-args", "not-json"],
    ["--recall-args", '["--limit=1","--max-chars","1"]'],
    ["--limit", "1"],
    ["--max-chars", "1"],
  ]) {
    const input = `${option} ${value}`;
    const result = runNode(evaluate, ["--binary", fake.binary, "--output", output, option, value]);
    assert.ifError(result.error);
    assert.equal(result.signal, null, input);
    assert.notEqual(result.status, 0, input);
    assert.match(result.stderr, new RegExp(`Unknown option '${option}'`), input);
    assert.deepEqual(fake.invocations(), [], input);
    assert.equal(existsSync(output), false, input);
  }
});

test("comparator accepts identical logical cases while ignoring generation and traceability differences", (t) => {
  const directory = workspace(t);
  const left = baseReport();
  const right = baseReport();
  right.sourceCommit = "2222222222222222222222222222222222222222";
  right.binarySha256 = "b".repeat(64);
  right.packageVersion = "0.9.0";
  delete right.sourceCommit;
  right.binary = "/tmp/some/other/binary";
  right.measuredAt = "2026-12-17T00:00:00.000Z";
  right.runtime = "v24.24.0";
  right.platform = "darwin/arm64";
  const result = compareReports(directory, left, right);
  assert.equal(result.status, 0, `${result.stderr}\n${result.stdout}`);
  assert.match(result.stdout, /3/);
});

test("comparator rejects a swapped ranking and prints case, field and values", (t) => {
  const directory = workspace(t);
  const left = baseReport();
  const right = baseReport();
  right.cases[0].returned = ["y", "x"];
  const result = compareReports(directory, left, right);
  assert.notEqual(result.status, 0);
  const output = `${result.stdout}\n${result.stderr}`;
  assert.match(output, /case-a/);
  assert.match(output, /returned/);
  assert.match(output, /\["x","y"\]/);
  assert.match(output, /\["y","x"\]/);
});

test("comparator rejects changed truncation", (t) => {
  const directory = workspace(t);
  const left = baseReport();
  const right = baseReport();
  right.cases[0].truncated = false;
  const flipped = compareReports(directory, left, right);
  assert.notEqual(flipped.status, 0);
  assert.match(`${flipped.stdout}\n${flipped.stderr}`, /case-a/);
  assert.match(`${flipped.stdout}\n${flipped.stderr}`, /truncated/);
  assert.match(`${flipped.stdout}\n${flipped.stderr}`, /true/);
  assert.match(`${flipped.stdout}\n${flipped.stderr}`, /false/);

  const truncatedRight = baseReport();
  truncatedRight.cases[0].returned = ["x"];
  const truncated = compareReports(directory, left, truncatedRight);
  assert.notEqual(truncated.status, 0);
  assert.match(`${truncated.stdout}\n${truncated.stderr}`, /case-a/);
  assert.match(`${truncated.stdout}\n${truncated.stderr}`, /returned/);
});

test("comparator rejects a missing empty-result case", (t) => {
  const directory = workspace(t);
  const left = baseReport();
  const right = baseReport();
  right.cases = right.cases.filter((row) => row.id !== "case-b");
  const result = compareReports(directory, left, right);
  assert.notEqual(result.status, 0);
  assert.match(`${result.stdout}\n${result.stderr}`, /case-b/);
  assert.match(`${result.stdout}\n${result.stderr}`, /missing/i);
});

test("comparator rejects duplicate case IDs", (t) => {
  const directory = workspace(t);
  const left = baseReport();
  const right = baseReport();
  right.cases.push(structuredClone(right.cases[0]));
  const result = compareReports(directory, left, right);
  assert.notEqual(result.status, 0);
  assert.match(`${result.stdout}\n${result.stderr}`, /duplicate/i);
  assert.match(`${result.stdout}\n${result.stderr}`, /case-a/);
});

test("comparator rejects different format, split, query mode, budget and corpus", (t) => {
  const directory = workspace(t);
  const left = baseReport();
  const mutations = {
    formatVersion: (report) => { report.formatVersion = 2; },
    split: (report) => { report.split = "holdout"; },
    queryMode: (report) => { report.queryMode = "plugin"; },
    budgetLimit: (report) => { report.budget.limit = 2; },
    budgetChars: (report) => { report.budget.maxChars = 5999; },
    corpus: (report) => { report.fixtureFreeze.sha256["corpus.json"] = "0".repeat(64); },
  };
  for (const [name, mutate] of Object.entries(mutations)) {
    const right = baseReport();
    mutate(right);
    const result = compareReports(directory, left, right);
    assert.notEqual(result.status, 0, `Mutation ${name} should be rejected`);
    const output = `${result.stdout}\n${result.stderr}`;
    assert.ok(/formatVersion|split|queryMode|budget|fixtureFreeze|corpus/i.test(output), `${name}: ${output}`);
  }
});

test("comparator rejects malformed reports and missing case fields", (t) => {
  const directory = workspace(t);
  const left = baseReport();
  const invalidJson = compareReports(directory, JSON.stringify(left), "{not json");
  assert.notEqual(invalidJson.status, 0);
  assert.match(`${invalidJson.stderr}\n${invalidJson.stdout}`, /JSON/i);

  const missingField = baseReport();
  delete missingField.cases[1].returned;
  const missing = compareReports(directory, left, missingField);
  assert.notEqual(missing.status, 0);
  assert.match(`${missing.stderr}\n${missing.stdout}`, /returned/);

  const wrongType = baseReport();
  wrongType.cases[1].truncated = "false";
  const typed = compareReports(directory, left, wrongType);
  assert.notEqual(typed.status, 0);
  assert.match(`${typed.stderr}\n${typed.stdout}`, /truncated/);

  const missingFile = runNode(compare, [path.join(directory, "absent.json"), path.join(directory, "right.json")]);
  assert.notEqual(missingFile.status, 0);
  assert.match(`${missingFile.stderr}\n${missingFile.stdout}`, /absent\.json|ENOENT/);

  const wrongArgs = runNode(compare, ["only-one.json"]);
  assert.notEqual(wrongArgs.status, 0);
});

test("frozen 0.8 expected baseline stores only logical case data and is accepted by the comparator", (t) => {
  assert.ok(existsSync(expectedFile), "cli-08.expected.json must exist");
  const text = readFileSync(expectedFile, "utf8");
  const expected = JSON.parse(text);
  assert.equal(expected.formatVersion, 1);
  assert.equal(expected.split, "tuning");
  assert.equal(expected.queryMode, "raw");
  assert.deepEqual(expected.budget, { limit: 3, maxChars: 6000 });
  assert.equal(expected.sourceCommit, "ad9b6a9d6ff27799fc6ec15a063916dafdfa0ecf");
  assert.equal(expected.binarySha256, "f5f9cab7e1bab8530f5059546eb1ff9a086a22eae1f47cfef277b6b47e4f629a");
  assert.equal(expected.packageVersion, "0.8.0");
  assert.deepEqual(expected.fixtureFreeze, frozen);
  assert.deepEqual(expected.cases.map((row) => row.id), tuningQueries.map((query) => query.id));
  for (const row of expected.cases) {
    assert.deepEqual(Object.keys(row).sort(), [...CASE_FIELDS].sort());
    assert.ok(["ok", "empty"].includes(row.status));
    assert.ok(Array.isArray(row.queryTerms) && row.queryTerms.every((term) => typeof term === "string"));
    assert.ok(row.candidates === null || (Array.isArray(row.candidates) && row.candidates.every((id) => logicalIds.has(id))));
    assert.ok(Array.isArray(row.returned) && row.returned.every((id) => logicalIds.has(id)));
    assert.ok(Array.isArray(row.complete) && row.complete.every((id) => logicalIds.has(id)));
    assert.equal(typeof row.truncated, "boolean");
    assert.deepEqual(row.selectorLeakage, []);
  }
  assert.ok(!/\/tmp\/|\/var\/folders\/|measuredAt|operation_id|elapsed_ms|started_at/.test(text));

  const directory = workspace(t);
  const rerun = structuredClone(expected);
  rerun.binarySha256 = "c".repeat(64);
  rerun.packageVersion = "0.9.0";
  rerun.sourceCommit = "3333333333333333333333333333333333333333";
  const result = compareReports(directory, expected, rerun);
  assert.equal(result.status, 0, `${result.stderr}\n${result.stdout}`);
});
