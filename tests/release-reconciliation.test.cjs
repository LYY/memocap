"use strict";

const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");

const assets = [
  "memocap-x86_64-unknown-linux-gnu",
  "memocap-aarch64-apple-darwin",
];
const tag = "v0.9.0";
const tagSha = "0123456789012345678901234567890123456789";
const workflow = fs
  .readFileSync(path.resolve(__dirname, "../.github/workflows/release.yml"), "utf8")
  .replace(/\r\n/g, "\n");

function publicationScript() {
  const marker = "      - name: Publish verified GitHub Release assets\n";
  const start = workflow.indexOf(marker);
  assert.notEqual(start, -1, "missing release publication step");
  const end = workflow.indexOf("\n      - ", start + marker.length);
  const step = workflow.slice(start, end === -1 ? undefined : end);
  const run = step.indexOf("        run: |\n");
  assert.notEqual(run, -1, "missing release publication script");
  return step
    .slice(run + "        run: |\n".length)
    .split("\n")
    .filter((line) => line.startsWith("          "))
    .map((line) => line.slice(10))
    .join("\n");
}

function expectedNames() {
  return assets.flatMap((asset) => [asset, `${asset}.sha256`]).sort();
}

function writeAsset(directory, name, content = `fixture:${name}`) {
  const binary = Buffer.from(content);
  fs.writeFileSync(path.join(directory, name), binary);
  const digest = crypto.createHash("sha256").update(binary).digest("hex");
  fs.writeFileSync(path.join(directory, `${name}.sha256`), `${digest}  ${name}\n`);
}

function releaseEntry(tagName, { draft = false, prerelease = false, assetNames = [] } = {}) {
  return {
    tag_name: tagName,
    draft,
    prerelease,
    assets: assetNames.map((name) => ({ name })),
  };
}

function writeGhStub(bin) {
  fs.writeFileSync(
    path.join(bin, "gh.cjs"),
    `"use strict";
const fs = require("node:fs");
const path = require("node:path");
const args = process.argv.slice(2);
const statePath = process.env.FAKE_GH_STATE;
const remote = process.env.FAKE_GH_ASSETS;
const log = process.env.FAKE_GH_LOG;
const state = () => JSON.parse(fs.readFileSync(statePath, "utf8"));
const save = (value) => fs.writeFileSync(statePath, JSON.stringify(value));
const record = () => fs.appendFileSync(log, args.join(" ") + "\\n");
const release = () => {
  const current = state();
  return {
    tagName: current.releaseTag || process.env.TAG,
    isDraft: Boolean(current.draft),
    isPrerelease: Boolean(current.prerelease),
    assets: current.assetNames.slice().sort().map((name) => ({ name })),
  };
};
const apiRelease = () => {
  const current = state();
  return {
    tag_name: process.env.TAG,
    draft: Boolean(current.draft),
    prerelease: Boolean(current.prerelease),
    assets: current.assetNames.slice().sort().map((name) => ({ name })),
  };
};
const copySources = (current) => {
  const end = args.indexOf("--repo");
  const names = [];
  for (const source of args.slice(3, end)) {
    const name = path.basename(source);
    if (current.assetNames.includes(name)) process.exit(4);
    fs.copyFileSync(source, path.join(remote, name));
    current.assetNames.push(name);
    names.push(name);
  }
  return names;
};
record();
if (args[0] === "api") {
  const current = state();
  const endpoint = args[args.length - 1];
  if (endpoint === "repos/" + process.env.GITHUB_REPOSITORY) {
    current.repoReads = (current.repoReads || 0) + 1;
    save(current);
    if (current.repoReadFailure === "auth-masked-not-found") {
      process.stderr.write("gh: Not Found (HTTP 404)\\n");
      process.stdout.write(JSON.stringify({ message: "Not Found", status: "404" }));
      process.exit(1);
    }
    if (current.repoReadFailure === "failed") {
      process.stderr.write("gh: Service Unavailable (HTTP 503)\\n");
      process.exit(1);
    }
    if (current.repoReadFailure === "malformed") {
      process.stdout.write("not-json");
      process.exit(0);
    }
    if (current.repoReadFailure === "wrong-name") {
      process.stdout.write(JSON.stringify({ full_name: "OTHER/repository", permissions: { push: true } }));
      process.exit(0);
    }
    process.stdout.write(JSON.stringify({ full_name: process.env.GITHUB_REPOSITORY, permissions: current.permissions }));
    process.exit(0);
  }
  if (endpoint === "repos/" + process.env.GITHUB_REPOSITORY + "/releases/generate-notes") {
    if (args.slice(1, -1).join(" ") !== "--method POST -f tag_name=" + process.env.TAG) process.exit(2);
    if (current.probeDenied) {
      process.stderr.write("gh: Forbidden (HTTP 403)\\n");
      process.exit(1);
    }
    process.stdout.write(JSON.stringify({ name: process.env.TAG, body: "Generated notes" }));
    process.exit(0);
  }
  if (endpoint === "repos/" + process.env.GITHUB_REPOSITORY + "/releases?per_page=100") {
    current.releaseListReads = (current.releaseListReads || 0) + 1;
    save(current);
    if (!args.includes("--paginate") || !args.includes("--slurp")) {
      process.stderr.write("gh: release listing requires --paginate --slurp\\n");
      process.exit(1);
    }
    if (current.releaseListFailure === "auth-masked-not-found") {
      process.stdout.write(JSON.stringify({ message: "Not Found", status: "404" }));
      process.stderr.write("gh: Not Found (HTTP 404)\\n");
      process.exit(1);
    }
    if (current.releaseListFailure === "failed") {
      process.stderr.write("gh: Internal Server Error (HTTP 500)\\n");
      process.exit(1);
    }
    if (current.releaseListFailure === "partial") {
      process.stdout.write("[[");
      process.stderr.write("gh: Bad Gateway (HTTP 502)\\n");
      process.exit(1);
    }
    if (current.releaseListFailure === "malformed") {
      process.stdout.write("not-json");
      process.exit(0);
    }
    if (current.releaseListFailure === "empty") {
      process.exit(0);
    }
    if (current.releaseListFailure === "wrong-shape") {
      process.stdout.write(JSON.stringify({ releases: [] }));
      process.exit(0);
    }
    if (current.releaseListFailure === "malformed-entry") {
      process.stdout.write(JSON.stringify([[{ name: "missing-tag" }]]));
      process.exit(0);
    }
    const pages = current.releasePages || (current.exists ? [[apiRelease()]] : [[]]);
    process.stdout.write(JSON.stringify(pages));
    process.exit(0);
  }
  const tagPath = "/git/ref/tags/" + process.env.TAG;
  if (endpoint.endsWith(tagPath)) {
    current.tagReads = (current.tagReads || 0) + 1;
    save(current);
    const drifted = current.driftAfterFirstTagRead && current.tagReads >= 2;
    const sha = drifted ? "f".repeat(40) : current.commitSha;
    if (current.tagType === "tag") {
      process.stdout.write(JSON.stringify({ object: { type: "tag", sha: current.tagObjectSha } }));
    } else {
      process.stdout.write(JSON.stringify({ object: { type: "commit", sha } }));
    }
    process.exit(0);
  }
  if (endpoint.endsWith("/git/tags/" + current.tagObjectSha)) {
    process.stdout.write(JSON.stringify({ object: { type: "commit", sha: current.commitSha } }));
    process.exit(0);
  }
  process.exit(1);
}
if (args[0] !== "release") process.exit(1);
if (args[1] === "view") {
  if (!state().exists) process.exit(1);
  process.stdout.write(JSON.stringify(release()));
  process.exit(0);
}
if (args[1] === "create") {
  const current = state();
  if (current.exists || !args.includes("--verify-tag") || !args.includes("--generate-notes")) process.exit(2);
  if (args[args.indexOf("--target") + 1] !== process.env.TAG_SHA) process.exit(2);
  if (args[args.indexOf("--title") + 1] !== process.env.TAG) process.exit(2);
  const names = copySources(current);
  current.exists = true;
  current.writes.push({ type: "create", names: names.sort() });
  save(current);
  process.exit(0);
}
if (args[1] === "upload") {
  const current = state();
  if (!current.exists || args.includes("--clobber")) process.exit(3);
  const names = copySources(current);
  current.writes.push({ type: "upload", names: names.sort() });
  save(current);
  process.exit(0);
}
if (args[1] === "download") {
  const directory = args[args.indexOf("--dir") + 1];
  const current = state();
  current.downloads = (current.downloads || 0) + 1;
  for (const name of current.assetNames) {
    const source = path.join(remote, name);
    if (!fs.existsSync(source)) process.exit(5);
    fs.copyFileSync(source, path.join(directory, name));
  }
  if (current.corruptDownload === current.downloads) {
    const target = current.assetNames.find((name) => !name.endsWith(".sha256")) || current.assetNames[0];
    fs.appendFileSync(path.join(directory, target), "corrupt");
  }
  save(current);
  process.exit(0);
}
process.exit(1);
`,
    { mode: 0o755 },
  );
  fs.writeFileSync(
    path.join(bin, "gh"),
    '#!/usr/bin/env bash\nargs=("$@")\nif command -v cygpath >/dev/null 2>&1; then\n  for variable in FAKE_GH_ASSETS FAKE_GH_LOG FAKE_GH_SCRIPT FAKE_GH_STATE; do\n    export "$variable=$(cygpath -w "${!variable}")"\n  done\n  for index in "${!args[@]}"; do\n    if [ "${args[$index]}" = "--dir" ]; then\n      next=$((index + 1))\n      args[$next]=$(cygpath -w "${args[$next]}")\n    fi\n  done\nfi\nexec node "$FAKE_GH_SCRIPT" "${args[@]}"\n',
    { mode: 0o755 },
  );
  fs.writeFileSync(
    path.join(bin, "mktemp"),
    '#!/usr/bin/env bash\nset -euo pipefail\ncounter_file="${FAKE_MKTEMP_COUNTER:?}"\ncount=0\nif [ -f "$counter_file" ]; then count="$(cat "$counter_file")"; fi\ncount=$((count + 1))\nprintf "%s" "$count" > "$counter_file"\ndirectory="$PWD/.tmp-$count"\nmkdir -p "$directory"\nprintf "%s\\n" "$directory"\n',
    { mode: 0o755 },
  );
}

function copyLocalAsset(releaseAssets, remoteAssets, name) {
  fs.copyFileSync(path.join(releaseAssets, name), path.join(remoteAssets, name));
}

function fixture(
  context,
  {
    existing = false,
    partial = null,
    changedExisting = false,
    unexpected = false,
    missingLocalChecksum = false,
    mismatchedChecksum = false,
    remoteUnexpected = false,
    remoteUnknownName,
    remoteCommitSha = tagSha,
    wrongReleaseTag,
    annotated = false,
    driftAfterFirstTagRead = false,
    corruptDownload = null,
    releasePages = null,
    repoReadFailure = null,
    permissions,
    probeDenied = false,
    releaseListFailure = null,
  } = {},
) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "memocap-release-publication-"));
  context.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const bin = path.join(root, "bin");
  const releaseAssets = path.join(root, "release-assets");
  const remoteAssets = path.join(root, "remote-assets");
  const state = path.join(root, "state.json");
  const log = path.join(root, "gh.log");
  const mktempCounter = path.join(root, "mktemp-count");
  fs.mkdirSync(bin);
  fs.mkdirSync(releaseAssets);
  fs.mkdirSync(remoteAssets);
  for (const asset of assets) writeAsset(releaseAssets, asset);
  if (missingLocalChecksum) fs.rmSync(path.join(releaseAssets, `${assets[0]}.sha256`));
  if (mismatchedChecksum) {
    fs.writeFileSync(path.join(releaseAssets, `${assets[0]}.sha256`), `${"0".repeat(64)}  ${assets[0]}\n`);
  }
  if (unexpected) fs.writeFileSync(path.join(releaseAssets, "unexpected"), "untrusted");

  const assetNames = [];
  if (existing) {
    for (const name of expectedNames()) {
      copyLocalAsset(releaseAssets, remoteAssets, name);
      assetNames.push(name);
    }
  }
  if (partial) {
    for (const name of partial) {
      copyLocalAsset(releaseAssets, remoteAssets, name);
      assetNames.push(name);
    }
  }
  if (changedExisting) {
    const target = assets[0];
    writeAsset(remoteAssets, target, `stale:${target}`);
    assetNames.push(target, `${target}.sha256`);
  }
  if (remoteUnexpected) {
    fs.writeFileSync(path.join(remoteAssets, "unexpected"), "untrusted");
    assetNames.push("unexpected");
  }
  if (remoteUnknownName !== undefined) assetNames.push(remoteUnknownName);
  fs.writeFileSync(
    state,
    JSON.stringify({
      exists: existing || partial !== null || changedExisting || remoteUnexpected,
      assetNames,
      writes: [],
      commitSha: remoteCommitSha,
      tagType: annotated ? "tag" : "commit",
      tagObjectSha: "e".repeat(40),
      releaseTag: wrongReleaseTag,
      draft: false,
      prerelease: false,
      tagReads: 0,
      downloads: 0,
      driftAfterFirstTagRead,
      corruptDownload,
      releasePages,
      repoReadFailure,
      permissions,
      probeDenied,
      releaseListFailure,
      repoReads: 0,
      releaseListReads: 0,
    }),
  );
  writeGhStub(bin);
  return { bin, log, mktempCounter, releaseAssets, remoteAssets, root, state };
}

function runPublication(release) {
  return spawnSync("bash", ["-c", publicationScript()], {
    cwd: release.root,
    encoding: "utf8",
    env: {
      ...process.env,
      FAKE_GH_ASSETS: release.remoteAssets,
      FAKE_GH_LOG: release.log,
      FAKE_GH_SCRIPT: path.join(release.bin, "gh.cjs"),
      FAKE_GH_STATE: release.state,
      FAKE_MKTEMP_COUNTER: release.mktempCounter,
      GH_TOKEN: "fixture-token",
      GITHUB_REPOSITORY: "LYY/memocap",
      MSYS_NO_PATHCONV: "1",
      PATH: `${release.bin}${path.delimiter}${process.env.PATH}`,
      TAG: tag,
      TAG_SHA: tagSha,
    },
  });
}

function publicationFailureDetails(execution, release) {
  const details = [execution.error?.message, execution.stdout, execution.stderr];
  if (fs.existsSync(release.log)) details.push(fs.readFileSync(release.log, "utf8"));
  if (fs.existsSync(release.state)) details.push(fs.readFileSync(release.state, "utf8"));
  return details.filter(Boolean).join("\n");
}

function stateOf(release) {
  return JSON.parse(fs.readFileSync(release.state, "utf8"));
}

function writes(release) {
  return stateOf(release).writes;
}

function assertRemoteMatchesLocal(release) {
  assert.deepEqual(fs.readdirSync(release.remoteAssets).sort(), expectedNames());
  for (const name of expectedNames()) {
    assert.deepEqual(
      fs.readFileSync(path.join(release.remoteAssets, name)),
      fs.readFileSync(path.join(release.releaseAssets, name)),
    );
  }
}

test("creates a public release with every native asset and checksum", (context) => {
  const release = fixture(context);

  const execution = runPublication(release);

  assert.equal(execution.status, 0, publicationFailureDetails(execution, release));
  assertRemoteMatchesLocal(release);
  assert.deepEqual(writes(release).map((write) => write.type), ["create"]);
  assert.deepEqual(writes(release)[0].names, expectedNames());
  const log = fs.readFileSync(release.log, "utf8");
  assert.match(log, new RegExp(`release create ${tag} .*--verify-tag --target ${tagSha} --title ${tag} --generate-notes`));
  assert.doesNotMatch(log, /release upload/);
  assert.equal(stateOf(release).downloads, 1, "final independent download must run once");
});

test("resolves an annotated tag to its commit before publication", (context) => {
  const release = fixture(context, { annotated: true });

  const execution = runPublication(release);

  assert.equal(execution.status, 0, publicationFailureDetails(execution, release));
  assertRemoteMatchesLocal(release);
  assert.match(fs.readFileSync(release.log, "utf8"), /git\/tags\/eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee/);
});

test("reuses same-content assets without creating or uploading", (context) => {
  const release = fixture(context, { existing: true });
  const before = new Map(
    expectedNames().map((name) => [name, fs.readFileSync(path.join(release.remoteAssets, name))]),
  );

  const execution = runPublication(release);

  assert.equal(execution.status, 0, publicationFailureDetails(execution, release));
  assert.deepEqual(writes(release), []);
  for (const [name, bytes] of before) {
    assert.deepEqual(fs.readFileSync(path.join(release.remoteAssets, name)), bytes);
  }
  const log = fs.readFileSync(release.log, "utf8");
  assert.match(log, new RegExp(`release download ${tag}`));
  assert.match(log, /api --paginate --slurp repos\/LYY\/memocap\/releases\?per_page=100/);
});

test("creates only after a complete paginated listing shows no matching release", (context) => {
  const release = fixture(context, {
    releasePages: [
      [releaseEntry("v0.8.0", { draft: true })],
      [releaseEntry("v0.8.1")],
      [],
    ],
  });

  const execution = runPublication(release);

  assert.equal(execution.status, 0, publicationFailureDetails(execution, release));
  assertRemoteMatchesLocal(release);
  assert.deepEqual(writes(release).map((write) => write.type), ["create"]);
  const log = fs.readFileSync(release.log, "utf8");
  assert.match(log, /api --paginate --slurp repos\/LYY\/memocap\/releases\?per_page=100/);
  assert.match(log, new RegExp(`release create ${tag}`));
});

test("reuses a matching release found on a later listing page without writes", (context) => {
  const release = fixture(context, {
    existing: true,
    releasePages: [
      [releaseEntry("v0.8.0", { draft: true })],
      [releaseEntry(tag, { assetNames: expectedNames() })],
    ],
  });
  const before = existingSnapshot(release);

  const execution = runPublication(release);

  assert.equal(execution.status, 0, publicationFailureDetails(execution, release));
  assert.deepEqual(writes(release), []);
  assertSnapshotUnchanged(release, before);
  const log = fs.readFileSync(release.log, "utf8");
  assert.match(log, /api --paginate --slurp repos\/LYY\/memocap\/releases\?per_page=100/);
  assert.doesNotMatch(log, /release (create|upload)/);
});

test("repairs a missing checksum by uploading only the missing file, then reruns idempotently", (context) => {
  const release = fixture(context, {
    partial: [assets[0], `${assets[0]}.sha256`, assets[1]],
  });

  const first = runPublication(release);

  assert.equal(first.status, 0, publicationFailureDetails(first, release));
  assertRemoteMatchesLocal(release);
  assert.deepEqual(writes(release), [
    { type: "upload", names: [`${assets[1]}.sha256`] },
  ]);

  const second = runPublication(release);

  assert.equal(second.status, 0, publicationFailureDetails(second, release));
  assertRemoteMatchesLocal(release);
  assert.deepEqual(writes(release), [
    { type: "upload", names: [`${assets[1]}.sha256`] },
  ]);
  assert.equal(
    fs.readFileSync(release.log, "utf8").match(/release upload/g).length,
    1,
    "idempotent rerun must not upload again",
  );
});

test("rejects changed existing asset content without uploading or overwriting", (context) => {
  const release = fixture(context, { changedExisting: true });
  const before = new Map(
    fs.readdirSync(release.remoteAssets).map((name) => [
      name,
      fs.readFileSync(path.join(release.remoteAssets, name)),
    ]),
  );

  const execution = runPublication(release);

  assert.notEqual(execution.status, 0);
  assert.deepEqual(writes(release), []);
  const log = fs.readFileSync(release.log, "utf8");
  assert.doesNotMatch(log, /release (create|upload)/);
  for (const [name, bytes] of before) {
    assert.deepEqual(fs.readFileSync(path.join(release.remoteAssets, name)), bytes);
  }
});

test("rejects unknown existing release assets before any release write", (context) => {
  const release = fixture(context, { existing: true, remoteUnexpected: true });
  const recognized = new Map(
    expectedNames().map((name) => [name, fs.readFileSync(path.join(release.remoteAssets, name))]),
  );

  const execution = runPublication(release);

  assert.notEqual(execution.status, 0);
  assert.deepEqual(writes(release), []);
  assert.doesNotMatch(fs.readFileSync(release.log, "utf8"), /release (create|upload)/);
  for (const [name, bytes] of recognized) {
    assert.deepEqual(fs.readFileSync(path.join(release.remoteAssets, name)), bytes);
  }
});

for (const [caseName, remoteUnknownName] of [
  ["whitespace-composed", `${assets[0]} ${assets[1]}`],
  ["newline-containing", `unknown\n${assets[0]}`],
  ["shell-metacharacter", "unknown;$()[]*?"],
]) {
  test(`rejects a ${caseName} unknown asset before a release write`, (context) => {
    const release = fixture(context, { existing: true, remoteUnknownName });
    const recognizedBytes = new Map(
      expectedNames().map((name) => [name, fs.readFileSync(path.join(release.remoteAssets, name))]),
    );

    const execution = runPublication(release);

    assert.notEqual(execution.status, 0);
    assert.deepEqual(writes(release), []);
    assert.doesNotMatch(fs.readFileSync(release.log, "utf8"), /release (create|upload)/);
    for (const [name, before] of recognizedBytes) {
      assert.deepEqual(fs.readFileSync(path.join(release.remoteAssets, name)), before);
    }
  });
}

for (const [scenarioName, options] of [
  ["unknown local asset", { unexpected: true }],
  ["missing local checksum", { missingLocalChecksum: true }],
  ["mismatched local checksum", { mismatchedChecksum: true }],
]) {
  test(`rejects ${scenarioName} before any GitHub API call`, (context) => {
    const release = fixture(context, options);

    const execution = runPublication(release);

    assert.notEqual(execution.status, 0);
    assert.deepEqual(fs.readdirSync(release.remoteAssets), []);
    assert.equal(fs.existsSync(release.log), false);
  });
}

const linuxChecksum = `${assets[0]}.sha256`;
for (const [scenarioName, options, expectedWrite] of [
  ["a new release", {}, { type: "create", names: expectedNames() }],
  [
    "a release missing the Linux checksum",
    { partial: expectedNames().filter((name) => name !== linuxChecksum) },
    { type: "upload", names: [linuxChecksum] },
  ],
]) {
  test(`rejects a split digest before any API call and recovers on retry for ${scenarioName}`, (context) => {
    const release = fixture(context, options);
    const checksum = path.join(release.releaseAssets, linuxChecksum);
    const raw = fs.readFileSync(checksum, "utf8");
    fs.writeFileSync(checksum, `${raw.slice(0, 32)}\n${raw.slice(32)}`);

    const rejected = runPublication(release);

    assert.notEqual(rejected.status, 0);
    assert.deepEqual(writes(release), []);
    assert.equal(fs.existsSync(release.log), false);

    fs.writeFileSync(checksum, raw);
    const repaired = runPublication(release);

    assert.equal(repaired.status, 0, publicationFailureDetails(repaired, release));
    assert.deepEqual(writes(release), [expectedWrite]);
    assertRemoteMatchesLocal(release);
  });
}

for (const [scenarioName, options] of [
  [
    "a tag whose commit differs from the validated source",
    { remoteCommitSha: "f".repeat(40) },
  ],
  [
    "an existing release with a different tag",
    { existing: true, wrongReleaseTag: "v0.8.0" },
  ],
]) {
  test(`rejects ${scenarioName} without creating or uploading`, (context) => {
    const release = fixture(context, options);
    const before = existingSnapshot(release);

    const execution = runPublication(release);

    assert.notEqual(execution.status, 0);
    assert.deepEqual(writes(release), []);
    assert.doesNotMatch(fs.readFileSync(release.log, "utf8"), /release (create|upload)/);
    assertSnapshotUnchanged(release, before);
  });
}

function existingSnapshot(release) {
  return new Map(
    fs.readdirSync(release.remoteAssets).map((name) => [
      name,
      fs.readFileSync(path.join(release.remoteAssets, name)),
    ]),
  );
}

function assertSnapshotUnchanged(release, before) {
  for (const [name, bytes] of before) {
    assert.deepEqual(fs.readFileSync(path.join(release.remoteAssets, name)), bytes);
  }
}

test("rejects a tag that moves before final readback", (context) => {
  const release = fixture(context, { existing: true, driftAfterFirstTagRead: true });

  const execution = runPublication(release);

  assert.notEqual(execution.status, 0);
  assert.deepEqual(writes(release), []);
  assert.match(publicationFailureDetails(execution, release), /git\/ref\/tags/);
});

test("rejects an existing draft release without creating or uploading", (context) => {
  const release = fixture(context, {
    existing: true,
    releasePages: [[releaseEntry(tag, { draft: true, assetNames: expectedNames() })]],
  });
  const before = existingSnapshot(release);

  const execution = runPublication(release);

  assert.notEqual(execution.status, 0);
  assert.deepEqual(writes(release), []);
  assertSnapshotUnchanged(release, before);
  assert.doesNotMatch(fs.readFileSync(release.log, "utf8"), /release (create|upload)/);
});

test("publishes after a successful write probe even when metadata reports push=false", (context) => {
  const release = fixture(context, { permissions: { push: false } });

  const execution = runPublication(release);

  assert.equal(execution.status, 0, publicationFailureDetails(execution, release));
  assert.match(fs.readFileSync(release.log, "utf8"), /releases\/generate-notes\napi --paginate --slurp/);
  assert.deepEqual(writes(release), [{ type: "create", names: expectedNames() }]);
  assertRemoteMatchesLocal(release);
});

test("a denied write probe stops before listing or writing even when metadata reports push=true", (context) => {
  const release = fixture(context, { permissions: { push: true }, probeDenied: true });

  const execution = runPublication(release);

  assert.equal(execution.status, 1);
  assert.match(execution.stderr, /unable to verify release write access for LYY\/memocap/);
  assert.deepEqual(fs.readFileSync(release.log, "utf8").trim().split("\n"), [
    `api repos/LYY/memocap/git/ref/tags/${tag}`,
    "api repos/LYY/memocap",
    `api --method POST -f tag_name=${tag} repos/LYY/memocap/releases/generate-notes`,
  ]);
  assert.equal(stateOf(release).releaseListReads, 0);
  assert.deepEqual(writes(release), []);
});

for (const [scenarioName, options] of [
  ["the repository context read is an auth-masked not-found", { repoReadFailure: "auth-masked-not-found" }],
  ["the repository context read fails", { repoReadFailure: "failed" }],
  ["the repository context is malformed", { repoReadFailure: "malformed" }],
  ["the repository context points at another repository", { repoReadFailure: "wrong-name" }],
  ["the release listing is an auth-masked not-found", { releaseListFailure: "auth-masked-not-found" }],
  ["the release listing read fails", { releaseListFailure: "failed" }],
  ["the release listing fails after partial pagination output", { releaseListFailure: "partial" }],
  ["the release listing is malformed", { releaseListFailure: "malformed" }],
  ["the release listing is empty", { releaseListFailure: "empty" }],
  ["the release listing has an unexpected shape", { releaseListFailure: "wrong-shape" }],
  ["the release listing has a malformed entry", { releaseListFailure: "malformed-entry" }],
]) {
  test(`fails closed without writes when ${scenarioName}`, (context) => {
    const release = fixture(context, options);

    const execution = runPublication(release);

    assert.notEqual(execution.status, 0);
    assert.deepEqual(writes(release), []);
    assert.doesNotMatch(fs.readFileSync(release.log, "utf8"), /release (create|upload)/);
  });
}

test("rejects a final independent readback whose downloaded bytes differ from the local asset", (context) => {
  const release = fixture(context, { corruptDownload: 1 });

  const execution = runPublication(release);

  assert.notEqual(execution.status, 0);
  assert.deepEqual(writes(release).map((write) => write.type), ["create"]);
  assert.match(execution.stderr, /downloaded release asset does not match/);
});
