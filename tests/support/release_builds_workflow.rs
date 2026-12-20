use super::{before, require};

pub(super) fn validate(binaries: &str) -> Result<(), String> {
    for required in [
        "actions/checkout@v7",
        "persist-credentials: false",
        "ref: ${{ needs.validate.outputs.sha }}",
        "dtolnay/rust-toolchain@stable",
        "toolchain: 1.88.0",
        "targets: ${{ matrix.target }}",
        "- os: ubuntu-latest\n            target: x86_64-unknown-linux-gnu\n            asset: memocap-x86_64-unknown-linux-gnu\n",
        "- os: macos-latest\n            target: aarch64-apple-darwin\n            asset: memocap-aarch64-apple-darwin\n",
        "- name: Build",
        "cargo build --release --locked --target ${{ matrix.target }} --bin memocap",
        "- name: Smoke native binary",
        "binary=\"target/${{ matrix.target }}/release/memocap\"",
        "version=\"$(env -i PATH=\"$PATH\" \"$binary\" --version)\"",
        "[ \"$version\" = \"memocap ${{ needs.validate.outputs.version }}\" ]",
        "home=\"$(mktemp -d)\"",
        "trap 'rm -rf \"$home\"' EXIT",
        "mkdir -p \"$home/A\"",
        "run=(env -i PATH=\"$PATH\" HOME=\"$home\" MEMOCAP_DB=\"$home/smoke.db\")",
        "\"${run[@]}\" \"$binary\" status --read-only --json >/dev/null",
        "\"${run[@]}\" \"$binary\" --repo \"$home/A\" remember \"Release smoke\" --json >/dev/null",
        "recalled=\"$(\"${run[@]}\" \"$binary\" --repo \"$home/A\" recall \"Release smoke\" --json)\"",
        "grep -q \"Release smoke\" <<< \"$recalled\"",
        "- name: Stage native asset",
        "asset=\"${{ matrix.asset }}\"",
        "cp \"target/${{ matrix.target }}/release/memocap\" \"$asset\"",
        "digest=\"$(sha256sum \"$asset\" | awk '{print $1}')\"",
        "printf '%s  %s\\n' \"$digest\" \"$asset\" > \"$asset.sha256\"",
        "      - uses: actions/attest@v4\n        with:\n          subject-path: ${{ matrix.asset }}\n      - uses: actions/upload-artifact@v7\n",
        "name: release-${{ matrix.target }}",
        "path: |\n            ${{ matrix.asset }}\n            ${{ matrix.asset }}.sha256\n",
        "if-no-files-found: error",
    ] {
        require(binaries, required)?;
    }
    if binaries.matches("- os: ").count() != 2 {
        return Err("binaries must build exactly two native platforms".to_owned());
    }
    if binaries.to_ascii_lowercase().contains("windows") {
        return Err("binaries may not build Windows assets".to_owned());
    }
    if binaries.contains("if: ") {
        return Err("native build and smoke steps may not be conditional".to_owned());
    }
    before(binaries, "actions/checkout@v7", "- name: Build")?;
    before(binaries, "dtolnay/rust-toolchain@stable", "- name: Build")?;
    before(binaries, "- name: Build", "- name: Smoke native binary")?;
    before(
        binaries,
        "- name: Smoke native binary",
        "- name: Stage native asset",
    )?;
    before(binaries, "- name: Stage native asset", "actions/attest@v4")?;
    before(binaries, "> \"$asset.sha256\"", "actions/attest@v4")?;
    before(binaries, "actions/attest@v4", "actions/upload-artifact@v7")?;
    Ok(())
}
