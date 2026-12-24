#[path = "support/release_workflow.rs"]
mod release_workflow_contract;

use release_workflow_contract::{normalized_workflow, release_contract, RELEASE_WORKFLOW};

fn mutate(workflow: &str, before: &str, after: &str) -> String {
    assert_eq!(
        workflow.matches(before).count(),
        1,
        "mutation target must be unique"
    );
    workflow.replacen(before, after, 1)
}

fn mutate_binaries(workflow: &str, before: &str, after: &str) -> String {
    let start = workflow
        .find("  binaries:\n")
        .expect("missing binaries job");
    let end = workflow[start..]
        .find("\n  release:\n")
        .expect("missing release job")
        + start;
    let (prefix, rest) = workflow.split_at(start);
    let (binaries, suffix) = rest.split_at(end - start);
    format!("{prefix}{}{suffix}", mutate(binaries, before, after))
}

fn mutate_release(workflow: &str, before: &str, after: &str) -> String {
    let start = workflow.find("  release:\n").expect("missing release job");
    let (prefix, release) = workflow.split_at(start);
    format!("{prefix}{}", mutate(release, before, after))
}

#[test]
fn release_contract_rejects_tag_authority_and_identity_mutations() {
    let workflow = normalized_workflow(RELEASE_WORKFLOW);
    assert_eq!(release_contract(&workflow), Ok(()));

    for (before, after) in [
        ("git merge-base --is-ancestor \"$sha\" origin/main", "true"),
        (
            "group: release-${{ github.repository }}-${{ github.ref_name }}",
            "group: release-${{ github.repository }}",
        ),
        ("cancel-in-progress: false", "cancel-in-progress: true"),
        ("gh run list", "gh run view"),
        ("--workflow CI", "--workflow Release"),
        ("--event push", "--event pull_request"),
        ("--branch main", "--branch release"),
        ("--commit \"$sha\"", "--commit \"$GITHUB_SHA\""),
        (".conclusion == \"success\"", ".conclusion == \"failure\""),
        (
            "permissions:\n  contents: read\n  actions: read",
            "permissions:\n  contents: read\n  actions: write",
        ),
        (
            "    permissions:\n      contents: read\n      actions: read",
            "    permissions:\n      contents: write\n      actions: read",
        ),
        ("GITHUB_WORKFLOW_SHA", "GITHUB_SHA"),
        ("GITHUB_WORKFLOW_REF", "GITHUB_REF"),
        ("[ \"$workflow_identity\" = \"$tag_workflow\" ]", "true"),
        (
            "[ \"$GITHUB_WORKFLOW_REF\" = \"$expected_workflow_ref\" ]",
            "true",
        ),
        ("on:\n", "on:\n  workflow_dispatch:\n"),
        (
            "  release:\n",
            "  registry:\n    needs: validate\n  release:\n",
        ),
        ("scripts/check-release.mjs", "npm publish --ignore-scripts"),
        (
            "printf 'version=%s\\n' \"${tag#v}\" >> \"$GITHUB_OUTPUT\"",
            "printf 'version=0.0.0\\n' >> \"$GITHUB_OUTPUT\"",
        ),
        (
            "RELEASE_TAG: ${{ steps.release.outputs.tag }}",
            "RELEASE_TAG: v0.0.0",
        ),
    ] {
        let mutated = mutate(&workflow, before, after);
        assert!(
            release_contract(&mutated).is_err(),
            "mutation accepted: {before}"
        );
    }
}

#[test]
fn release_contract_rejects_native_build_and_smoke_mutations() {
    let workflow = normalized_workflow(RELEASE_WORKFLOW);
    assert_eq!(release_contract(&workflow), Ok(()));

    for (before, after) in [
        ("contents: read", "contents: write"),
        ("      id-token: write\n", ""),
        ("      attestations: write\n", ""),
        ("actions/attest@v4", "actions/attest@v3"),
        (
            "subject-path: ${{ matrix.asset }}",
            "subject-path: target/${{ matrix.target }}/release/memocap",
        ),
        (
            "subject-path: ${{ matrix.asset }}",
            "subject-path: ${{ matrix.asset }}.sha256",
        ),
        ("asset: memocap-linux-x86_64", "asset: memocap-x86_64-unknown-linux-gnu"),
        ("asset: memocap-macos-arm64", "asset: memocap-aarch64-apple-darwin"),
        (
            "ref: ${{ needs.validate.outputs.sha }}",
            "ref: ${{ github.sha }}",
        ),
        ("toolchain: 1.88.0", "toolchain: stable"),
        (
            "cargo build --release --locked --target ${{ matrix.target }} --bin memocap",
            "cargo build --release --target ${{ matrix.target }}",
        ),
        (
            "[ \"$version\" = \"memocap ${{ needs.validate.outputs.version }}\" ]",
            "true # accept any version",
        ),
        (
            "run=(env -i PATH=\"$PATH\" HOME=\"$home\" MEMOCAP_DB=\"$home/smoke.db\")",
            "run=(env PATH=\"$PATH\" HOME=\"$home\" MEMOCAP_DB=\"$home/smoke.db\")",
        ),
        (
            "\"${run[@]}\" \"$binary\" status --read-only --json >/dev/null",
            "true # skip status smoke",
        ),
        (
            "\"${run[@]}\" \"$binary\" --repo \"$home/A\" remember \"Release smoke\" --json >/dev/null",
            "true # skip remember smoke",
        ),
        (
            "recalled=\"$(\"${run[@]}\" \"$binary\" --repo \"$home/A\" recall \"Release smoke\" --json)\"",
            "recalled=\"Release smoke\"",
        ),
        (
            "grep -q \"Release smoke\" <<< \"$recalled\"",
            "true # skip recall smoke",
        ),
        (
            "web_binary=\"$PWD/$binary\"",
            "web_binary=\"$binary\"",
        ),
        (
            "exec env -i PATH=\"$clean_path\" HOME=\"$home\" MEMOCAP_DB=\"$db\" \"$web_binary\" web",
            "true # skip web server",
        ),
        (
            "for asset in app.js api.js memories.js search.js activity.js analytics.js components.js styles.css; do",
            "for asset in app.js; do",
        ),
        (
            "curl --noproxy '*' --fail --silent --show-error \"$origin/\" | cmp - \"$repo_root/web/index.html\"",
            "true # skip HTML check",
        ),
        (
            "grep -Eq '^\\{\"csrf\":\"[0-9a-f]{64}\"\\}$' <<< \"$bootstrap\"",
            "true # skip bootstrap check",
        ),
        (
            "grep -q \"\\\"readiness\\\":\\\"$readiness\\\"\" <<< \"$status\"",
            "true # skip readiness check",
        ),
        (
            "[ \"$wrong_host\" = \"403\" ]",
            "true # skip wrong-host check",
        ),
        (
            "kill -INT \"$pid\"\n            wait \"$pid\"",
            "true # skip graceful shutdown",
        ),
        (
            "[ \"$before\" = \"$after\" ]",
            "true # skip 2.3 mutation check",
        ),
        (
            "[ ! -e \"$db\" ]",
            "true # skip missing-db check",
        ),
        (
            "web_smoke \"$home/missing.db\" not_initialized",
            "true # skip missing-db web smoke",
        ),
        (
            "web_smoke \"$home/smoke.db\" ready",
            "true # skip 2.3 web smoke",
        ),
        (
            "- name: Smoke native binary",
            "- name: Smoke native binary\n        if: false",
        ),
        ("- name: Smoke native binary", "- name: Skip native smoke"),
        (
            "cp \"target/${{ matrix.target }}/release/memocap\" \"$asset\"",
            "cp \"target/${{ matrix.target }}/release/memocap\" \"$asset.bin\"",
        ),
        (
            "printf '%s  %s\\n' \"$digest\" \"$asset\" > \"$asset.sha256\"",
            ": > \"$asset.sha256\"",
        ),
        ("if-no-files-found: error", "if-no-files-found: warn"),
        ("            ${{ matrix.asset }}\n", ""),
        (
            "            ${{ matrix.asset }}.sha256\n",
            "",
        ),
        ("- os: macos-latest", "- os: windows-latest"),
    ] {
        let mutated = mutate_binaries(&workflow, before, after);
        assert!(
            release_contract(&mutated).is_err(),
            "binaries mutation accepted: {before}"
        );
    }

    let attest = "      - uses: actions/attest@v4\n        with:\n          subject-path: ${{ matrix.asset }}\n";
    let without = mutate_binaries(&workflow, attest, "");
    assert!(release_contract(&without).is_err());
    let stage = "      - name: Stage native asset";
    let early = mutate_binaries(&without, stage, &format!("{attest}{stage}"));
    assert!(release_contract(&early).is_err());
    let upload_end = "          if-no-files-found: error\n";
    let late = mutate_binaries(&without, upload_end, &format!("{upload_end}{attest}"));
    assert!(release_contract(&late).is_err());
}

#[test]
fn release_contract_rejects_publication_and_reconciliation_mutations() {
    let workflow = normalized_workflow(RELEASE_WORKFLOW);
    assert_eq!(release_contract(&workflow), Ok(()));

    for (before, after) in [
        ("needs: [validate, binaries]", "needs: binaries"),
        ("needs: [validate, binaries]", "needs: validate"),
        ("contents: write", "contents: read"),
        (
            "[ \"${#present[@]}\" -ne 4 ]",
            "[ \"${#present[@]}\" -lt 4 ]",
        ),
        ("if [ ! -f \"$path\" ] || [ -L \"$path\" ]; then", "if [ ! -f \"$path\" ]; then"),
        (
            "if [ ! -f \"$binary\" ] || [ ! -f \"$checksum\" ]; then",
            "if [ ! -f \"$binary\" ]; then",
        ),
        (
            r#"if ! printf '%s  %s\n' "$digest" "$asset" | cmp --silent - "$checksum"; then"#,
            "if false; then # accept untrusted checksum",
        ),
        (
            "[ \"$(remote_tag_sha)\" = \"$TAG_SHA\" ]\n\n          verify_release()",
            "true # accept moved tag\n\n          verify_release()",
        ),
        (
            "[ -n \"${GH_TOKEN:-}\" ]",
            "true # skip token presence check",
        ),
        (
            "[ \"$(jq -r '.full_name' <<< \"$repository\")\" = \"$GITHUB_REPOSITORY\" ]",
            "true # accept wrong repository",
        ),
        (
            r#"gh api --method POST -f tag_name="$TAG" "repos/$GITHUB_REPOSITORY/releases/generate-notes" >/dev/null"#,
            "true",
        ),
        ("return 1; }", "return 0; }"),
        (
            "gh api --method POST",
            "[ \"$(jq -r '.permissions.push' <<< \"$repository\")\" = true ] || return 1\n            gh api --method POST",
        ),
        (
            "gh api --paginate --slurp \"repos/$GITHUB_REPOSITORY/releases?per_page=100\"",
            "gh api \"repos/$GITHUB_REPOSITORY/releases?per_page=100\"",
        ),
        (
            "if (type == \"array\" and length > 0 and all(.[]; type == \"array\")) then .",
            "if true then .",
        ),
        (
            "if all($releases[]; type == \"object\" and (.tag_name | type) == \"string\") then .",
            "if true then .",
        ),
        (
            "if ($matches | length) == 0 then {state: \"absent\"}",
            "if true then {state: \"absent\"}",
        ),
        (
            "lookup=\"$(release_lookup)\"",
            "lookup='{\"state\":\"absent\"}'",
        ),
        (
            "elif [ \"$release_state\" = \"absent\" ]; then",
            "elif true; then",
        ),
        (
            "fi\n\n          [ \"$(remote_tag_sha)\" = \"$TAG_SHA\" ]",
            "fi\n\n          true # accept moved tag after publication",
        ),
        (
            "--verify-tag --target \"$TAG_SHA\"",
            "--target \"$TAG_SHA\"",
        ),
        ("--target \"$TAG_SHA\"", "--target \"$TAG\""),
        (
            "[ \"$(jq -r '.tagName' <<< \"$release\")\" = \"$TAG\" ]",
            "true # accept wrong release tag",
        ),
        (
            "[ \"$(jq -r '.isDraft' <<< \"$release\")\" = false ]",
            "true # allow draft release",
        ),
        (
            "[ \"$(jq -r '.isPrerelease' <<< \"$release\")\" = false ]",
            "true # allow prerelease",
        ),
        (
            "verify_known_assets \"$release\"\n            existing_directory",
            "true # accept unknown assets\n            existing_directory",
        ),
        (
            "while IFS= read -r -d '' remote; do",
            "for remote in $(jq -r '.assets[].name' <<< \"$release\"); do",
        ),
        (
            "jq -j '.assets[] | .name, \"\\u0000\"'",
            "jq -r '.assets[].name'",
        ),
        (
            "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$existing_directory\"",
            "true # skip existing asset download",
        ),
        (
            "if [ -e \"$existing_directory/$name\" ]; then",
            "if false; then",
        ),
        (
            "cmp --silent \"$file\" \"$existing_directory/$name\"",
            "true # accept changed existing asset",
        ),
        (
            "missing_files+=(\"$file\")",
            "missing_files+=(\"${release_files[@]}\")",
        ),
        (
            "gh release upload \"$TAG\" \"${missing_files[@]}\" --repo \"$GITHUB_REPOSITORY\"",
            "gh release upload \"$TAG\" \"${release_files[@]}\" --repo \"$GITHUB_REPOSITORY\"",
        ),
        (
            "gh release upload \"$TAG\" \"${missing_files[@]}\" --repo \"$GITHUB_REPOSITORY\"",
            "gh release upload \"$TAG\" \"${missing_files[@]}\" --repo \"$GITHUB_REPOSITORY\" --clobber",
        ),
        (
            "          verify_release \"$release\"\n          verify_known_assets \"$release\"\n          actual_names=",
            "          true\n          true\n          actual_names=",
        ),
        (
            "actual_names=\"$(jq -r '.assets[].name' <<< \"$release\" | tr -d '\\r' | sort)\"",
            "actual_names=\"$expected_names\"",
        ),
        (
            "[ \"$actual_names\" = \"$expected_names\" ]",
            "true # accept wrong asset set",
        ),
        (
            "[ \"$(ls -1A \"$verify_directory\" | sort)\" = \"$expected_names\" ]",
            "true # accept unexpected files",
        ),
        (
            "cmp --silent \"release-assets/$asset\" \"$verify_directory/$asset\"",
            "true # skip final binary comparison",
        ),
        (
            "cmp --silent \"release-assets/${asset}.sha256\" \"$verify_directory/${asset}.sha256\"",
            "true # skip final checksum comparison",
        ),
        (
            "sha256sum --check --strict \"${asset}.sha256\"",
            "true # skip final checksum verification",
        ),
    ] {
        let mutated = mutate_release(&workflow, before, after);
        assert!(
            release_contract(&mutated).is_err(),
            "release mutation accepted: {before}"
        );
    }
}
