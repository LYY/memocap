# Repository Agent Instructions

## Native Release Contract

memocap is distributed as native binaries through GitHub Releases. The current
native release contract requires no npm registry job, package manifest, or
package-manager install step; do not add them to this chain.

Historical npm releases (including `@lyy-gh/memocap`) and the npm trusted
publisher bound to repository `LYY/memocap`, workflow
`.github/workflows/release.yml`, and GitHub Environment `npm-release` are
preserved as historical configuration. Do not create, change, or remove that
binding or its registry configuration, and do not query it with `npm whoami`,
`npm trust list`, npm token, or npm login commands; a local `401 Unauthorized`
is not a release failure or evidence that the binding is unbound.

The current release contract is `.github/workflows/release.yml`:

- it validates the tag against Cargo metadata (`Cargo.toml` version);
- it builds Rust targets `x86_64-unknown-linux-gnu` and `aarch64-apple-darwin`
  from the tagged commit, publishing them as `memocap-linux-x86_64` and
  `memocap-macos-arm64` respectively, each with its `.sha256` manifest;
- it reuses an existing asset only when the downloaded content matches the
  fresh build, refuses conflicting assets, and verifies the full asset set by
  independent download after publication.

The new asset names apply only to future releases. Preserve published v0.9.1
and v0.9.2, including their tags and original asset names; do not rename,
replace, or republish them.

The sole release acceptance evidence is a successful release workflow run
covering asset whitelist, checksum, provenance, and conflict checks, as
described in `docs/RELEASE-TRUST.md`.

## Product Evolution

memocap ships as a standalone native CLI; OpenCode and other hosts are not
runtime prerequisites. Do not reintroduce plugin, launcher, npm package
distribution, or managed host configuration dependencies. CI and release builds
target Linux x86_64 and
macOS arm64 only; Windows is not a supported target.

memocap currently serves one user on one machine, and that user installs the
latest version after each update. Future proposals and implementation should
optimize the current design. Avoid speculative compatibility for superseded
binaries, clients, or protocols, and avoid preserving historical formats or
adding shims or generalized migration frameworks solely to keep superseded
designs alive.

Preserve actual user data and provide only the explicit upgrade path needed from
the currently installed version. Never reset data or perform a silent
destructive migration. Prefer agent-assisted, evidence-based one-time
enrichment of historical data over permanent migration skills or commands,
unless a recurring product need justifies a supported interface.

Before changing database schema, SQL, storage lifecycle, or database compatibility, read [ADR-0001](docs/adr/0001-single-database-compatible-evolution.md) for the accepted design and [SCHEMA-VERSIONING.md](docs/SCHEMA-VERSIONING.md) for the implemented contract. For historical v0.1.0 behavior, use the [v0.1.0 schema contract](https://github.com/LYY/memocap/blob/v0.1.0/docs/SCHEMA-VERSIONING.md).
