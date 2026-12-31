use std::path::Path;

#[test]
fn native_release_documents_are_present() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));

    for document in [
        "README.md",
        "README-CN.md",
        "CHANGELOG.md",
        "docs/SCHEMA-VERSIONING.md",
        "docs/DEPLOYMENT.md",
        "docs/INSTALL.md",
        "docs/INSTALL-AGENT.md",
        "docs/ITERATION-BACKLOG.md",
        "docs/ACCEPTANCE-MATRIX.md",
        "docs/design/WORKBENCH.md",
    ] {
        assert!(
            root.join(document).is_file(),
            "missing document: {document}"
        );
    }
}
