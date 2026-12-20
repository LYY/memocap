use super::{before, require};

const WRITE_PROBE: &str = r#"gh api --method POST -f tag_name="$TAG" "repos/$GITHUB_REPOSITORY/releases/generate-notes" >/dev/null || { echo "unable to verify release write access for $GITHUB_REPOSITORY" >&2; return 1; }"#;

pub(super) fn validate(release: &str) -> Result<(), String> {
    for required in [
        "actions/download-artifact@v8",
        "pattern: release-*",
        "merge-multiple: true",
        "path: release-assets",
        "GH_TOKEN: ${{ github.token }}",
        "TAG: ${{ needs.validate.outputs.tag }}",
        "TAG_SHA: ${{ needs.validate.outputs.sha }}",
        "assets=(\n            memocap-x86_64-unknown-linux-gnu\n            memocap-aarch64-apple-darwin\n          )",
        "present=(release-assets/*)",
        "[ \"${#present[@]}\" -ne 4 ]",
        "if [ ! -f \"$path\" ] || [ -L \"$path\" ]; then",
        "if [ ! -f \"$binary\" ] || [ ! -f \"$checksum\" ]; then",
        r#"if ! printf '%s  %s\n' "$digest" "$asset" | cmp --silent - "$checksum"; then"#,
        "expected_names=\"$(printf '%s\\n' \"${release_files[@]##*/}\" | sort)\"",
        "remote_tag_sha() {",
        "gh api \"repos/$GITHUB_REPOSITORY/git/ref/tags/$TAG\"",
        "object_type=\"$(jq -r '.object.type' <<< \"$reference\")\"",
        "tag_object=\"$(gh api \"repos/$GITHUB_REPOSITORY/git/tags/$object_sha\")\"",
        "[ \"$(remote_tag_sha)\" = \"$TAG_SHA\" ]",
        "verify_release() {",
        "[ \"$(jq -r '.tagName' <<< \"$release\")\" = \"$TAG\" ]",
        "[ \"$(jq -r '.isDraft' <<< \"$release\")\" = false ]",
        "[ \"$(jq -r '.isPrerelease' <<< \"$release\")\" = false ]",
        "verify_known_assets() {",
        "while IFS= read -r -d '' remote; do",
        "done < <(jq -j '.assets[] | .name, \"\\u0000\"' <<< \"$release\")",
        "memocap-x86_64-unknown-linux-gnu|memocap-aarch64-apple-darwin|memocap-x86_64-unknown-linux-gnu.sha256|memocap-aarch64-apple-darwin.sha256) ;;",
        "release_lookup() {",
        "[ -n \"${GH_TOKEN:-}\" ]",
        "repository=\"$(gh api \"repos/$GITHUB_REPOSITORY\")\"",
        "[ \"$(jq -r '.full_name' <<< \"$repository\")\" = \"$GITHUB_REPOSITORY\" ]",
        WRITE_PROBE,
        "listing=\"$(gh api --paginate --slurp \"repos/$GITHUB_REPOSITORY/releases?per_page=100\")\"",
        "if (type == \"array\" and length > 0 and all(.[]; type == \"array\")) then .",
        "all($releases[]; type == \"object\" and (.tag_name | type) == \"string\")",
        "if ($matches | length) == 0 then {state: \"absent\"}",
        "elif ($matches | length) == 1 then",
        "{state: \"present\", release: {tagName: .tag_name, isDraft: .draft, isPrerelease: .prerelease, assets: [.assets[] | {name: .name}]}}",
        "else error(\"duplicate release entries for tag\") end",
        "lookup=\"$(release_lookup)\"",
        "release_state=\"$(jq -r '.state' <<< \"$lookup\")\"",
        "if [ \"$release_state\" = \"present\" ]; then",
        "release=\"$(jq -c '.release' <<< \"$lookup\")\"",
        "elif [ \"$release_state\" = \"absent\" ]; then\n            gh release create \"$TAG\"",
        "echo \"unexpected release lookup state for $TAG\" >&2",
        "verify_release \"$release\"",
        "verify_known_assets \"$release\"",
        "existing_directory=\"$(mktemp -d)\"",
        "if [ \"$(jq '.assets | length' <<< \"$release\")\" -gt 0 ]; then",
        "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$existing_directory\"",
        "if [ -e \"$existing_directory/$name\" ]; then",
        "if [ ! -f \"$existing_directory/$name\" ] || [ -L \"$existing_directory/$name\" ]; then",
        "cmp --silent \"$file\" \"$existing_directory/$name\"",
        "missing_files+=(\"$file\")",
        "if [ \"${#missing_files[@]}\" -gt 0 ]; then",
        "gh release upload \"$TAG\" \"${missing_files[@]}\" --repo \"$GITHUB_REPOSITORY\"",
        "gh release create \"$TAG\" \"${release_files[@]}\" --repo \"$GITHUB_REPOSITORY\" --verify-tag --target \"$TAG_SHA\" --title \"$TAG\" --generate-notes",
        "actual_names=\"$(jq -r '.assets[].name' <<< \"$release\" | tr -d '\\r' | sort)\"",
        "[ \"$actual_names\" = \"$expected_names\" ]",
        "verify_directory=\"$(mktemp -d)\"",
        "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$verify_directory\"",
        "[ \"$(ls -1A \"$verify_directory\" | sort)\" = \"$expected_names\" ]",
        "cmp --silent \"release-assets/$asset\" \"$verify_directory/$asset\"",
        "cmp --silent \"release-assets/${asset}.sha256\" \"$verify_directory/${asset}.sha256\"",
        "sha256sum --check --strict \"${asset}.sha256\"",
    ] {
        require(release, required)?;
    }

    for asset in [
        "memocap-x86_64-unknown-linux-gnu",
        "memocap-aarch64-apple-darwin",
    ] {
        require(release, asset)?;
        require(release, &format!("{asset}.sha256"))?;
    }

    if release.contains(".permissions.push") {
        return Err("repository push metadata cannot verify release write access".to_owned());
    }
    if release.matches("gh release create").count() != 1
        || release.matches("gh release upload").count() != 1
    {
        return Err("expected one release create and one missing-asset upload path".to_owned());
    }
    if release
        .matches("[ \"$(remote_tag_sha)\" = \"$TAG_SHA\" ]")
        .count()
        != 2
        || release.matches("verify_release \"$release\"").count() != 2
        || release.matches("verify_known_assets \"$release\"").count() != 2
    {
        return Err(
            "remote release identity and asset checks must run before and after reconciliation"
                .to_owned(),
        );
    }
    if release.contains("--clobber")
        || release.contains("gh release edit")
        || release.contains("sleep ")
        || release.contains("for attempt")
        || release.contains("for remote in $(")
        || release.contains("if release=\"$(gh release view")
    {
        return Err(
            "release publication may not overwrite assets, poll, or mutate release identity"
                .to_owned(),
        );
    }

    before(
        release,
        r#"if ! printf '%s  %s\n' "$digest" "$asset" | cmp --silent - "$checksum"; then"#,
        "[ \"$(remote_tag_sha)\" = \"$TAG_SHA\" ]",
    )?;
    before(
        release,
        "[ -n \"${GH_TOKEN:-}\" ]",
        "repository=\"$(gh api \"repos/$GITHUB_REPOSITORY\")\"",
    )?;
    before(
        release,
        "repository=\"$(gh api \"repos/$GITHUB_REPOSITORY\")\"",
        "[ \"$(jq -r '.full_name' <<< \"$repository\")\" = \"$GITHUB_REPOSITORY\" ]",
    )?;
    before(
        release,
        "[ \"$(jq -r '.full_name' <<< \"$repository\")\" = \"$GITHUB_REPOSITORY\" ]",
        WRITE_PROBE,
    )?;
    before(
        release,
        WRITE_PROBE,
        "listing=\"$(gh api --paginate --slurp \"repos/$GITHUB_REPOSITORY/releases?per_page=100\")\"",
    )?;
    before(
        release,
        "listing=\"$(gh api --paginate --slurp \"repos/$GITHUB_REPOSITORY/releases?per_page=100\")\"",
        "lookup=\"$(release_lookup)\"",
    )?;
    before(
        release,
        "[ \"$(remote_tag_sha)\" = \"$TAG_SHA\" ]",
        "lookup=\"$(release_lookup)\"",
    )?;
    before(
        release,
        "lookup=\"$(release_lookup)\"",
        "release_state=\"$(jq -r '.state' <<< \"$lookup\")\"",
    )?;
    before(
        release,
        "release_state=\"$(jq -r '.state' <<< \"$lookup\")\"",
        "if [ \"$release_state\" = \"present\" ]; then",
    )?;
    before(
        release,
        "if [ \"$release_state\" = \"present\" ]; then",
        "verify_release \"$release\"",
    )?;
    before(
        release,
        "elif [ \"$release_state\" = \"absent\" ]; then",
        "gh release create \"$TAG\"",
    )?;
    before(
        release,
        "verify_known_assets \"$release\"\n            existing_directory",
        "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$existing_directory\"",
    )?;
    before(
        release,
        "if [ \"$(jq '.assets | length' <<< \"$release\")\" -gt 0 ]; then",
        "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$existing_directory\"",
    )?;
    before(
        release,
        "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$existing_directory\"",
        "cmp --silent \"$file\" \"$existing_directory/$name\"",
    )?;
    before(
        release,
        "cmp --silent \"$file\" \"$existing_directory/$name\"",
        "missing_files+=(\"$file\")",
    )?;
    before(
        release,
        "missing_files+=(\"$file\")",
        "gh release upload \"$TAG\"",
    )?;
    before(
        release,
        "if [ \"${#missing_files[@]}\" -gt 0 ]; then",
        "gh release upload \"$TAG\"",
    )?;
    before(
        release,
        "gh release upload \"$TAG\"",
        "gh release create \"$TAG\"",
    )?;
    before(release, "gh release upload \"$TAG\"", "actual_names=")?;
    before(release, "gh release create \"$TAG\"", "actual_names=")?;
    before(
        release,
        "actual_names=",
        "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$verify_directory\"",
    )?;
    before(
        release,
        "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$verify_directory\"",
        "cmp --silent \"release-assets/$asset\" \"$verify_directory/$asset\"",
    )?;
    before(
        release,
        "gh release download \"$TAG\" --repo \"$GITHUB_REPOSITORY\" --dir \"$verify_directory\"",
        "sha256sum --check --strict \"${asset}.sha256\"",
    )?;
    Ok(())
}
