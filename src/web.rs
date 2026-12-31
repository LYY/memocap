use axum::{
    body::{to_bytes, Bytes},
    extract::{FromRequest, Path, RawQuery, State},
    http::{header, HeaderValue, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    ffi::OsString,
    path::{Path as FsPath, PathBuf},
    sync::Arc,
};
use tokio::sync::Semaphore;

mod review;

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";
const MAX_BODY: usize = 64 * 1024;
const DEFAULT_LIMIT: usize = 20;
const MAX_LIMIT: usize = 100;

tokio::task_local! {
    static REQUEST_ID: String;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PathIdentity {
    device: u64,
    inode: u64,
}

impl PathIdentity {
    fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum DatabasePinError {
    Missing,
    Unavailable,
}

struct DatabasePin {
    path: PathBuf,
    anchor: PathBuf,
    missing: Vec<OsString>,
    anchor_identity: PathIdentity,
    parent_identity: std::sync::Mutex<Option<PathIdentity>>,
    file_identity: std::sync::Mutex<Option<PathIdentity>>,
}

impl DatabasePin {
    fn file_identity(path: &FsPath) -> std::io::Result<Option<PathIdentity>> {
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => Ok(Some(PathIdentity::from_metadata(&metadata))),
            Ok(_) => Err(std::io::Error::other("database is not a regular file")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn verified_path(&self) -> Result<PathBuf, DatabasePinError> {
        let anchor = std::fs::symlink_metadata(&self.anchor).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                DatabasePinError::Missing
            } else {
                DatabasePinError::Unavailable
            }
        })?;
        if anchor.is_symlink()
            || !anchor.is_dir()
            || PathIdentity::from_metadata(&anchor) != self.anchor_identity
        {
            return Err(DatabasePinError::Unavailable);
        }
        if !self.missing.is_empty() {
            let mut current = self.anchor.clone();
            for component in &self.missing {
                current.push(component);
                let metadata = std::fs::symlink_metadata(&current).map_err(|error| {
                    if error.kind() == std::io::ErrorKind::NotFound {
                        DatabasePinError::Missing
                    } else {
                        DatabasePinError::Unavailable
                    }
                })?;
                if metadata.is_symlink() || !metadata.is_dir() {
                    return Err(DatabasePinError::Unavailable);
                }
            }
            let metadata =
                std::fs::symlink_metadata(&current).map_err(|_| DatabasePinError::Unavailable)?;
            let current_identity = PathIdentity::from_metadata(&metadata);
            let mut parent_identity = self
                .parent_identity
                .lock()
                .map_err(|_| DatabasePinError::Unavailable)?;
            match *parent_identity {
                Some(expected) if expected != current_identity => {
                    return Err(DatabasePinError::Unavailable)
                }
                Some(_) => {}
                None => *parent_identity = Some(current_identity),
            }
        }
        let mut identity = self
            .file_identity
            .lock()
            .map_err(|_| DatabasePinError::Unavailable)?;
        let observed =
            Self::file_identity(&self.path).map_err(|_| DatabasePinError::Unavailable)?;
        match (*identity, observed) {
            (Some(expected), Some(current)) if expected == current => {}
            (Some(_), _) => return Err(DatabasePinError::Unavailable),
            (None, Some(current)) => *identity = Some(current),
            (None, None) => return Err(DatabasePinError::Missing),
        }
        Ok(self.path.clone())
    }
}

#[derive(Clone)]
struct AppState {
    db: Option<Arc<DatabasePin>>,
    origin: String,
    csrf: String,
    slots: Arc<Semaphore>,
    cleanup: crate::activity::workbench::CleanupRegistry,
}

impl AppState {
    fn database_name(&self) -> String {
        self.db
            .as_ref()
            .and_then(|pin| pin.path.file_name())
            .and_then(|value| value.to_str())
            .unwrap_or("memocap.db")
            .to_owned()
    }

    fn database(&self) -> Result<PathBuf, ApiError> {
        let pin = self
            .db
            .as_deref()
            .ok_or_else(|| api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable"))?;
        pin.verified_path().map_err(|error| match error {
            DatabasePinError::Missing => {
                api_error(StatusCode::SERVICE_UNAVAILABLE, "not_initialized")
            }
            DatabasePinError::Unavailable => {
                api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable")
            }
        })
    }
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    code: &'static str,
    operation_id: String,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    code: &'static str,
    operation_id: String,
}

fn operation_id() -> String {
    REQUEST_ID
        .try_with(Clone::clone)
        .unwrap_or_else(|_| random_id(16))
}

fn random_id(length: usize) -> String {
    let mut bytes = vec![0_u8; length];
    if getrandom::fill(&mut bytes).is_err() {
        // This process cannot safely mint a predictable CSRF token, but an
        // error receipt still needs a stable shape if the OS random source
        // fails.
        return "unavailable".into();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn api_error(status: StatusCode, code: &'static str) -> ApiError {
    ApiError {
        status,
        code,
        operation_id: operation_id(),
    }
}

fn preserve_operation_id(mut error: ApiError, request_id: &str) -> ApiError {
    error.operation_id = request_id.to_owned();
    error
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (
            self.status,
            Json(ErrorBody {
                code: self.code,
                operation_id: self.operation_id,
            }),
        )
            .into_response();
        secure_headers(&mut response);
        response
    }
}

fn secure_headers(response: &mut Response) {
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct MemoryQuery {
    placement: Option<String>,
    kind: Option<String>,
    state: Option<crate::revision::LifecycleState>,
    limit: Option<usize>,
    offset: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct SearchBody {
    query: String,
    #[serde(default)]
    scope: Option<crate::discovery::Discovery>,
    #[serde(rename = "match")]
    match_mode: Option<crate::store::MatchMode>,
    kind: Option<String>,
    limit: Option<usize>,
    max_chars: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ActivityQuery {
    from: Option<String>,
    to: Option<String>,
    as_of: Option<String>,
    phase: Option<String>,
    status: Option<String>,
    repository: Option<String>,
    operation_id: Option<String>,
    metric: Option<String>,
    role: Option<String>,
    revision: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CleanupPreviewBody {
    page_id: Option<String>,
    from: String,
    to: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CleanupConfirmBody {
    page_id: Option<String>,
    from: String,
    to: String,
    preview_id: Option<String>,
    confirmation: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CleanupCancelBody {
    page_id: Option<String>,
    preview_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MemoryDetailQuery {
    placement: Option<String>,
    state: Option<crate::revision::LifecycleState>,
}

#[derive(Debug)]
struct LimitedBody(Bytes);

impl<S> FromRequest<S> for LimitedBody
where
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(
        request: Request<axum::body::Body>,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        to_bytes(request.into_body(), MAX_BODY)
            .await
            .map(LimitedBody)
            .map_err(|_| api_error(StatusCode::PAYLOAD_TOO_LARGE, "body_too_large"))
    }
}

pub fn run_blocking(db: PathBuf) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(run(db))
}

fn pin_database_path(path: PathBuf) -> anyhow::Result<DatabasePin> {
    let path = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()?.join(path)
    };
    let filename = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("database path needs a filename"))?
        .to_owned();
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| FsPath::new("."));
    let mut existing = parent.to_owned();
    let mut missing = Vec::<OsString>::new();
    let resolved_parent = loop {
        match existing.canonicalize() {
            Ok(resolved) => break resolved,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if existing
                    .symlink_metadata()
                    .is_ok_and(|meta| meta.is_symlink())
                {
                    return Err(error.into());
                }
                let component = existing.file_name().ok_or_else(|| {
                    anyhow::anyhow!("database parent path has no existing ancestor")
                })?;
                missing.push(component.to_owned());
                existing = existing
                    .parent()
                    .ok_or_else(|| anyhow::anyhow!("database parent path has no ancestor"))?
                    .to_owned();
            }
            Err(error) => return Err(error.into()),
        }
    };
    let anchor = resolved_parent.clone();
    let anchor_meta = std::fs::symlink_metadata(&anchor)?;
    if anchor_meta.is_symlink() || !anchor_meta.is_dir() {
        anyhow::bail!("database parent path is not a directory");
    }
    let anchor_identity = PathIdentity::from_metadata(&anchor_meta);
    missing.reverse();
    let mut resolved = resolved_parent;
    for component in &missing {
        resolved.push(component);
    }
    resolved.push(filename);
    let parent_identity = if missing.is_empty() {
        Some(anchor_identity)
    } else {
        None
    };
    let file_identity = DatabasePin::file_identity(&resolved)?;
    Ok(DatabasePin {
        path: resolved,
        anchor,
        missing,
        anchor_identity,
        parent_identity: std::sync::Mutex::new(parent_identity),
        file_identity: std::sync::Mutex::new(file_identity),
    })
}

async fn run(db: PathBuf) -> anyhow::Result<()> {
    let db = match pin_database_path(db) {
        Ok(pin) => Some(Arc::new(pin)),
        // Without a resolved location, never retry the configured alias at request time.
        Err(error) if error.is::<std::io::Error>() => None,
        Err(error) => return Err(error),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let csrf = random_id(32);
    if csrf == "unavailable" {
        anyhow::bail!("random source failed")
    }
    let state = AppState {
        db,
        origin: origin.clone(),
        csrf,
        slots: Arc::new(Semaphore::new(4)),
        cleanup: Default::default(),
    };
    let app = Router::new()
        .route("/", get(index))
        .route("/assets/{*path}", get(asset))
        .route("/api/bootstrap", get(bootstrap))
        .route("/api/status", get(status))
        .route("/api/database-path", get(database_path))
        .route("/api/placements", get(placements))
        .route("/api/memories", get(memories))
        .route("/api/memories/{id}", get(memory))
        .route("/api/memories/{id}/history", get(review::history))
        .route("/api/memories/{id}/revise", post(review::revise))
        .route("/api/candidates", get(review::candidates))
        .route("/api/candidates/{id}", get(review::candidate))
        .route("/api/candidates/{id}/preview", post(review::preview))
        .route("/api/candidates/{id}/review", post(review::confirm))
        .route("/api/operations/{id}", get(review::operation))
        .route("/api/capture/stats", get(review::stats))
        .route("/api/search", post(search))
        .route("/api/activity", get(activity_list))
        .route("/api/activity/{operation_id}", get(activity_show))
        .route("/api/analytics", get(analytics))
        .route("/api/activity/cleanup/preview", post(cleanup_preview))
        .route("/api/activity/cleanup/confirm", post(cleanup_confirm))
        .route("/api/activity/cleanup/cancel", post(cleanup_cancel))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state);
    println!("{origin}");
    use std::io::Write;
    std::io::stdout().flush()?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    let _ = tokio::signal::ctrl_c().await;
}

async fn guard(
    State(state): State<AppState>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let request_id = random_id(16);
    REQUEST_ID
        .scope(request_id, async move {
            let host_ok = request.headers().get_all(header::HOST).iter().count() == 1
                && request
                    .headers()
                    .get(header::HOST)
                    .and_then(|value| value.to_str().ok())
                    == Some(state.origin.trim_start_matches("http://"));
            if !host_ok {
                return api_error(StatusCode::FORBIDDEN, "invalid_host").into_response();
            }
            if request.headers().get_all(header::ORIGIN).iter().count() > 1
                || request.headers().get_all("sec-fetch-site").iter().count() > 1
                || request
                    .headers()
                    .get_all("x-memocap-request")
                    .iter()
                    .count()
                    > 1
                || request.headers().get_all("x-memocap-csrf").iter().count() > 1
                || request
                    .headers()
                    .get(header::ORIGIN)
                    .is_some_and(|value| value.to_str().is_err())
                || request
                    .headers()
                    .get("sec-fetch-site")
                    .is_some_and(|value| value.to_str().is_err())
                || request
                    .headers()
                    .get("x-memocap-request")
                    .is_some_and(|value| value.to_str().is_err())
                || request
                    .headers()
                    .get("x-memocap-csrf")
                    .is_some_and(|value| value.to_str().is_err())
            {
                return api_error(StatusCode::FORBIDDEN, "invalid_request_proof").into_response();
            }

            let method = request.method();
            if method != axum::http::Method::GET && method != axum::http::Method::POST {
                return api_error(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed")
                    .into_response();
            }
            let is_api = request.uri().path().starts_with("/api/");
            if let Some(fetch_site) = single_header(&request, "sec-fetch-site") {
                if !matches!(fetch_site, "same-origin" | "none") {
                    return api_error(StatusCode::FORBIDDEN, "invalid_fetch_metadata")
                        .into_response();
                }
            }
            if is_api {
                let proof = request
                    .headers()
                    .get("sec-fetch-site")
                    .and_then(|value| value.to_str().ok())
                    == Some("same-origin")
                    && request
                        .headers()
                        .get("x-memocap-request")
                        .and_then(|value| value.to_str().ok())
                        == Some("1");
                if !proof {
                    return api_error(StatusCode::FORBIDDEN, "missing_request_proof")
                        .into_response();
                }
                let origin = single_header(&request, header::ORIGIN.as_str());
                if origin.is_some_and(|value| value != state.origin)
                    || (method == axum::http::Method::POST && origin != Some(state.origin.as_str()))
                {
                    return api_error(StatusCode::FORBIDDEN, "invalid_origin").into_response();
                }
                if method == axum::http::Method::POST {
                    if request
                        .headers()
                        .get_all(header::CONTENT_TYPE)
                        .iter()
                        .count()
                        != 1
                    {
                        return api_error(StatusCode::BAD_REQUEST, "invalid_content_type")
                            .into_response();
                    }
                    let content_type = single_header(&request, header::CONTENT_TYPE.as_str());
                    if content_type != Some("application/json") {
                        return api_error(StatusCode::BAD_REQUEST, "invalid_content_type")
                            .into_response();
                    }
                    if request
                        .headers()
                        .get("x-memocap-csrf")
                        .and_then(|value| value.to_str().ok())
                        != Some(state.csrf.as_str())
                    {
                        return api_error(StatusCode::FORBIDDEN, "invalid_csrf").into_response();
                    }
                    if request.uri().query().is_some() {
                        return api_error(StatusCode::BAD_REQUEST, "query_not_allowed")
                            .into_response();
                    }
                }
            } else if single_header(&request, header::ORIGIN.as_str())
                .is_some_and(|value| value != state.origin)
            {
                return api_error(StatusCode::FORBIDDEN, "invalid_origin").into_response();
            } else if request.uri().path() != "/" && !request.uri().path().starts_with("/assets/") {
                return api_error(StatusCode::NOT_FOUND, "not_found").into_response();
            }
            let mut response = next.run(request).await;
            secure_headers(&mut response);
            response
        })
        .await
}

fn single_header<'a>(request: &'a Request<axum::body::Body>, name: &str) -> Option<&'a str> {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
}

async fn not_found() -> ApiError {
    api_error(StatusCode::NOT_FOUND, "not_found")
}

async fn index() -> Response {
    static_response(
        "text/html; charset=utf-8",
        include_bytes!("../web/index.html"),
    )
}

async fn asset(Path(path): Path<String>) -> Response {
    let (content_type, body): (&str, &[u8]) = match path.as_str() {
        "app.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/assets/app.js"),
        ),
        "api.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/assets/api.js"),
        ),
        "inbox.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/assets/inbox.js"),
        ),
        "memories.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/assets/memories.js"),
        ),
        "search.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/assets/search.js"),
        ),
        "activity.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/assets/activity.js"),
        ),
        "analytics.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/assets/analytics.js"),
        ),
        "components.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/assets/components.js"),
        ),
        "styles.css" => (
            "text/css; charset=utf-8",
            include_bytes!("../web/assets/styles.css"),
        ),
        _ => return api_error(StatusCode::NOT_FOUND, "not_found").into_response(),
    };
    static_response(content_type, body)
}

fn static_response(content_type: &'static str, body: &'static [u8]) -> Response {
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

#[derive(Debug, Serialize)]
struct Bootstrap {
    csrf: String,
}

#[derive(Debug, Serialize)]
struct DatabasePath {
    path: String,
}

async fn bootstrap(State(state): State<AppState>) -> Json<Bootstrap> {
    Json(Bootstrap { csrf: state.csrf })
}

async fn database_path(State(state): State<AppState>) -> Result<Json<DatabasePath>, ApiError> {
    let db = state.database()?;
    Ok(Json(DatabasePath {
        path: db.to_string_lossy().into_owned(),
    }))
}

async fn status(State(state): State<AppState>) -> Result<Json<serde_json::Value>, ApiError> {
    let name = state.database_name();
    let db = match state.database() {
        Ok(db) => db,
        Err(error) if error.code == "not_initialized" => {
            return Ok(Json(serde_json::json!({
                "readiness": "not_initialized",
                "database": name
            })))
        }
        Err(error) => return Err(error),
    };
    let readiness = match blocking(&state, move || {
        crate::workbench_read::WorkbenchRead::new(db).readiness()
    })
    .await
    {
        Ok(value) => value,
        Err(error) if error.code == "not_initialized" => "not_initialized",
        Err(error) if error.code == "upgrade_needed" => "upgrade_needed",
        Err(error) => return Err(error),
    };
    Ok(Json(serde_json::json!({
        "readiness": readiness,
        "database": name
    })))
}

async fn blocking<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce() -> Result<T, crate::workbench_read::ReadError> + Send + 'static,
) -> Result<T, ApiError> {
    let state = state.clone();
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
    let result = tokio::task::spawn_blocking(move || {
        state.database()?;
        let result = f();
        state.database()?;
        drop(permit);
        result.map_err(read_error)
    })
    .await
    .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable"))?;
    result
}

fn read_error(error: crate::workbench_read::ReadError) -> ApiError {
    let (status, code) = match error.code {
        crate::workbench_read::ReadErrorCode::NotInitialized => {
            (StatusCode::SERVICE_UNAVAILABLE, "not_initialized")
        }
        crate::workbench_read::ReadErrorCode::UpgradeNeeded => {
            (StatusCode::SERVICE_UNAVAILABLE, "upgrade_needed")
        }
        crate::workbench_read::ReadErrorCode::FutureSchema => {
            (StatusCode::SERVICE_UNAVAILABLE, "future_schema")
        }
        crate::workbench_read::ReadErrorCode::InvalidRequest => {
            (StatusCode::BAD_REQUEST, "invalid_request")
        }
        crate::workbench_read::ReadErrorCode::NotFound => (StatusCode::NOT_FOUND, "not_found"),
        crate::workbench_read::ReadErrorCode::Corrupt => {
            (StatusCode::SERVICE_UNAVAILABLE, "corrupt")
        }
        crate::workbench_read::ReadErrorCode::Unreadable => {
            (StatusCode::SERVICE_UNAVAILABLE, "unavailable")
        }
    };
    api_error(status, code)
}

fn parse_query<T: DeserializeOwned>(raw: Option<String>) -> Result<T, ApiError> {
    let mut object = serde_json::Map::new();
    if let Some(raw) = raw {
        for (key, value) in url::form_urlencoded::parse(raw.as_bytes()) {
            if object.contains_key(key.as_ref()) {
                return Err(api_error(StatusCode::BAD_REQUEST, "invalid_request"));
            }
            let value = if matches!(key.as_ref(), "limit" | "offset") {
                value
                    .parse::<u64>()
                    .map(serde_json::Value::from)
                    .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_request"))?
            } else {
                serde_json::Value::String(value.into_owned())
            };
            object.insert(key.into_owned(), value);
        }
    }
    serde_json::from_value(serde_json::Value::Object(object))
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_request"))
}

async fn placements(
    State(state): State<AppState>,
) -> Result<Json<Vec<crate::workbench_read::PlacementCount>>, ApiError> {
    let db = state.database()?;
    Ok(Json(
        blocking(&state, move || {
            crate::workbench_read::WorkbenchRead::new(db).placements()
        })
        .await?,
    ))
}

async fn memories(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> Result<Json<crate::workbench_read::Page<crate::workbench_read::MemoryListItem>>, ApiError> {
    let query: MemoryQuery = parse_query(raw)?;
    let db = state.database()?;
    Ok(Json(
        blocking(&state, move || {
            crate::workbench_read::WorkbenchRead::new(db).list_selected(
                query.placement.as_deref(),
                query.kind.as_deref(),
                query.state.unwrap_or_default(),
                query.limit,
                query.offset.unwrap_or(0),
            )
        })
        .await?,
    ))
}

async fn memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<crate::workbench_read::MemoryDetail>, ApiError> {
    let id = id
        .parse::<i64>()
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_request"))?;
    let query: MemoryDetailQuery = parse_query(raw)?;
    let placement = query
        .placement
        .ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "invalid_request"))?;
    let db = state.database()?;
    Ok(Json(
        blocking(&state, move || {
            crate::workbench_read::WorkbenchRead::new(db).detail_by_state(
                id,
                &placement,
                query.state.unwrap_or_default(),
            )
        })
        .await?,
    ))
}

async fn search(
    State(state): State<AppState>,
    LimitedBody(body): LimitedBody,
) -> Result<Json<crate::workbench_read::SearchResponse>, ApiError> {
    let query: SearchBody = serde_json::from_slice(&body)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_json"))?;
    let db = state.database()?;
    Ok(Json(
        blocking(&state, move || {
            crate::workbench_read::WorkbenchRead::new(db).search(
                &query.query,
                query.scope.unwrap_or(crate::discovery::Discovery::Library),
                query.match_mode,
                query.kind.as_deref(),
                query.limit,
                query.max_chars,
            )
        })
        .await?,
    ))
}

fn activity_error(error: crate::activity::ActivityError) -> ApiError {
    use crate::activity::ActivityError::*;
    let (status, code) = match error {
        InvalidInput(_) => (StatusCode::BAD_REQUEST, "invalid_request"),
        Conflict => (StatusCode::CONFLICT, "stale"),
        error => {
            let code = match error {
                Busy => "busy",
                UnsupportedVersion { major, minor }
                    if (crate::store::schema::SchemaVersion { major, minor }).needs_upgrade() =>
                {
                    "upgrade_needed"
                }
                UnsupportedVersion { major, minor } if (major, minor) > (2, 4) => "future_schema",
                Io(error) if error.kind() == std::io::ErrorKind::NotFound => "not_initialized",
                Sqlite(error) if crate::readonly::sqlite_unavailable(error.sqlite_error_code()) => {
                    "unavailable"
                }
                Io(_) => "unavailable",
                _ => "corrupt",
            };
            (StatusCode::SERVICE_UNAVAILABLE, code)
        }
    };
    api_error(status, code)
}

fn cleanup_page(page: Option<String>) -> Result<String, ApiError> {
    page.filter(|id| crate::scope::is_canonical_uuid(id))
        .ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "invalid_request"))
}

async fn cleanup_preview(
    State(state): State<AppState>,
    LimitedBody(body): LimitedBody,
) -> Result<Json<crate::activity::workbench::CleanupPreview>, ApiError> {
    let body: CleanupPreviewBody = serde_json::from_slice(&body)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_json"))?;
    let page = cleanup_page(body.page_id)?;
    let db = state.database()?;
    let registry = state.cleanup.clone();
    let request_id = operation_id();
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
    let result = tokio::task::spawn_blocking(move || {
        let store = open_activity(&state, &db, &request_id)?;
        let result = crate::activity::workbench::preview_cleanup(
            &store, &registry, &page, &body.from, &body.to,
        )
        .map_err(|error| preserve_operation_id(activity_error(error), &request_id));
        state.database()?;
        drop(permit);
        result
    })
    .await
    .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable"))?;
    Ok(Json(result?))
}

async fn cleanup_confirm(
    State(state): State<AppState>,
    LimitedBody(body): LimitedBody,
) -> Result<Json<crate::activity::workbench::CleanupResult>, ApiError> {
    let body: CleanupConfirmBody = serde_json::from_slice(&body)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_json"))?;
    let page = cleanup_page(body.page_id)?;
    let id = body
        .preview_id
        .ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "invalid_request"))?;
    let confirmation = body.confirmation.unwrap_or(false);
    let db = state.database()?;
    let registry = state.cleanup.clone();
    let request_id = operation_id();
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
    let result = tokio::task::spawn_blocking(move || {
        let store = open_activity(&state, &db, &request_id)?;
        let result = crate::activity::workbench::confirm_cleanup(
            &store,
            &registry,
            &page,
            &id,
            &body.from,
            &body.to,
            confirmation,
        )
        .map_err(|error| preserve_operation_id(activity_error(error), &request_id));
        drop(permit);
        result
    })
    .await
    .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable"))?;
    Ok(Json(result?))
}

fn open_activity(
    state: &AppState,
    path: &FsPath,
    request_id: &str,
) -> Result<crate::activity::ActivityStore, ApiError> {
    state.database()?;
    let store = crate::activity::ActivityStore::open_readonly(path)
        .map_err(|error| preserve_operation_id(activity_error(error), request_id));
    state.database()?;
    store
}

async fn cleanup_cancel(
    State(state): State<AppState>,
    LimitedBody(body): LimitedBody,
) -> Result<Json<serde_json::Value>, ApiError> {
    let body: CleanupCancelBody = serde_json::from_slice(&body)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_json"))?;
    let page = cleanup_page(body.page_id)?;
    state
        .cleanup
        .cancel(&page, &body.preview_id)
        .map_err(activity_error)?;
    Ok(Json(serde_json::json!({"cancelled": true})))
}

fn activity_query(
    query: ActivityQuery,
) -> Result<crate::activity::workbench::WorkbenchQuery, ApiError> {
    use crate::scope::{OperationId, RepositoryId};

    if query.phase.as_deref().is_some_and(|phase| {
        !matches!(
            phase,
            "write" | "recall" | "injection_prepared" | "injection_observed" | "capture_review"
        )
    }) || query.status.as_deref().is_some_and(|status| {
        !matches!(
            status,
            "ok" | "empty"
                | "skipped"
                | "failed"
                | "inserted"
                | "updated"
                | "deleted"
                | "rejected"
                | "outcome_unknown"
                | "saved"
                | "denied"
                | "unknown"
        )
    }) || query
        .repository
        .as_deref()
        .is_some_and(|id| id.parse::<RepositoryId>().is_err())
        || query
            .operation_id
            .as_deref()
            .is_some_and(|id| id.parse::<OperationId>().is_err())
        || query
            .limit
            .is_some_and(|limit| !(1..=MAX_LIMIT).contains(&limit))
        || query
            .offset
            .is_some_and(|offset| i64::try_from(offset).is_err())
    {
        return Err(api_error(StatusCode::BAD_REQUEST, "invalid_request"));
    }
    Ok(crate::activity::workbench::WorkbenchQuery {
        from: query.from,
        to: query.to,
        as_of: query.as_of,
        phase: query.phase,
        status: query.status,
        repository: query.repository,
        operation_id: query.operation_id,
        metric: query.metric,
    })
}

#[derive(Debug, Serialize)]
struct ActivityPage {
    snapshot: crate::activity::workbench::Snapshot,
    items: Vec<crate::activity::workbench::ActivitySummary>,
    total: usize,
    #[serde(flatten)]
    metadata: ActivityPageMetadata,
    limit: usize,
    offset: usize,
    has_more: bool,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum ActivityPageMetadata {
    List {
        coverage: crate::activity::workbench::Coverage,
    },
    Drilldown {
        metric: String,
        role: String,
    },
}

fn page_activity(
    snapshot: crate::activity::workbench::Snapshot,
    items: Vec<crate::activity::workbench::ActivitySummary>,
    metadata: ActivityPageMetadata,
    limit: usize,
    offset: usize,
) -> ActivityPage {
    let total = items.len();
    let has_more = total.saturating_sub(offset) > limit;
    ActivityPage {
        snapshot,
        total,
        metadata,
        items: items.into_iter().skip(offset).take(limit).collect(),
        limit,
        offset,
        has_more,
    }
}

async fn activity_list(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ActivityPage>, ApiError> {
    let mut query: ActivityQuery = parse_query(raw)?;
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    let offset = query.offset.unwrap_or(0);
    // The drilldown metric selects a role only after hashing the analytics population.
    // It must not become the core list's numerator-only filter.
    let drilldown = match (
        query.metric.take(),
        query.role.take(),
        query.revision.take(),
    ) {
        (None, None, None) => None,
        (Some(metric), Some(role), Some(revision)) if query.as_of.is_some() => {
            Some((metric, role, revision))
        }
        _ => return Err(api_error(StatusCode::BAD_REQUEST, "invalid_request")),
    };
    let query = activity_query(query)?;
    let db = state.database()?;
    let request_id = operation_id();
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
    let value = tokio::task::spawn_blocking(move || {
        let result = open_activity(&state, &db, &request_id).and_then(|store| {
            if let Some((metric, role, revision)) = drilldown {
                use crate::activity::workbench::DrilldownError;
                let value = crate::activity::workbench::drilldown(
                    &store, &query, &metric, &role, &revision,
                )
                .map_err(|error| {
                    let error = match error {
                        DrilldownError::SnapshotChanged(_) => {
                            api_error(StatusCode::CONFLICT, "snapshot_changed")
                        }
                        DrilldownError::Activity(error) => activity_error(error),
                    };
                    preserve_operation_id(error, &request_id)
                })?;
                Ok(page_activity(
                    value.snapshot,
                    value.items,
                    ActivityPageMetadata::Drilldown {
                        metric: value.metric,
                        role: value.role,
                    },
                    limit,
                    offset,
                ))
            } else {
                let value = crate::activity::workbench::list(&store, &query)
                    .map_err(|error| preserve_operation_id(activity_error(error), &request_id))?;
                Ok(page_activity(
                    value.snapshot,
                    value.items,
                    ActivityPageMetadata::List {
                        coverage: value.coverage,
                    },
                    limit,
                    offset,
                ))
            }
        });
        state.database()?;
        drop(permit);
        result
    })
    .await
    .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable"))??;
    Ok(Json(value))
}

async fn analytics(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> Result<Json<crate::activity::workbench::Analytics>, ApiError> {
    let query: ActivityQuery = parse_query(raw)?;
    let query = activity_query(query)?;
    let db = state.database()?;
    let request_id = operation_id();
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
    let value = tokio::task::spawn_blocking(move || {
        let result = open_activity(&state, &db, &request_id).and_then(|store| {
            crate::activity::workbench::analytics(&store, &query)
                .map_err(|error| preserve_operation_id(activity_error(error), &request_id))
        });
        state.database()?;
        drop(permit);
        result
    })
    .await
    .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable"))??;
    Ok(Json(value))
}

async fn activity_show(
    State(state): State<AppState>,
    Path(activity_operation_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Vec<crate::activity::workbench::WebActivity>>, ApiError> {
    let query: ActivityQuery = parse_query(raw)?;
    if activity_operation_id
        .parse::<crate::scope::OperationId>()
        .is_err()
        || query.phase.is_none()
        || query.metric.is_some()
        || query.role.is_some()
        || query.revision.is_some()
    {
        return Err(api_error(StatusCode::BAD_REQUEST, "invalid_request"));
    }
    let query = activity_query(query)?;
    let db = state.database()?;
    let request_id = operation_id();
    let response_request_id = request_id.clone();
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
    let value = tokio::task::spawn_blocking(move || {
        let result = open_activity(&state, &db, &request_id).and_then(|store| {
            crate::activity::workbench::show(&store, &activity_operation_id, &query)
                .map_err(|error| preserve_operation_id(activity_error(error), &request_id))
        });
        state.database()?;
        drop(permit);
        result
    })
    .await
    .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable"))??;
    if value.is_empty() {
        return Err(preserve_operation_id(
            api_error(StatusCode::NOT_FOUND, "not_found"),
            &response_request_id,
        ));
    }
    Ok(Json(value))
}
