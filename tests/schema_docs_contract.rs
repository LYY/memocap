use std::path::Path;

#[test]
fn native_release_documents_are_present() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));

    for document in ["docs/SCHEMA-VERSIONING.md", "docs/DEPLOYMENT.md"] {
        assert!(
            root.join(document).is_file(),
            "missing document: {document}"
        );
    }
}
