import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const fixtures = path.join(root, "tests/retrieval-evaluation");
const { values } = parseArgs({options:{
  binary:{type:"string", default:path.join(root, "target/debug/memocap")},
  split:{type:"string", default:"tuning"},
  output:{type:"string"},
  help:{type:"boolean"},
}});
if (values.help) {
  console.log("node scripts/evaluate-cli.mjs [--binary PATH] [--split tuning|holdout|all] [--output REPORT.json]");
  process.exit(0);
}
assert.ok(["tuning", "holdout", "all"].includes(values.split), "Invalid split");
const binary = path.resolve(values.binary);
const digest = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");
const load = (name) => JSON.parse(readFileSync(path.join(fixtures, name), "utf8"));
const frozen = load("freeze.json");
for (const [name, hash] of Object.entries(frozen.sha256)) {
  assert.equal(digest(path.join(fixtures, name)), hash, `Frozen fixture changed: ${name}`);
}
const binarySha256 = digest(binary);
const records = load("corpus.json").records.map((record) => ({...record,
  content:record.content + (record.repeat ? record.repeat.text.repeat(record.repeat.count) : "") + (record.suffix ?? ""),
}));
assert.equal(new Set(records.map((record) => record.id)).size, records.length);
const recordsById = new Map(records.map((record) => [record.id, record]));
const splits = values.split === "all" ? ["tuning", "holdout"] : [values.split];
const cases = splits.flatMap((split) => {
  const expectations = load(`${split}.expected.json`);
  const queries = load(`${split}.queries.json`);
  assert.deepEqual(Object.keys(expectations).sort(), queries.map((query) => query.id).sort());
  return queries.map((query) => ({...query, split, expected:expectations[query.id]}));
});
for (const query of cases) {
  assert.ok(["A", "B"].includes(query.context));
  assert.ok(query.selector === undefined || JSON.stringify(query.selector) === '["--universal"]');
  for (const id of [...query.expected.expectedIDs, ...(query.expected.forbiddenIDs ?? [])]) {
    assert.ok(recordsById.has(id), `Unknown fixture ID: ${id}`);
  }
}

const sandbox = mkdtempSync(path.join(tmpdir(), "memocap-cli-"));
const env = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
  !key.startsWith("MEMOCAP_") && !key.startsWith("GIT_") && !["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"].includes(key)));
Object.assign(env, {HOME:sandbox, MEMOCAP_HOME:sandbox, MEMOCAP_DB:path.join(sandbox, "fixture.db"),
  MEMOCAP_DATA_DIR:path.join(sandbox, "data"), XDG_CONFIG_HOME:path.join(sandbox, "config"),
  XDG_DATA_HOME:path.join(sandbox, "data"), XDG_CACHE_HOME:path.join(sandbox, "cache")});
for (const directory of ["A", "B", "config", "data", "cache"]) mkdirSync(path.join(sandbox, directory));

function cli(argv, label) {
  const prefix = label ? `${label}: ` : "";
  const result = spawnSync(binary, [...argv, "--json"], {cwd:sandbox, env, encoding:"utf8", timeout:30000, maxBuffer:4 * 1024 * 1024});
  if (result.error) throw new Error(`${prefix}CLI invocation failed: ${result.error.message}`);
  if (result.status !== 0) {
    throw new Error(`${prefix}CLI exited with status ${result.status}: ${JSON.stringify(argv)}\n${result.stderr}\n${result.stdout}`);
  }
  let receipt;
  try {
    receipt = JSON.parse(result.stdout);
  } catch (error) {
    throw new Error(`${prefix}CLI returned invalid JSON (exit ${result.status}): ${error.message}\n${result.stdout}`);
  }
  if (!receipt || typeof receipt !== "object" || Array.isArray(receipt)) {
    throw new Error(`${prefix}CLI returned a non-object receipt`);
  }
  if (!["ok", "empty", "inserted"].includes(receipt.status)) {
    throw new Error(`${prefix}CLI returned unexpected status ${JSON.stringify(receipt.status)}: ${result.stdout}`);
  }
  if (receipt.backend !== "local") {
    throw new Error(`${prefix}CLI returned unexpected backend ${JSON.stringify(receipt.backend)}: ${result.stdout}`);
  }
  return receipt;
}

try {
  cli(["scope", "domain", "create", "synthetic-ops", "--repo", path.join(sandbox, "A")], "Domain create");
  for (const name of ["A", "B"]) {
    cli(["scope", "domain", "attach", "synthetic-ops", "--repo", path.join(sandbox, name)], "Domain attach");
  }

  const ids = new Map();
  const placements = new Map();
  for (const record of records) {
    const selector = record.origin === "universal" ? ["--universal"]
      : record.origin === "domain" ? ["--domain", "synthetic-ops"] : [];
    const args = ["remember", record.content, "--force", "--repo", path.join(sandbox, record.origin === "B" ? "B" : "A"), ...selector];
    if (record.topic) args.push("--topic", record.topic);
    const receipt = cli(args, `Seed ${record.id}`);
    if (!Array.isArray(receipt.returned_ids) || receipt.returned_ids.length !== 1) {
      throw new Error(`Seed ${record.id}: remember returned ${JSON.stringify(receipt.returned_ids)} IDs`);
    }
    const realId = receipt.returned_ids[0];
    if (ids.has(realId)) throw new Error(`Seed ${record.id}: duplicate real memory ID ${realId}`);
    if (!receipt.results?.[0]?.memory || typeof receipt.results[0].memory.placement !== "string") {
      throw new Error(`Seed ${record.id}: remember receipt is missing the stored memory placement`);
    }
    ids.set(realId, record.id);
    placements.set(record.id, receipt.results[0].memory.placement);
  }

  const logical = (id, label) => {
    if (!ids.has(id)) throw new Error(`${label}: unknown memory ID ${id} (not seen during seed)`);
    return ids.get(id);
  };
  for (const placement of new Set(placements.values())) {
    const label = `Seed readback ${placement}`;
    const readback = cli(["list", "--placement", placement, "--limit", "100", "--repo", path.join(sandbox, "A")], label);
    if (!Array.isArray(readback.results)) throw new Error(`${label}: list receipt is missing results`);
    const seen = new Set();
    for (const entry of readback.results) {
      const memory = entry?.memory;
      if (!memory || typeof memory !== "object") throw new Error(`${label}: list result is missing memory`);
      const recordId = logical(memory.id, label);
      const record = recordsById.get(recordId);
      if (memory.placement !== placement) {
        throw new Error(`${label}: placement mismatch for ${recordId}: ${JSON.stringify(memory.placement)}`);
      }
      if (memory.content !== record.content) {
        throw new Error(`Seed readback mismatch: ${recordId}`);
      }
      seen.add(recordId);
    }
    for (const record of records.filter((item) => placements.get(item.id) === placement)) {
      if (!seen.has(record.id)) throw new Error(`Seed readback missing: ${record.id}`);
    }
  }

  const rows = cases.map((query) => {
    const label = `Case ${query.id}`;
    const receipt = cli(["recall", query.prompt, "--repo", path.join(sandbox, query.context),
      "--match", "any", "--limit", "3", "--max-chars", "6000", ...(query.selector ?? [])], label);
    if (!["ok", "empty"].includes(receipt.status)) {
      throw new Error(`${label}: recall returned unexpected status ${JSON.stringify(receipt.status)}`);
    }
    if (!Array.isArray(receipt.query_terms) || !receipt.query_terms.every((term) => typeof term === "string")) {
      throw new Error(`${label}: malformed receipt: query_terms must be an array of strings`);
    }
    if (!Array.isArray(receipt.returned_ids)) {
      throw new Error(`${label}: malformed receipt: returned_ids must be an array`);
    }
    if (receipt.matched_ids !== undefined && !Array.isArray(receipt.matched_ids)) {
      throw new Error(`${label}: malformed receipt: matched_ids must be an array when present`);
    }
    if (receipt.results !== undefined && !Array.isArray(receipt.results)) {
      throw new Error(`${label}: malformed receipt: results must be an array when present`);
    }
    if (typeof receipt.truncated !== "boolean") {
      throw new Error(`${label}: malformed receipt: truncated must be a boolean`);
    }
    const candidates = Array.isArray(receipt.matched_ids)
      ? receipt.matched_ids.map((id) => logical(id, `${label} matched_ids`)) : null;
    const returned = receipt.returned_ids.map((id) => logical(id, `${label} returned_ids`));
    const returnedSet = new Set(returned);
    const complete = [];
    for (const entry of receipt.results ?? []) {
      const memory = entry?.memory;
      if (!memory || typeof memory !== "object") throw new Error(`${label}: malformed receipt: result is missing memory`);
      const recordId = logical(memory.id, `${label} results`);
      if (!returnedSet.has(recordId) || complete.includes(recordId)) continue;
      if (memory.content === recordsById.get(recordId).content) complete.push(recordId);
    }
    const selectorLeakage = query.selector
      ? returned.filter((id) => recordsById.get(id).origin !== "universal") : [];
    if (selectorLeakage.length) {
      throw new Error(`${label}: selector leakage: ${selectorLeakage.join(", ")}`);
    }
    return {
      id:query.id,
      status:receipt.status,
      queryTerms:receipt.query_terms,
      candidates,
      returned,
      complete,
      truncated:receipt.truncated,
      selectorLeakage,
    };
  });

  const packageVersion = cli(["status", "--read-only", "--repo", path.join(sandbox, "A")], "Status").package_version;
  if (typeof packageVersion !== "string") throw new Error("Status receipt is missing package_version");
  const report = {
    formatVersion:1,
    split:values.split,
    queryMode:"raw",
    budget:{limit:3, maxChars:6000},
    binarySha256,
    packageVersion,
    fixtureFreeze:frozen,
    binary,
    measuredAt:new Date().toISOString(),
    runtime:process.version,
    platform:`${process.platform}/${process.arch}`,
    cases:rows,
  };
  const output = `${JSON.stringify(report, null, 2)}\n`;
  if (values.output) writeFileSync(path.resolve(values.output), output, {flag:"wx"});
  else process.stdout.write(output);
} finally {
  rmSync(sandbox, {recursive:true, force:true});
}
