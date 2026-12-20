use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::TempDir;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

struct WebProcess {
    child: std::process::Child,
    stderr: Option<std::process::ChildStderr>,
    base: String,
    _home: TempDir,
    _tmp: TempDir,
}

impl WebProcess {
    fn start() -> Self {
        Self::start_with_db(None)
    }

    fn start_with_db(db: Option<&Path>) -> Self {
        let home = tempfile::tempdir().expect("isolated HOME");
        let tmp = tempfile::tempdir().expect("isolated TMPDIR");
        let mut command = Command::new(env!("CARGO_BIN_EXE_memocap"));
        command
            .arg("web")
            .env("HOME", home.path())
            .env("TMPDIR", tmp.path())
            .env_remove("MEMOCAP_ADDR")
            .env_remove("MEMOCAP_URL")
            .env_remove("MEMOCAP_ADDRESS")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(db) = db {
            command.env("MEMOCAP_DB", db);
        } else {
            command.env_remove("MEMOCAP_DB");
        }
        let mut child = command.spawn().expect("start web");
        let stdout = child.stdout.take().expect("stdout");
        let mut line = String::new();
        BufReader::new(stdout)
            .read_line(&mut line)
            .expect("URL line");
        let base = line.trim().to_owned();
        assert!(base.starts_with("http://127.0.0.1:"), "{base:?}");
        let stderr = child.stderr.take();
        Self {
            child,
            stderr,
            base,
            _home: home,
            _tmp: tmp,
        }
    }

    fn request(&self, request: &str) -> String {
        let url = self.base.strip_prefix("http://").expect("http URL");
        let mut stream = TcpStream::connect(url).expect("connect web");
        stream.write_all(request.as_bytes()).expect("write request");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .expect("read timeout");
        let mut bytes = Vec::new();
        loop {
            let mut chunk = [0_u8; 4096];
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(length) => bytes.extend_from_slice(&chunk[..length]),
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        || error.kind() == std::io::ErrorKind::TimedOut =>
                {
                    break
                }
                Err(error) => panic!("read response: {error}"),
            }
        }
        String::from_utf8(bytes).expect("UTF-8 response")
    }

    fn diagnostic(&mut self) -> String {
        let status = self.child.try_wait();
        let error = if status.as_ref().is_ok_and(Option::is_some) {
            let mut error = String::new();
            if let Some(stderr) = self.stderr.as_mut() {
                let _ = stderr.read_to_string(&mut error);
            }
            error
        } else {
            "child still running".to_owned()
        };
        format!("status={status:?}, stderr={error}")
    }

    fn host(&self) -> &str {
        self.base.strip_prefix("http://").expect("http URL")
    }

    fn get(&self, path: &str) -> String {
        self.request(&format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nConnection: close\r\n\r\n",
            self.host(), self.base
        ))
    }

    fn post(&self, path: &str, body: &str, csrf: &str) -> String {
        self.request(&format!(
            "POST {path} HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nX-Memocap-CSRF: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.host(), self.base, body.len()
        ))
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for WebProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn logical_database_snapshot(path: &Path) -> String {
    let connection =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open logical snapshot");
    connection
        .execute_batch("BEGIN")
        .expect("pin logical snapshot");
    let tables = connection
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .expect("list tables")
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query tables")
        .collect::<Result<Vec<_>, _>>()
        .expect("read tables");
    let mut snapshot = Vec::new();
    for table in std::iter::once("sqlite_master".to_owned()).chain(tables) {
        let quoted = table.replace('"', "\"\"");
        let mut statement = connection
            .prepare(&format!("SELECT * FROM \"{quoted}\""))
            .expect("prepare logical snapshot");
        let columns = statement.column_count();
        let mut rows = statement.query([]).expect("query logical snapshot");
        let mut values = Vec::new();
        while let Some(row) = rows.next().expect("read logical snapshot row") {
            let mut row_values = Vec::new();
            for column in 0..columns {
                row_values.push(format!(
                    "{:?}",
                    row.get_ref(column).expect("read logical snapshot value")
                ));
            }
            values.push(serde_json::to_string(&row_values).expect("serialize logical snapshot"));
        }
        values.sort();
        snapshot.push((table, values));
    }
    serde_json::to_string(&snapshot).expect("serialize database snapshot")
}

#[test]
fn web_prints_loopback_url_before_serving() {
    let mut process = WebProcess::start();
    let response = process.request(&format!(
        "GET / HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        process.base.trim_start_matches("http://")
    ));
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "response={response:?}, {}",
        process.diagnostic()
    );
    let headers = response.split_once("\r\n\r\n").expect("response headers").0;
    let headers = headers.to_ascii_lowercase();
    assert!(headers.contains("content-security-policy: default-src 'none'"));
    assert!(headers.contains("cache-control: no-store"));
}

#[test]
fn static_asset_boundary_allows_only_the_frozen_whitelist() {
    let process = WebProcess::start();
    for asset in [
        "app.js",
        "api.js",
        "memories.js",
        "search.js",
        "activity.js",
        "analytics.js",
        "components.js",
        "styles.css",
    ] {
        let response = process.request(&format!(
            "GET /assets/{asset} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            process.host()
        ));
        assert!(response.starts_with("HTTP/1.1 200"), "{asset}: {response}");
    }
    let unknown = process.request(&format!(
        "GET /assets/not-allowlisted.js HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        process.host()
    ));
    assert!(unknown.starts_with("HTTP/1.1 404"), "{unknown}");
}

#[test]
fn api_requires_same_origin_proof_and_bootstrap_never_uses_url_token() {
    let mut process = WebProcess::start();
    let host = process.base.trim_start_matches("http://").to_owned();
    let missing = process.request(&format!(
        "GET /api/bootstrap HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    ));
    assert!(
        missing.starts_with("HTTP/1.1 403"),
        "{missing}, {}",
        process.diagnostic()
    );
    let bootstrap = process.request(&format!("GET /api/bootstrap HTTP/1.1\r\nHost: {host}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nConnection: close\r\n\r\n"));
    assert!(bootstrap.starts_with("HTTP/1.1 200"), "{bootstrap}");
    assert!(!bootstrap.contains("http://127.0.0.1:"));
    assert!(!bootstrap.contains("localStorage"));
}

#[test]
fn forged_host_duplicate_host_and_cross_origin_are_rejected() {
    let mut process = WebProcess::start();
    let host = process.base.trim_start_matches("http://").to_owned();
    let forged = process.request("GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(
        forged.starts_with("HTTP/1.1 403"),
        "{forged}, {}",
        process.diagnostic()
    );
    let duplicate = process.request(&format!(
        "GET / HTTP/1.1\r\nHost: {host}\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    ));
    assert!(duplicate.starts_with("HTTP/1.1 403"), "{duplicate}");
    let cross_origin = process.request(&format!("GET /api/status HTTP/1.1\r\nHost: {host}\r\nOrigin: null\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nConnection: close\r\n\r\n"));
    assert!(cross_origin.starts_with("HTTP/1.1 403"), "{cross_origin}");
}

#[test]
fn missing_database_reports_readiness_without_creating_the_path() {
    let directory = tempfile::tempdir().expect("database directory");
    let database = directory.path().join("missing.db");
    let process = WebProcess::start_with_db(Some(&database));
    let response = process.get("/api/status");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let body = response.split_once("\r\n\r\n").expect("body").1;
    let value: serde_json::Value = serde_json::from_str(body).expect("status JSON");
    assert_eq!(value["readiness"], "not_initialized");
    assert_eq!(value["database"], "missing.db");
    assert!(
        !database.exists(),
        "readiness must not initialize the database"
    );
}

#[test]
fn initialized_database_exposes_read_pages_and_confirmed_activity_cleanup() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let database = directory.path().join("fixture.db");
    for content in ["first workbench memory", "second workbench memory"] {
        let output = Command::new(env!("CARGO_BIN_EXE_memocap"))
            .args(["remember", content, "--universal", "--json"])
            .env("MEMOCAP_DB", &database)
            .env("HOME", directory.path())
            .env("TMPDIR", directory.path())
            .env_remove("MEMOCAP_ADDR")
            .env_remove("MEMOCAP_URL")
            .env_remove("MEMOCAP_ADDRESS")
            .output()
            .expect("seed memory");
        assert!(output.status.success(), "{output:?}");
    }

    let process = WebProcess::start_with_db(Some(&database));
    let bootstrap = process.get("/api/bootstrap");
    assert!(bootstrap.starts_with("HTTP/1.1 200"), "{bootstrap}");
    let bootstrap_body = bootstrap.split_once("\r\n\r\n").expect("body").1;
    let csrf = serde_json::from_str::<serde_json::Value>(bootstrap_body).unwrap()["csrf"]
        .as_str()
        .expect("CSRF")
        .to_owned();
    assert_eq!(csrf.len(), 64);
    assert!(!process.base.contains(&csrf));

    let status = process.get("/api/status");
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(status.split_once("\r\n\r\n").unwrap().1)
            .unwrap()["readiness"],
        "ready"
    );

    let placements = process.get("/api/placements");
    assert!(placements.starts_with("HTTP/1.1 200"), "{placements}");
    let page = process.get("/api/memories?placement=universal&limit=1&offset=0");
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    let page_value: serde_json::Value =
        serde_json::from_str(page.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(page_value["items"].as_array().unwrap().len(), 1);
    assert_eq!(page_value["limit"], 1);
    assert_eq!(page_value["offset"], 0);
    assert_eq!(page_value["has_more"], true);
    let memory_id = page_value["items"][0]["id"].as_str().unwrap().to_owned();
    let detail = process.get(&format!("/api/memories/{memory_id}?placement=universal"));
    assert!(detail.starts_with("HTTP/1.1 200"), "{detail}");
    let detail_value: serde_json::Value =
        serde_json::from_str(detail.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(detail_value["memory"]["id"], memory_id);
    assert!(detail_value["memory"]["id"].is_string());

    let search = process.post("/api/search", r#"{"query":"workbench","limit":1}"#, &csrf);
    assert!(search.starts_with("HTTP/1.1 200"), "{search}");
    let search_value: serde_json::Value =
        serde_json::from_str(search.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(search_value["returned_count"], 1);
    assert!(search_value["returned_ids"][0].is_string());

    let activity =
        process.get("/api/activity?phase=write&as_of=2999-01-01T00%3A00%3A00Z&limit=1&offset=0");
    assert!(activity.starts_with("HTTP/1.1 200"), "{activity}");
    let activity_value: serde_json::Value =
        serde_json::from_str(activity.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(activity_value["limit"], 1);
    assert_eq!(activity_value["offset"], 0);
    assert!(activity_value["items"].as_array().unwrap().len() <= 1);
    let operation_id = activity_value["items"][0]["operation_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(activity_value["items"][0]["sequence"].is_string());
    let activity_again =
        process.get("/api/activity?phase=write&as_of=2999-01-01T00%3A00%3A00Z&limit=1&offset=0");
    assert_eq!(
        activity.split_once("\r\n\r\n").unwrap().1,
        activity_again.split_once("\r\n\r\n").unwrap().1
    );
    let activity_detail = process.get(&format!(
        "/api/activity/{operation_id}?phase=write&as_of=2999-01-01T00%3A00%3A00Z"
    ));
    assert!(
        activity_detail.starts_with("HTTP/1.1 200"),
        "{activity_detail}"
    );
    let analytics = process.get("/api/analytics?from=2000-01-01T00%3A00%3A00Z&to=2999-01-01T00%3A00%3A00Z&as_of=2999-01-01T00%3A00%3A00Z");
    assert!(analytics.starts_with("HTTP/1.1 200"), "{analytics}");
    let analytics_body = analytics.split_once("\r\n\r\n").unwrap().1;
    assert!(
        serde_json::from_str::<serde_json::Value>(analytics_body).unwrap()["snapshot"].is_object()
    );
    let drilldown_missing_revision = process.get(&format!(
        "/api/activity/{operation_id}?metric=write_inserted&role=numerator&as_of=2999-01-01T00%3A00%3A00Z"
    ));
    assert!(
        drilldown_missing_revision.starts_with("HTTP/1.1 400"),
        "{drilldown_missing_revision}"
    );

    let before_cleanup = page_value;
    let preview = process.post(
        "/api/activity/cleanup/preview",
        r#"{"from":"2000-01-01T00:00:00Z","to":"2999-01-01T00:00:00Z"}"#,
        &csrf,
    );
    assert!(preview.starts_with("HTTP/1.1 200"), "{preview}");
    let preview_value: serde_json::Value =
        serde_json::from_str(preview.split_once("\r\n\r\n").unwrap().1).unwrap();
    let preview_id = preview_value["preview_id"].as_str().unwrap();
    let cancelled = process.post(
        "/api/activity/cleanup/cancel",
        &format!(r#"{{"preview_id":"{preview_id}"}}"#),
        &csrf,
    );
    assert!(cancelled.starts_with("HTTP/1.1 200"), "{cancelled}");
    let after_cancel = process.get("/api/memories?placement=universal&limit=1&offset=0");
    let after_cancel_value: serde_json::Value =
        serde_json::from_str(after_cancel.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(after_cancel_value, before_cleanup);

    let preview = process.post(
        "/api/activity/cleanup/preview",
        r#"{"from":"2000-01-01T00:00:00Z","to":"2999-01-01T00:00:00Z"}"#,
        &csrf,
    );
    let preview_value: serde_json::Value =
        serde_json::from_str(preview.split_once("\r\n\r\n").unwrap().1).unwrap();
    let preview_id = preview_value["preview_id"].as_str().unwrap();
    let confirmed = process.post(
        "/api/activity/cleanup/confirm",
        &format!(r#"{{"from":"2000-01-01T00:00:00Z","to":"2999-01-01T00:00:00Z","preview_id":"{preview_id}","confirmation":true}}"#),
        &csrf,
    );
    assert!(confirmed.starts_with("HTTP/1.1 200"), "{confirmed}");
    let after_confirm = process.get("/api/memories?placement=universal&limit=1&offset=0");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(after_confirm.split_once("\r\n\r\n").unwrap().1)
            .unwrap(),
        before_cleanup
    );
}

#[test]
fn request_validation_rejects_unsafe_forms_and_unknown_routes() {
    let process = WebProcess::start();
    let host = process.host().to_owned();
    let origin = process.base.clone();
    let bootstrap = process.get("/api/bootstrap");
    let csrf =
        serde_json::from_str::<serde_json::Value>(bootstrap.split_once("\r\n\r\n").unwrap().1)
            .unwrap()["csrf"]
            .as_str()
            .unwrap()
            .to_owned();
    let wrong_fetch = process.request(&format!(
        "GET /api/status HTTP/1.1\r\nHost: {host}\r\nSec-Fetch-Site: same-site\r\nX-Memocap-Request: 1\r\nConnection: close\r\n\r\n"
    ));
    assert!(wrong_fetch.starts_with("HTTP/1.1 403"), "{wrong_fetch}");
    let null_origin = process.request(&format!(
        "GET /api/status HTTP/1.1\r\nHost: {host}\r\nOrigin: null\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nConnection: close\r\n\r\n"
    ));
    assert!(null_origin.starts_with("HTTP/1.1 403"), "{null_origin}");
    let wrong_csrf = process.request(&format!(
        "POST /api/search HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nX-Memocap-CSRF: {csrf}\r\nContent-Type: application/json\r\nContent-Length: 13\r\nConnection: close\r\n\r\n{{\"query\":\"x\"}}"
    ));
    assert!(wrong_csrf.starts_with("HTTP/1.1 503"), "{wrong_csrf}");
    let wrong_csrf = process.request(&format!(
        "POST /api/search HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nX-Memocap-CSRF: wrong-token\r\nContent-Type: application/json\r\nContent-Length: 13\r\nConnection: close\r\n\r\n{{\"query\":\"x\"}}"
    ));
    assert!(wrong_csrf.starts_with("HTTP/1.1 403"), "{wrong_csrf}");
    let form = process.request(&format!(
        "POST /api/search HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nX-Memocap-CSRF: {csrf}\r\nContent-Type: text/plain\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx"
    ));
    assert!(form.starts_with("HTTP/1.1 400"), "{form}");
    let query_post = process.request(&format!(
        "POST /api/search?unexpected=1 HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nX-Memocap-CSRF: {csrf}\r\nContent-Type: application/json\r\nContent-Length: 13\r\nConnection: close\r\n\r\n{{\"query\":\"x\"}}"
    ));
    assert!(query_post.starts_with("HTTP/1.1 400"), "{query_post}");
    let duplicate_content_type = process.request(&format!(
        "POST /api/search HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nX-Memocap-CSRF: {csrf}\r\nContent-Type: application/json\r\nContent-Type: application/json\r\nContent-Length: 13\r\nConnection: close\r\n\r\n{{\"query\":\"x\"}}"
    ));
    assert!(
        duplicate_content_type.starts_with("HTTP/1.1 400"),
        "{duplicate_content_type}"
    );
    let unknown = process.request(&format!(
        "GET /not-a-route HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    ));
    assert!(unknown.starts_with("HTTP/1.1 404"), "{unknown}");
    let traversal = process.request(&format!(
        "GET /assets/../app.js HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    ));
    assert!(traversal.starts_with("HTTP/1.1 404"), "{traversal}");
    let method = process.request(&format!(
        "PUT / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    ));
    assert!(method.starts_with("HTTP/1.1 405"), "{method}");
    let oversized = "x".repeat(64 * 1024 + 1);
    let oversized_request = format!(
        "POST /api/search HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nX-Memocap-CSRF: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{oversized}",
        oversized.len()
    );
    let oversized_response = process.request(&oversized_request);
    assert!(
        oversized_response.starts_with("HTTP/1.1 413"),
        "{oversized_response}"
    );
}

#[test]
fn upgrade_database_is_reported_as_ready_http_with_distinct_state() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let database = directory.path().join("upgrade.db");
    let connection = rusqlite::Connection::open(&database).expect("upgrade fixture");
    connection
        .execute_batch(include_str!("fixtures/schema-2.2.sql"))
        .expect("schema 2.2 fixture");
    drop(connection);
    let process = WebProcess::start_with_db(Some(&database));
    let status = process.get("/api/status");
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    let value: serde_json::Value =
        serde_json::from_str(status.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(value["readiness"], "upgrade_needed");
    let list = process.get("/api/memories?limit=1");
    assert!(list.starts_with("HTTP/1.1 503"), "{list}");
}

#[test]
fn corrupt_database_is_unavailable_without_exposing_internal_error_text() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let database = directory.path().join("corrupt.db");
    fs::write(&database, b"not a sqlite database").expect("corrupt fixture");
    let process = WebProcess::start_with_db(Some(&database));
    let response = process.get("/api/status");
    assert!(response.starts_with("HTTP/1.1 503"), "{response}");
    let body = response.split_once("\r\n\r\n").unwrap().1;
    let value: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(value["code"], "corrupt");
    assert!(!body.contains("sqlite"));
    assert!(!body.contains(database.to_str().unwrap()));
}

#[cfg(unix)]
#[test]
fn permission_denied_database_is_unavailable_without_exposing_path() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let database = directory.path().join("permission.db");
    let output = Command::new(env!("CARGO_BIN_EXE_memocap"))
        .args(["remember", "permission fixture", "--universal", "--json"])
        .env("MEMOCAP_DB", &database)
        .env("HOME", directory.path())
        .env("TMPDIR", directory.path())
        .env_remove("MEMOCAP_ADDR")
        .env_remove("MEMOCAP_URL")
        .env_remove("MEMOCAP_ADDRESS")
        .output()
        .expect("seed permission fixture");
    assert!(output.status.success(), "{output:?}");

    fs::set_permissions(&database, fs::Permissions::from_mode(0o000))
        .expect("deny database permissions");
    let process = WebProcess::start_with_db(Some(&database));
    let response = process.get("/api/status");
    assert!(response.starts_with("HTTP/1.1 503"), "{response}");
    let body = response.split_once("\r\n\r\n").unwrap().1;
    let value: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(value["code"], "unavailable");
    assert!(!body.contains(database.to_str().unwrap()));
    drop(process);

    fs::set_permissions(&database, fs::Permissions::from_mode(0o600))
        .expect("restore database permissions");
}

#[test]
fn process_exit_closes_the_loopback_listener() {
    let mut process = WebProcess::start();
    let address = process.host().to_owned();
    process.stop();
    assert!(TcpStream::connect(address).is_err());
}

#[test]
fn legacy_remote_configuration_stops_before_url_output() {
    let home = tempfile::tempdir().expect("isolated HOME");
    let output = Command::new(env!("CARGO_BIN_EXE_memocap"))
        .arg("web")
        .env("HOME", home.path())
        .env("MEMOCAP_ADDR", "http://secret.invalid/legacy")
        .env_remove("MEMOCAP_DB")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("legacy config process");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("legacy remote configuration"));
    assert!(!stderr.contains("secret.invalid"));
}

#[test]
fn activity_metric_drilldown_enforces_roles_snapshot_and_pagination() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let database = directory.path().join("activity-drilldown.db");
    for args in [
        &["remember", "qaquartz", "--universal", "--json"][..],
        &["recall", "qaquartz", "--json"][..],
        &["recall", "qazilch", "--json"][..],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_memocap"))
            .args(args)
            .env("MEMOCAP_DB", &database)
            .env("HOME", directory.path())
            .env("TMPDIR", directory.path())
            .env_remove("MEMOCAP_ADDR")
            .env_remove("MEMOCAP_URL")
            .env_remove("MEMOCAP_ADDRESS")
            .output()
            .expect("seed activity fixture");
        assert!(output.status.success(), "{output:?}");
    }

    let before = logical_database_snapshot(&database);
    let process = WebProcess::start_with_db(Some(&database));
    let analytics = process.get(
        "/api/analytics?from=2000-01-01T00%3A00%3A00Z&to=2999-01-01T00%3A00%3A00Z&phase=recall",
    );
    assert!(analytics.starts_with("HTTP/1.1 200"), "{analytics}");
    let analytics = serde_json::from_str::<serde_json::Value>(
        analytics.split_once("\r\n\r\n").expect("analytics body").1,
    )
    .expect("analytics JSON");
    let metric = &analytics["metrics"]["recall_empty"];
    assert_eq!(metric["numerator"], 1, "{analytics}");
    assert_eq!(metric["denominator"], 2, "{analytics}");
    assert_eq!(metric["unknown_count"], 0, "{analytics}");
    let snapshot = &analytics["snapshot"];
    let revision = snapshot["revision"].as_str().expect("revision");
    let time = |key: &str| {
        snapshot[key]
            .as_str()
            .expect("normalized time")
            .replace(':', "%3A")
    };
    let filters = format!(
        "from={}&to={}&as_of={}&phase=recall",
        time("from"),
        time("to"),
        time("as_of")
    );
    let query = |role: &str, limit: usize, offset: usize, revision: &str| {
        format!(
            "/api/activity?{filters}&revision={revision}&metric=recall_empty&role={role}&limit={limit}&offset={offset}"
        )
    };

    let mut denominator = Vec::new();
    for (role, expected) in [("numerator", 1), ("denominator", 2), ("unknown", 0)] {
        let response = process.get(&query(role, 20, 0, revision));
        assert!(response.starts_with("HTTP/1.1 200"), "{role}: {response}");
        let value: serde_json::Value =
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(value["snapshot"], *snapshot, "{role}: {value}");
        assert_eq!(value["metric"], "recall_empty");
        assert_eq!(value["role"], role);
        let items = value["items"].as_array().unwrap();
        assert_eq!(items.len(), expected, "{role}: {value}");
        assert_eq!(value["total"], expected, "{role}: {value}");
        assert_eq!(value["has_more"], false);
        if role == "numerator" {
            assert_eq!(items[0]["status"], "empty");
        } else if role == "denominator" {
            denominator = items.clone();
            assert!(items.iter().any(|item| item["status"] == "empty"));
            assert!(items.iter().any(|item| item["status"] == "ok"));
        }
    }

    let first_page = process.get(&query("denominator", 1, 0, revision));
    assert!(first_page.starts_with("HTTP/1.1 200"), "{first_page}");
    let first_page: serde_json::Value =
        serde_json::from_str(first_page.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(first_page["items"].as_array().unwrap().len(), 1);
    assert_eq!(first_page["items"][0], denominator[0]);
    assert_eq!(first_page["snapshot"], *snapshot);
    assert_eq!(first_page["total"], 2);
    assert_eq!(first_page["has_more"], true);
    let second_page = process.get(&query("denominator", 1, 1, revision));
    assert!(second_page.starts_with("HTTP/1.1 200"), "{second_page}");
    let second_page: serde_json::Value =
        serde_json::from_str(second_page.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(second_page["items"].as_array().unwrap().len(), 1);
    assert_eq!(second_page["items"][0], denominator[1]);
    assert_eq!(second_page["total"], 2);
    assert_eq!(second_page["has_more"], false);
    assert_eq!(second_page["snapshot"]["revision"], revision);

    let operation_id = denominator[0]["operation_id"]
        .as_str()
        .expect("operation ID");
    let detail = process.get(&format!(
        "/api/activity/{operation_id}?phase=recall&as_of={}",
        time("as_of")
    ));
    assert!(detail.starts_with("HTTP/1.1 200"), "{detail}");
    let detail: serde_json::Value =
        serde_json::from_str(detail.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(detail.as_array().unwrap().len(), 1);
    for path in [
        "/api/activity?metric=recall_empty".to_owned(),
        format!("/api/activity?{filters}&metric=recall_empty&role=denominator"),
        format!("/api/activity?phase=recall&metric=recall_empty&role=denominator&revision={revision}"),
        format!("/api/activity?{filters}&metric=recall_empty&revision={revision}"),
        format!("/api/activity?{filters}&role=denominator&revision={revision}"),
        query("invalid", 20, 0, revision),
        query("denominator", 0, 0, revision),
        format!("/api/activity/{operation_id}"),
        format!("/api/activity/{operation_id}?phase="),
        format!("/api/activity/{operation_id}?metric=recall_empty&role=denominator&revision={revision}&as_of={}", time("as_of")),
        format!("/api/activity/{operation_id}?{filters}&metric=recall_empty&role=denominator&revision={revision}"),
    ] {
        let response = process.get(&path);
        assert!(response.starts_with("HTTP/1.1 400"), "{path}: {response}");
    }

    let stale = process.get(&query("denominator", 20, 0, &"0".repeat(64)));
    assert!(stale.starts_with("HTTP/1.1 409"), "{stale}");
    let stale_body = stale.split_once("\r\n\r\n").unwrap().1;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(stale_body).unwrap()["code"],
        "snapshot_changed"
    );
    assert_eq!(logical_database_snapshot(&database), before);

    let (sequence, original): (i64, String) = {
        let connection = rusqlite::Connection::open(&database).expect("open fixture");
        connection
            .query_row(
                "SELECT sequence,event_json FROM activity_events WHERE phase='recall' ORDER BY sequence LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read activity event")
    };
    {
        let connection = rusqlite::Connection::open(&database).expect("mutate fixture");
        connection
            .execute(
                "UPDATE activity_events SET event_json=json_set(event_json,'$.elapsed_ms',json_extract(event_json,'$.elapsed_ms')+1) WHERE sequence=?1",
                [sequence],
            )
            .expect("mutate activity event");
    }
    let after_mutation = logical_database_snapshot(&database);
    assert_ne!(after_mutation, before);
    let stale_after_mutation = process.get(&query("denominator", 1, 1, revision));
    assert!(
        stale_after_mutation.starts_with("HTTP/1.1 409"),
        "{stale_after_mutation}"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(
            stale_after_mutation.split_once("\r\n\r\n").unwrap().1
        )
        .unwrap()["code"],
        "snapshot_changed"
    );
    assert_eq!(logical_database_snapshot(&database), after_mutation);
    {
        let connection = rusqlite::Connection::open(&database).expect("restore fixture");
        connection
            .execute(
                "UPDATE activity_events SET event_json=?1 WHERE sequence=?2",
                rusqlite::params![original, sequence],
            )
            .expect("restore activity event");
    }
    assert_eq!(logical_database_snapshot(&database), before);
}
