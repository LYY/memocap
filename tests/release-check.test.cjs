"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const test = require("node:test");

const checkerPath = path.resolve(__dirname, "../scripts/check-release.mjs");

function writeFixture(context, overrides = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "memocap-release-check-"));
  const bin = path.join(root, "bin");
  const cargoArguments = path.join(root, "cargo-arguments.json");
  context.after(() => fs.rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 }));
  fs.mkdirSync(bin);

  const cargoVersion = overrides.cargoVersion ?? "0.1.0";
  const lockVersion = overrides.lockVersion ?? "0.1.0";
  const cargoName = overrides.cargoName ?? "memocap";
  const cargoRepository = overrides.cargoRepository ?? "https://github.com/LYY/memocap";
  const metadata = {
    packages: [
      {
        name: cargoName,
        version: cargoVersion,
        repository: cargoRepository,
      },
    ],
    workspace_members: ["memocap 0.1.0 (path+file:///fixture)"],
  };

  if (overrides.packageJson !== false) {
    fs.writeFileSync(
      path.join(root, "package.json"),
      JSON.stringify({
        name: "@lyy-gh/memocap",
        version: "9.9.9",
        repository: "https://github.com/other/memocap.git",
      }),
    );
  }
  fs.writeFileSync(
    path.join(root, "Cargo.lock"),
    `version = 3\n\n[[package]]\nname = "memocap"\nversion = "${lockVersion}"\n`,
  );
  fs.writeFileSync(
    path.join(root, "metadata"),
    `"use strict";
const fs = require("node:fs");
const path = require("node:path");
const arguments_ = [path.basename(process.argv[1]), ...process.argv.slice(2)];
fs.writeFileSync(process.env.RELEASE_CHECK_CARGO_ARGUMENTS, JSON.stringify(arguments_));
if (JSON.stringify(arguments_) !== JSON.stringify(["metadata", "--locked", "--no-deps", "--format-version", "1"])) {
  process.stderr.write("unexpected cargo metadata arguments\\n");
  process.exit(1);
}
if (process.env.RELEASE_CHECK_CARGO_FAILURE === "1") {
  process.stderr.write("cargo metadata failed\\n");
  process.exit(7);
}
process.stdout.write(process.env.RELEASE_CHECK_METADATA);
`,
    { mode: 0o755 },
  );
  const cargo = path.join(bin, process.platform === "win32" ? "cargo.exe" : "cargo");
  if (process.platform === "win32") {
    fs.copyFileSync(process.execPath, cargo);
    fs.chmodSync(cargo, 0o755);
  } else {
    fs.symlinkSync(process.execPath, cargo);
  }

  return { cargoArguments, root, metadata };
}

function runCheck(fixture, tag, extraEnvironment = {}) {
  return spawnSync(process.execPath, [checkerPath, "--root", fixture.root], {
    encoding: "utf8",
    env: {
      ...process.env,
      PATH: `${path.join(fixture.root, "bin")}${path.delimiter}${process.env.PATH}`,
      RELEASE_CHECK_CARGO_ARGUMENTS: fixture.cargoArguments,
      RELEASE_CHECK_METADATA: JSON.stringify(fixture.metadata),
      RELEASE_TAG: tag,
      ...extraEnvironment,
    },
  });
}

test("accepts Cargo tag identity without reading package.json", (context) => {
  // Given
  const fixture = writeFixture(context);

  // When
  const execution = runCheck(fixture, "v0.1.0");

  // Then
  assert.equal(execution.status, 0, execution.stderr);
  assert.match(execution.stdout, /release check passed for v0\.1\.0/);
  assert.deepEqual(
    JSON.parse(fs.readFileSync(fixture.cargoArguments, "utf8")),
    ["metadata", "--locked", "--no-deps", "--format-version", "1"],
  );
});

test("accepts Cargo tag identity when package.json is absent", (context) => {
  // Given
  const fixture = writeFixture(context, { packageJson: false });

  // When
  const execution = runCheck(fixture, "v0.1.0");

  // Then
  assert.equal(execution.status, 0, execution.stderr);
});

test("rejects malformed release tag before invoking Cargo", (context) => {
  // Given
  const fixture = writeFixture(context);

  // When
  const execution = runCheck(fixture, "v0.1.0.0");

  // Then
  assert.notEqual(execution.status, 0);
  assert.match(execution.stderr, /RELEASE_TAG/);
  assert.equal(fs.existsSync(fixture.cargoArguments), false);
});

test("rejects release tag that differs from Cargo metadata version", (context) => {
  // Given
  const fixture = writeFixture(context);

  // When
  const execution = runCheck(fixture, "v0.1.1");

  // Then
  assert.notEqual(execution.status, 0);
  assert.match(execution.stderr, /Cargo metadata version/);
});

test("rejects Cargo.lock version mismatch", (context) => {
  // Given
  const fixture = writeFixture(context, { lockVersion: "0.1.1" });

  // When
  const execution = runCheck(fixture, "v0.1.0");

  // Then
  assert.notEqual(execution.status, 0);
  assert.match(execution.stderr, /Cargo\.lock/);
});

test("rejects Cargo metadata without one memocap package", (context) => {
  // Given
  const fixture = writeFixture(context, { cargoName: "other" });

  // When
  const execution = runCheck(fixture, "v0.1.0");

  // Then
  assert.notEqual(execution.status, 0);
  assert.match(execution.stderr, /one memocap package/);
});

test("rejects Cargo repository outside LYY", (context) => {
  // Given
  const fixture = writeFixture(context, { cargoRepository: "https://github.com/other/memocap" });

  // When
  const execution = runCheck(fixture, "v0.1.0");

  // Then
  assert.notEqual(execution.status, 0);
  assert.match(execution.stderr, /Cargo metadata repository/);
});

test("rejects invalid Cargo metadata version", (context) => {
  // Given
  const fixture = writeFixture(context, { cargoVersion: "0.1" });

  // When
  const execution = runCheck(fixture, "v0.1.0");

  // Then
  assert.notEqual(execution.status, 0);
  assert.match(execution.stderr, /Cargo metadata version/);
});

test("rejects failed Cargo metadata command", (context) => {
  // Given
  const fixture = writeFixture(context);

  // When
  const execution = runCheck(fixture, "v0.1.0", { RELEASE_CHECK_CARGO_FAILURE: "1" });

  // Then
  assert.notEqual(execution.status, 0);
  assert.match(execution.stderr, /cargo metadata failed/);
});
