use super::{before, require};

pub(super) fn validate(binaries: &str) -> Result<(), String> {
    for required in [
        "actions/checkout@v7",
        "persist-credentials: false",
        "ref: ${{ needs.validate.outputs.sha }}",
        "dtolnay/rust-toolchain@stable",
        "toolchain: 1.88.0",
        "targets: ${{ matrix.target }}",
        "- os: ubuntu-latest\n            target: x86_64-unknown-linux-gnu\n            asset: memocap-linux-x86_64\n",
        "- os: macos-latest\n            target: aarch64-apple-darwin\n            asset: memocap-macos-arm64\n",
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
        "repo_root=\"$PWD\"",
        "web_binary=\"$PWD/$binary\"",
        "clean_path=\"$home/empty-path\"",
        "mkdir -p \"$clean_path\" \"$home/unrelated\"",
        "cd \"$home/unrelated\"",
        "exec env -i PATH=\"$clean_path\" HOME=\"$home\" MEMOCAP_DB=\"$db\" \"$web_binary\" web",
        "origin=\"$(sed -n 's#^\\(http://127\\.0\\.0\\.1:[0-9][0-9]*\\)$#\\1#p' \"$log\" | head -n 1)\"",
        "grep -Eq '^http://127\\.0\\.0\\.1:[0-9]+$' <<< \"$origin\"",
        "curl --noproxy '*' --fail --silent --show-error \"$origin/\" | cmp - \"$repo_root/web/index.html\"",
        "for asset in app.js api.js memories.js search.js activity.js analytics.js components.js styles.css; do",
        "curl --noproxy '*' --fail --silent --show-error \"$origin/assets/$asset\" | cmp - \"$repo_root/web/assets/$asset\"",
        "-H 'sec-fetch-site: same-origin' -H 'x-memocap-request: 1' \"$origin/api/bootstrap\"",
        "grep -Eq '^\\{\"csrf\":\"[0-9a-f]{64}\"\\}$' <<< \"$bootstrap\"",
        "-H 'sec-fetch-site: same-origin' -H 'x-memocap-request: 1' \"$origin/api/status\"",
        "grep -q \"\\\"readiness\\\":\\\"$readiness\\\"\" <<< \"$status\"",
        "-H 'Host: localhost' \"$origin/\"",
        "[ \"$wrong_host\" = \"403\" ]",
        "kill -INT \"$pid\"",
        "wait \"$pid\"",
        "kill -INT \"$pid\"\n            wait \"$pid\"",
        "[ \"$before\" = \"$after\" ]",
        "[ ! -e \"$db\" ]",
        "web_smoke \"$home/missing.db\" not_initialized",
        "web_smoke \"$home/smoke.db\" ready",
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
        "web_smoke \"$home/missing.db\" not_initialized",
    )?;
    before(
        binaries,
        "web_smoke \"$home/missing.db\" not_initialized",
        "web_smoke \"$home/smoke.db\" ready",
    )?;
    before(
        binaries,
        "web_smoke \"$home/smoke.db\" ready",
        "- name: Stage native asset",
    )?;
    before(binaries, "- name: Stage native asset", "actions/attest@v4")?;
    before(binaries, "> \"$asset.sha256\"", "actions/attest@v4")?;
    before(binaries, "actions/attest@v4", "actions/upload-artifact@v7")?;
    Ok(())
}
