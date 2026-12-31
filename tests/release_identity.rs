use std::process::Command;

#[test]
fn cargo_package_has_native_cli_identity() {
    assert_eq!(env!("CARGO_PKG_NAME"), "memocap");
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.11.0");
    assert_eq!(
        env!("CARGO_PKG_DESCRIPTION"),
        "Local-first SQLite memory CLI"
    );
    assert_eq!(
        env!("CARGO_PKG_REPOSITORY"),
        "https://github.com/LYY/memocap"
    );
}

#[test]
fn native_cli_version_and_help_match_cargo_identity() {
    let version = Command::new(env!("CARGO_BIN_EXE_memocap"))
        .arg("--version")
        .output()
        .expect("run memocap --version");
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        format!("memocap {}", env!("CARGO_PKG_VERSION"))
    );

    let help = Command::new(env!("CARGO_BIN_EXE_memocap"))
        .arg("--help")
        .output()
        .expect("run memocap --help");
    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("Local-first SQLite memory CLI"));
    assert!(!help.to_ascii_lowercase().contains("opencode"));
}
