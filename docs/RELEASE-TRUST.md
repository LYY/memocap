# Release Trust Contract

memocap publishes native binaries directly through GitHub Releases. The
current native release contract requires no npm registry job, package manifest,
or package-manager install step. Historical npm releases (including
`@lyy-gh/memocap`) and their trusted-publisher binding remain preserved
configuration; do not query, change, or remove them as part of the native
release chain.

## Published assets

Future releases using this naming contract build from the exact tagged source
commit and publish exactly four assets:

- `memocap-linux-x86_64`
- `memocap-linux-x86_64.sha256`
- `memocap-macos-arm64`
- `memocap-macos-arm64.sha256`

The Rust build targets are unchanged: `x86_64-unknown-linux-gnu` and
`aarch64-apple-darwin`. Published v0.9.1 and v0.9.2 retain their original four
assets:

- `memocap-x86_64-unknown-linux-gnu`
- `memocap-x86_64-unknown-linux-gnu.sha256`
- `memocap-aarch64-apple-darwin`
- `memocap-aarch64-apple-darwin.sha256`

Do not rename, replace, or republish those historical releases or move their tags.

Each `.sha256` manifest contains the SHA-256 digest and file name of its
binary in `sha256sum --check` format. No Windows asset, npm tarball, installer
script, or additional file is published by the current release. The release workflow validates the tag
against Cargo metadata (`Cargo.toml` version), rejects unknown or conflicting
assets, reuses an already-published asset only when its downloaded content
matches the freshly built content, and independently downloads and verifies the
complete asset set after publication.

## Verify a download

Download the binary and its `.sha256` manifest from the same GitHub Release,
then verify the checksum before running the binary:

This example uses published v0.9.2. For a later release, select `version` and
`asset` together from its published asset list.

```sh
version=0.9.2
asset=memocap-x86_64-unknown-linux-gnu   # memocap-aarch64-apple-darwin on macOS arm64
base="https://github.com/LYY/memocap/releases/download/v${version}"
# On Linux, use sha256sum --check if shasum is unavailable.
curl --fail --location --silent --show-error -o "$asset" "${base}/${asset}" &&
  curl --fail --location --silent --show-error -o "${asset}.sha256" "${base}/${asset}.sha256" &&
  shasum -a 256 --check "${asset}.sha256" &&
  chmod +x "$asset" &&
  ./"$asset" --version
```

A checksum mismatch or unexpected version output is a stop condition. The
binary is self-contained; do not fetch or run any installer, plugin, skill, or
npm package to complete the installation. See [INSTALL.md](INSTALL.md) for
installation, upgrades, data locations, and schema preparation.

## Build provenance

Release binaries are produced by the repository's GitHub Actions release
workflow for the tagged commit:

- the workflow runs in the `LYY/memocap` repository;
- both targets are built from the same checked-out commit with the pinned Rust
  toolchain declared in the workflow;
- the release job verifies the tag matches the Cargo package version, checks
  the expected source commit, and refuses a conflicting asset of the same name;
- SHA-256 manifests are generated from the built binaries and verified again
  after upload.

The release contract is defined by `.github/workflows/release.yml`. Do not
modify historical npm trust settings or use npm account commands for this
release chain.
