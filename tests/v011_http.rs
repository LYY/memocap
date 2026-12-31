use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

use serde_json::Value;

fn memocap(root: &Path, database: &Path) -> Command {
    let root = root.canonicalize().unwrap();
    let parent = database.parent().unwrap().canonicalize().unwrap();
    assert!(parent.starts_with(&root));
    let database = parent.join(database.file_name().unwrap());
    assert!(!database.symlink_metadata().is_ok_and(|m| m.is_symlink()));
    let mut command = Command::new(env!("CARGO_BIN_EXE_memocap"));
    command
        .env_clear()
        .current_dir(&root)
        .env("MEMOCAP_DB", database);
    for key in [
        "HOME",
        "MEMOCAP_HOME",
        "MEMOCAP_DATA_DIR",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        command.env(key, &root);
    }
    command
}

struct Server(Child, String);

impl Server {
    fn start(root: &Path, database: &Path) -> Self {
        let mut server = Self(
            memocap(root, database)
                .arg("web")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
            String::new(),
        );
        let mut stdout = BufReader::new(server.0.stdout.take().unwrap());
        stdout.read_line(&mut server.1).unwrap();
        server.1 = server
            .1
            .trim()
            .strip_prefix("http://127.0.0.1:")
            .and_then(|port| port.parse::<u16>().ok())
            .map(|port| format!("127.0.0.1:{port}"))
            .unwrap();
        server
    }

    fn get(&self, path: &str) -> (u16, Value) {
        self.request(path, None)
    }

    fn request(&self, path: &str, post: Option<(&str, &str)>) -> (u16, Value) {
        let mut stream = TcpStream::connect(&self.1).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let method = if post.is_some() { "POST" } else { "GET" };
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: {}\r\nOrigin: http://{}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nConnection: close\r\n", self.1, self.1).unwrap();
        if let Some((csrf, body)) = post {
            write!(stream, "X-Memocap-CSRF: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        } else {
            write!(stream, "\r\n").unwrap();
        }
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        (
            status,
            serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}: {response}")),
        )
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Err(error) = self.0.kill() {
            eprintln!("stopping fixture server: {error}");
        }
        if let Err(error) = self.0.wait() {
            eprintln!("reaping fixture server: {error}");
        }
    }
}

#[test]
fn workbench_rejects_database_replaced_inside_original_parent() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("library.db");
    let replacement = directory.path().join("replacement.db");
    for (file, marker) in [
        (&db, "original library marker"),
        (&replacement, "replacement library marker"),
    ] {
        let output = memocap(directory.path(), file)
            .args(["remember", "--universal", "--json", marker])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let server = Server::start(directory.path(), &db);
    let (status, body) = server.get("/api/memories");
    assert_eq!(status, 200);
    assert_eq!(body["items"][0]["summary"], "original library marker");
    fs::rename(&db, directory.path().join("original.db")).unwrap();
    fs::rename(replacement, &db).unwrap();

    let (status, body) = server.get("/api/memories");
    assert_eq!(status, 503, "{body}");
    assert_eq!(body["code"], "unavailable");
}

#[test]
fn candidate_preview_is_read_only_and_confirmation_has_persistent_result() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("library.db");
    let mut child = memocap(directory.path(), &db)
        .args(["capture", "propose", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &serde_json::json!({
        "source_event":"http/fixture", "policy":"review-v1", "placement":"universal",
        "kind":"solution", "topic":"http-review", "body":"Original candidate text.", "environment":"test",
        "evidence":[{"kind":"test","ref":"fixture/http","result":"passed"}],
        "trigger":"verified_fix","origin":"explicit_user_request","applicability":"test only",
        "verified_at":"2026-12-28T00:00:00Z","version":"0.11"
    })).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let seed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let id = seed["candidate"]["id"].as_str().unwrap();
    let server = Server::start(directory.path(), &db);
    let (_, bootstrap) = server.get("/api/bootstrap");
    let csrf = bootstrap["csrf"].as_str().unwrap();
    let reader =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let counts = || {
        reader.query_row(
        "SELECT (SELECT count(*) FROM memories),(SELECT count(*) FROM mutation_results),(SELECT count(*) FROM activity_events)",
        [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
    ).unwrap()
    };
    let before = counts();
    let (status, page) = server.get("/api/candidates?state=pending&limit=1");
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["items"][0]["id"], id);
    let preview_path = format!("/api/candidates/{id}/preview");
    let review_path = format!("/api/candidates/{id}/review");
    let draft = r#"{"decision":"edit","body":"Edited candidate text."}"#;
    let (status, preview) = server.request(&preview_path, Some((csrf, draft)));
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["after"], "Edited candidate text.");
    assert_eq!(counts(), before);
    let key = "a3b9b6b6-9e52-4aca-9c7d-456789abcdef";
    let confirm = serde_json::json!({"decision":"edit", "body":"Edited candidate text.", "operation_id":key,
        "preview_version":preview["preview_version"], "preview_token":preview["preview_token"]});
    assert_eq!(
        server
            .request(&review_path, Some(("", &confirm.to_string())))
            .0,
        403
    );
    assert_eq!(counts(), before);
    let (status, result) = server.request(&review_path, Some((csrf, &confirm.to_string())));
    assert_eq!(status, 200, "{result}");
    assert_eq!(result["candidate"]["status"], "edited");
    let (status, readback) = server.get(&format!("/api/operations/{key}"));
    assert_eq!(status, 200, "{readback}");
    assert_eq!(readback["result_code"], "committed");
    assert_eq!(readback["revision"]["memory_id"], "1");
    assert_eq!(
        server
            .request(&review_path, Some((csrf, &confirm.to_string())))
            .0,
        200
    );
    let after = counts();
    assert_eq!((after.0, after.1), (before.0 + 1, before.1 + 1));
}

#[test]
fn revision_history_is_scoped_and_restore_leaves_replacement_active() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("library.db");
    for body in ["Original D record.", "Verified B replacement."] {
        let output = memocap(directory.path(), &db)
            .args(["remember", "--universal", "--json", body])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let server = Server::start(directory.path(), &db);
    let (_, bootstrap) = server.get("/api/bootstrap");
    let csrf = bootstrap["csrf"].as_str().unwrap();
    let history = "/api/memories/1/history?placement=universal";
    let path = "/api/memories/1/revise";
    let (status, initial) = server.get(history);
    assert_eq!(status, 200, "{initial}");
    assert_eq!(initial["items"][0]["revision"], "1");
    assert_eq!(
        server
            .get("/api/memories/1/history?placement=domain:nonexistent")
            .0,
        404
    );
    let change = serde_json::json!({"placement":"universal", "expected_revision":"1",
        "operation_id":"a3b9b6b6-9e52-4aca-9c7d-456789abcdea", "action":"supersede",
        "target_memory_id":"2", "target_revision":"1", "reason":"Verified replacement"});
    assert_eq!(server.request(path, Some(("", &change.to_string()))).0, 403);
    let (status, superseded) = server.request(path, Some((csrf, &change.to_string())));
    assert_eq!(status, 200, "{superseded}");
    assert_eq!(superseded["revision"]["state"], "superseded");
    let restore = |revision: &str, key: &str| {
        serde_json::json!({"placement":"universal",
        "expected_revision":revision, "operation_id":key, "action":"restore",
        "restore_revision":"1", "reason":"Return to review"})
    };
    assert_eq!(
        server
            .request(
                path,
                Some((
                    csrf,
                    &restore("1", "a3b9b6b6-9e52-4aca-9c7d-456789abcdeb").to_string()
                ))
            )
            .0,
        409
    );
    let latest = restore("2", "a3b9b6b6-9e52-4aca-9c7d-456789abcdec");
    let (status, restored) = server.request(path, Some((csrf, &latest.to_string())));
    assert_eq!(status, 200, "{restored}");
    assert_eq!(restored["revision"]["state"], "needs_review");
    let (status, latest) = server.get(history);
    assert_eq!(status, 200, "{latest}");
    assert_eq!(latest["current"]["revision"], "3");
    assert_eq!(
        latest["items"].as_array().unwrap().last().unwrap()["content"],
        "Original D record."
    );
    let (status, page) = server.get("/api/memories?state=needs_review");
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["items"][0]["id"], "1");
    let (_, active) = server.get("/api/memories");
    assert_eq!(active["items"].as_array().unwrap().len(), 1);
    assert_eq!(active["items"][0]["id"], "2");
}

#[test]
fn workbench_cannot_read_or_restore_history_from_a_previous_placement() {
    use memocap::{revision, scope::PlacementId, store};

    let fixture = tempfile::tempdir().unwrap();
    let db = fixture.path().join("library.db");
    let mut connection = store::open(&db).unwrap();
    let origin = PlacementId::Universal;
    let repository = format!("repository:{}", "b".repeat(64)).parse().unwrap();
    let domain = "restore-destination".parse().unwrap();
    store::create_domain(&mut connection, &domain).unwrap();
    store::attach_domain(&mut connection, &repository, &domain, None).unwrap();
    let destination = PlacementId::Domain(domain);
    let id = store::remember_at(
        &connection,
        &origin,
        "Original placement marker",
        "note",
        "",
        store::RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();
    revision::revise(
        &connection,
        &revision::RevisionRequest::edit(
            id,
            origin.clone(),
            1,
            "fixture-edit",
            "Current placement marker",
        ),
    )
    .unwrap();
    let movement = store::CopyMoveRequest::prepare(
        repository,
        store::CopyMoveInput {
            action: store::CopyMoveAction::Move,
            memory_id: id,
            from: origin,
            to: destination.clone(),
            operation_id: None,
            applicability_note: None,
        },
    )
    .unwrap();
    store::copy_move(&mut connection, movement).unwrap();
    let server = Server::start(fixture.path(), &db);
    let (_, bootstrap) = server.get("/api/bootstrap");
    let csrf = bootstrap["csrf"].as_str().unwrap();
    assert_eq!(
        server
            .get(&format!("/api/memories/{id}/history?placement=universal"))
            .0,
        404
    );
    let (status, history) = server.get(&format!(
        "/api/memories/{id}/history?placement={destination}"
    ));
    assert_eq!(status, 200, "{history}");
    assert_eq!(history["current"]["revision"], "3");
    assert_eq!(history["items"].as_array().unwrap().len(), 1);
    assert!(!history.to_string().contains("Original placement marker"));
    let request = serde_json::json!({"placement":destination.to_string(), "expected_revision":"3", "action":"restore",
        "restore_revision":"1", "operation_id":"a3b9b6b6-9e52-4aca-9c7d-456789abcded", "reason":"Try out-of-placement restore"});
    let (status, result) = server.request(
        &format!("/api/memories/{id}/revise"),
        Some((csrf, &request.to_string())),
    );
    assert_eq!(status, 404, "{result}");
    assert_eq!(
        revision::current(&connection, id, &destination)
            .unwrap()
            .revision,
        3
    );
    assert_eq!(
        server
            .get("/api/operations/a3b9b6b6-9e52-4aca-9c7d-456789abcded")
            .0,
        404
    );
}
