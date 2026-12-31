const CI_WORKFLOW: &str = include_str!("../.github/workflows/ci.yml");

fn job<'a>(workflow: &'a str, name: &str) -> &'a str {
    let marker = format!("  {name}:");
    let (_, remainder) = workflow
        .split_once(&marker)
        .unwrap_or_else(|| panic!("missing job {name}"));
    let end = remainder.match_indices('\n').find_map(|(index, _)| {
        let next = &remainder[index + 1..];
        (next.starts_with("  ") && !next.starts_with("   ")).then_some(index)
    });
    &remainder[..end.unwrap_or(remainder.len())]
}

fn permissions(section: &str, indent: usize) -> Vec<(&str, &str)> {
    let prefix = " ".repeat(indent);
    let (_, remainder) = section
        .split_once(&format!("{prefix}permissions:"))
        .expect("missing permissions map");
    let remainder = remainder
        .strip_prefix("\r\n")
        .or_else(|| remainder.strip_prefix('\n'))
        .expect("permissions must end with a line break");
    remainder
        .lines()
        .take_while(|line| line.starts_with(&format!("{prefix}  ")))
        .map(|line| {
            line.trim()
                .split_once(": ")
                .expect("permission must use key: value")
        })
        .collect()
}

fn step_running<'a>(section: &'a str, command: &str) -> &'a str {
    section
        .split("\n      - ")
        .find(|step| {
            step.lines()
                .any(|line| line.trim() == format!("run: {command}") || line.trim() == command)
        })
        .unwrap_or_else(|| panic!("missing command {command}"))
}

fn windows_workflow(workflow: &str) -> String {
    workflow.replace("\r\n", "\n").replace('\n', "\r\n")
}

#[test]
fn workflow_jobs_run_only_on_their_intended_events() {
    let workflow = CI_WORKFLOW.replace("\r\n", "\n");
    assert!(
        workflow.starts_with("name: CI\n\non:\n  push:\n    branches: [main]\n  pull_request:\n")
    );

    for name in ["test", "package-contract"] {
        let section = job(&workflow, name);
        let header = section.split_once("    steps:").expect("missing steps").0;
        assert!(!header.lines().any(|line| line.trim().starts_with("if:")));
    }

    let release_build = job(&workflow, "release-build");
    let header = release_build
        .split_once("    steps:")
        .expect("missing steps")
        .0;
    assert!(header
        .lines()
        .any(|line| line.trim() == "if: github.event_name == 'pull_request'"));
}

#[test]
fn package_contract_verifies_native_artifact_and_cli_parity() {
    let package_contract = job(CI_WORKFLOW, "package-contract");
    assert_eq!(permissions(package_contract, 4), vec![("contents", "read")]);
    for required in [
        "actionlint_1.7.12_linux_amd64.tar.gz",
        "8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8",
        "scripts/check-release.mjs",
        "version=\"$(awk -F'\"' '/^version = / {print $2; exit}' Cargo.toml)\"",
        "test -n \"$version\"",
        "printf 'tag=v%s\\n' \"$version\" >> \"$GITHUB_OUTPUT\"",
        "RELEASE_TAG: ${{ steps.release_tag.outputs.tag }}",
        "node --check scripts/evaluate-cli.mjs",
        "node --check scripts/compare-cli.mjs",
        "node --test tests/release-check.test.cjs tests/release-reconciliation.test.cjs",
        "cargo build --release --locked --bin memocap",
        "node --test tests/retrieval-evaluation/scoring.test.mjs tests/retrieval-evaluation/cli.test.mjs",
        "node scripts/evaluate-cli.mjs --binary \"$binary\" --split tuning --output \"$output\"",
        "node scripts/compare-cli.mjs tests/retrieval-evaluation/cli-08.expected.json \"$output\"",
    ] {
        assert!(
            package_contract.contains(required),
            "missing CI check {required}"
        );
    }
    assert!(
        !package_contract
            .lines()
            .any(|line| line.trim_start().starts_with("RELEASE_TAG: v")),
        "CI must derive RELEASE_TAG dynamically instead of hardcoding a version"
    );
    let actionlint = package_contract.find("actionlint").unwrap();
    let check_release = package_contract.find("scripts/check-release.mjs").unwrap();
    let build = package_contract
        .find("cargo build --release --locked --bin memocap")
        .unwrap();
    let evaluate = package_contract
        .find("node scripts/evaluate-cli.mjs --binary \"$binary\"")
        .unwrap();
    let compare = package_contract
        .find("node scripts/compare-cli.mjs tests/retrieval-evaluation/cli-08.expected.json")
        .unwrap();
    assert!(actionlint < check_release && check_release < build && build < evaluate);
    assert!(evaluate < compare);
    for retired in [
        "node scripts/test-node-contracts.mjs",
        "npm pack",
        "npm ci",
        "bin/cli.cjs",
    ] {
        assert!(
            !package_contract.contains(retired),
            "retired CI check {retired}"
        );
    }
}

#[test]
fn package_contract_accepts_windows_crlf_checkout() {
    let windows_workflow = windows_workflow(CI_WORKFLOW);

    let package_contract = job(&windows_workflow, "package-contract");

    assert_eq!(permissions(package_contract, 4), vec![("contents", "read")]);
}

#[test]
fn platform_matrices_build_only_supported_native_targets() {
    for workflow in [CI_WORKFLOW.to_string(), windows_workflow(CI_WORKFLOW)] {
        let test = job(&workflow, "test").replace("\r\n", "\n");
        assert!(test.contains("os: [ubuntu-latest, macos-latest]"));
        assert!(!test.contains("windows-latest"));

        let release_build = job(&workflow, "release-build").replace("\r\n", "\n");
        assert!(release_build.contains("target: x86_64-unknown-linux-gnu"));
        assert!(release_build.contains("target: aarch64-apple-darwin"));
        assert!(!release_build.contains("windows"));
        assert!(!release_build.contains("windows-latest"));
    }
}

#[test]
fn platform_matrix_removes_npm_host_and_evidence_steps() {
    for workflow in [CI_WORKFLOW.to_string(), windows_workflow(CI_WORKFLOW)] {
        let test = job(&workflow, "test").replace("\r\n", "\n");
        for retired in [
            "npm ci",
            "cache: npm",
            "package-lock.json",
            "actions/upload-artifact",
            "MEMOCAP_OPENCODE_INTEGRATION",
            "MEMOCAP_TEST_HOST_EVIDENCE",
            "tests/opencode-v1.integration.test.cjs",
            "tests/plugin-organization-native.test.cjs",
            "node scripts/test-node-contracts.mjs",
        ] {
            assert!(!test.contains(retired), "retired test-job step {retired}");
        }
        assert!(test.contains("node-version: \"24\""));
        assert!(!test.contains("cache:"));
    }
}

#[test]
fn native_build_precedes_rust_tests_and_isolated_binary_checks() {
    let test = job(CI_WORKFLOW, "test").replace("\r\n", "\n");

    let build = step_running(&test, "cargo build --locked --bin memocap");
    assert!(build.lines().any(|line| line.trim() == "id: native_build"));
    let commands = [
        "cargo build --locked --bin memocap",
        "cargo test --locked",
        "node --test tests/retrieval-evaluation/scoring.test.mjs tests/retrieval-evaluation/cli.test.mjs",
    ];
    for pair in commands.windows(2) {
        assert!(test.find(pair[0]).unwrap() < test.find(pair[1]).unwrap());
    }
    for command in commands {
        assert_eq!(test.matches(command).count(), 1);
    }
    let smoke = test
        .split("      - name: Smoke isolated native binary")
        .nth(1)
        .expect("missing isolated native smoke step");
    for required in [
        "env -i PATH=\"$PATH\"",
        "MEMOCAP_DB=",
        "status --read-only --json",
        "remember \"CI smoke\" --json",
        "recall \"CI smoke\" --json",
        "mktemp -d",
        "repo_root=\"$PWD\"",
        "clean_path=\"$home/empty-path\"",
        "mkdir -p \"$clean_path\" \"$home/unrelated\"",
        "cd \"$home/unrelated\"",
        "exec env -i PATH=\"$clean_path\" HOME=\"$home\" MEMOCAP_DB=\"$db\" \"$binary\" web",
        "grep -Eq '^http://127\\.0\\.0\\.1:[0-9]+$' <<< \"$origin\"",
        "curl --noproxy '*' --fail --silent --show-error \"$origin/\" | cmp - \"$repo_root/web/index.html\"",
        "for asset in app.js api.js memories.js search.js activity.js analytics.js components.js inbox.js styles.css; do",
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
    ] {
        assert!(
            smoke.contains(required),
            "missing isolated check {required}"
        );
    }
    let missing = smoke
        .find("web_smoke \"$home/missing.db\" not_initialized")
        .unwrap();
    let ready = smoke.find("web_smoke \"$home/smoke.db\" ready").unwrap();
    assert!(missing < ready);
}

#[test]
fn rust_gates_retain_default_failure_semantics() {
    let test = job(CI_WORKFLOW, "test").replace("\r\n", "\n");

    for command in [
        "cargo fmt --check",
        "cargo clippy --locked --all-targets -- -D warnings",
        "cargo build --locked --bin memocap",
        "cargo test --locked",
    ] {
        let step = step_running(&test, command);

        assert!(!step.lines().any(|line| line.trim().starts_with("if:")));
    }
    assert!(!CI_WORKFLOW.contains("continue-on-error:"));
}
