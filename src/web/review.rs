use super::*;
use crate::{
    candidate,
    receipt::Receipt,
    revision,
    scope::{OperationId, PlacementId},
    store,
    workbench_read::{Page, WorkbenchRead},
};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);

fn invalid() -> ApiError {
    api_error(StatusCode::BAD_REQUEST, "invalid_request")
}

fn unavailable() -> ApiError {
    api_error(StatusCode::SERVICE_UNAVAILABLE, "unavailable")
}

fn missing() -> ApiError {
    api_error(StatusCode::NOT_FOUND, "not_found")
}

fn conflict(code: &'static str) -> ApiError {
    api_error(StatusCode::CONFLICT, code)
}

fn candidate_error(error: anyhow::Error) -> ApiError {
    match error.downcast_ref::<candidate::ReviewError>() {
        Some(candidate::ReviewError::NotFound) => missing(),
        Some(candidate::ReviewError::AlreadyReviewed) => conflict("already_reviewed"),
        Some(candidate::ReviewError::OperationConflict) => conflict("operation_conflict"),
        Some(candidate::ReviewError::InvalidInput(_)) => invalid(),
        None => revision_error(error),
    }
}

fn revision_error(error: anyhow::Error) -> ApiError {
    match error.downcast_ref::<revision::ChangeError>() {
        Some(revision::ChangeError::Missing(_)) => missing(),
        Some(revision::ChangeError::Conflict(_)) => conflict("revision_conflict"),
        None => unavailable(),
    }
}

fn parse_id(value: &str) -> Result<OperationId, ApiError> {
    value.parse().map_err(|_| invalid())
}

fn decode<T: DeserializeOwned>(body: Bytes) -> Result<T, ApiError> {
    serde_json::from_slice(&body).map_err(|_| invalid())
}

async fn run<T: Send + 'static>(
    state: AppState,
    f: impl FnOnce(&AppState) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let request_id = operation_id();
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| api_error(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        f(&state).map_err(|error| {
            if error.code == "outcome_unknown" {
                error
            } else {
                preserve_operation_id(error, &request_id)
            }
        })
    })
    .await
    .map_err(|_| unavailable())?
}

fn snapshot(state: &AppState) -> Result<Connection, ApiError> {
    let path = state.database()?;
    let reader = WorkbenchRead::new(path).connection().map_err(read_error)?;
    state.database()?;
    Ok(reader)
}

fn read<T>(
    state: &AppState,
    f: impl FnOnce(&Connection) -> Result<T, ApiError>,
) -> Result<T, ApiError> {
    let reader = snapshot(state)?;
    let result = f(&reader);
    state.database()?;
    result
}

fn write<T>(
    state: &AppState,
    key: &str,
    f: impl FnOnce(&Transaction<'_>) -> Result<Option<T>, ApiError>,
) -> Result<Option<T>, ApiError> {
    // Readiness is checked without opening a writer, including on upgrade-needed libraries.
    drop(snapshot(state)?);
    let path = state.database()?;
    let mut writer =
        store::schema::open_existing_writable(&path, WAIT).map_err(|_| unavailable())?;
    state.database()?;
    let tx = writer
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| unavailable())?;
    state.database()?;
    if store::schema::validate(&tx)
        .map_err(|_| unavailable())?
        .needs_upgrade()
    {
        return Err(api_error(StatusCode::SERVICE_UNAVAILABLE, "upgrade_needed"));
    }
    let result = f(&tx)?;
    if result.is_some() {
        state.database()?;
        tx.commit().map_err(|_| unknown(key))?;
    }
    Ok(result)
}

fn unknown(key: &str) -> ApiError {
    preserve_operation_id(
        api_error(StatusCode::SERVICE_UNAVAILABLE, "outcome_unknown"),
        key,
    )
}

fn wire_integer(value: &mut Value, key: &str) {
    if let Some(number) = value[key].as_i64() {
        value[key] = Value::String(number.to_string());
    }
}

fn wire_target(target: &mut Value) {
    if target.is_object() {
        wire_integer(target, "id");
        wire_integer(target, "expected_revision");
    }
}

fn wire_candidate(view: candidate::View) -> Value {
    let mut output = json!(view);
    wire_target(&mut output["target"]);
    wire_target(&mut output["proposal"]["target"]);
    for similar in output["similar"].as_array_mut().into_iter().flatten() {
        wire_target(&mut similar["target"]);
    }
    output
}

fn wire_revision(receipt: Option<revision::RevisionReceipt>) -> Value {
    let mut output = json!(receipt);
    if output.is_object() {
        wire_integer(&mut output, "memory_id");
        wire_integer(&mut output, "revision");
    }
    output
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CandidateQuery {
    state: Option<candidate::State>,
    limit: Option<usize>,
    offset: Option<usize>,
}

pub(super) async fn candidates(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Page<candidate::Listing>>, ApiError> {
    let query: CandidateQuery = parse_query(raw)?;
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    let offset = query.offset.unwrap_or(0);
    if !(1..=MAX_LIMIT).contains(&limit) || i64::try_from(offset).is_err() {
        return Err(invalid());
    }
    run(state, move |state| {
        read(state, |reader| {
            let items = candidate::listings(
                reader,
                None,
                Some(query.state.unwrap_or(candidate::State::Pending)),
            )
            .map_err(candidate_error)?;
            let has_more = items.len().saturating_sub(offset) > limit;
            Ok(Json(Page {
                items: items.into_iter().skip(offset).take(limit).collect(),
                limit,
                offset,
                has_more,
            }))
        })
    })
    .await
}

pub(super) async fn candidate(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>, ApiError> {
    if raw.is_some() {
        return Err(invalid());
    }
    let id = parse_id(&id)?;
    run(state, move |state| {
        read(state, |reader| {
            let mut view = candidate::show(reader, None, &id).map_err(candidate_error)?;
            // The CLI offers convenience tokens for accept/reject; Workbench uses POST preview only.
            view.preview_token = None;
            view.reject_preview_token = None;
            Ok(Json(wire_candidate(view)))
        })
    })
    .await
}

fn refusal(receipt: Receipt) -> Response {
    let code = receipt
        .error
        .as_ref()
        .map(|error| error.code.as_str())
        .unwrap_or("unavailable");
    let status = match code {
        "target_changed" | "target_required" | "stale_preview" => StatusCode::CONFLICT,
        "candidate_rejected" => StatusCode::BAD_REQUEST,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    let candidate = receipt.candidate.map(|mut view| {
        view.preview_token = None;
        view.reject_preview_token = None;
        wire_candidate(view)
    });
    (
        status,
        Json(
            json!({"code":code,"operation_id":receipt.operation_id,"candidate":candidate,
        "rejection":receipt.candidate_rejection}),
        ),
    )
        .into_response()
}

pub(super) async fn preview(
    State(state): State<AppState>,
    Path(id): Path<String>,
    LimitedBody(body): LimitedBody,
) -> Result<Response, ApiError> {
    let id = parse_id(&id)?;
    let input: candidate::Preview = decode(body)?;
    run(state, move |state| {
        read(state, |reader| {
            let mut receipt = Receipt::new("capture_preview");
            candidate::preview_in_snapshot(reader, None, &id, &input, &mut receipt)
                .map_err(candidate_error)?;
            if receipt.error.is_some() {
                return Ok(refusal(receipt));
            }
            let mut view = receipt.candidate.ok_or_else(unavailable)?;
            view.reject_preview_token = None;
            Ok(Json(wire_candidate(view)).into_response())
        })
    })
    .await
}

pub(super) async fn confirm(
    State(state): State<AppState>,
    Path(id): Path<String>,
    LimitedBody(body): LimitedBody,
) -> Result<Response, ApiError> {
    let id = parse_id(&id)?;
    let input: candidate::Review = decode(body)?;
    if input.preview_version <= 0 || !candidate::valid_hash(&input.preview_token) {
        return Err(invalid());
    }
    let key = input.operation_id.as_str();
    let key = key.to_owned();
    run(state, move |state| {
        let mut receipt = Receipt::new("capture_review");
        receipt.operation_id.clone_from(&key);
        let applied = write(state, &key, |tx| {
            candidate::apply_review(tx, None, &id, &input, &mut receipt).map_err(candidate_error)
        })?;
        let Some(applied) = applied else {
            return Ok(refusal(receipt));
        };
        let revision = read(state, |reader| {
            let saved = candidate::show(reader, None, &id).map_err(candidate_error)?;
            let (code, revision) = revision::scoped_result(reader, None, &key)
                .map_err(|_| unavailable())?
                .ok_or_else(missing)?;
            if code != "committed"
                || saved.candidate.status != applied.view.candidate.status
                || saved.candidate.result_operation_id.as_deref() != Some(&key)
                || revision
                    .as_ref()
                    .map(|revision| (revision.memory_id, revision.revision))
                    != applied.result
                || revision.as_ref().is_some_and(|revision| {
                    revision.content_hash != revision::content_hash(&applied.view.after)
                })
            {
                return Err(unavailable());
            }
            Ok(revision)
        })
        .map_err(|_| unknown(&key))?;
        Ok(Json(json!({"operation_id":key,"result_code":"committed",
            "candidate":wire_candidate(applied.view),"revision":wire_revision(revision)}))
        .into_response())
    })
    .await
}

pub(super) async fn operation(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>, ApiError> {
    if raw.is_some() {
        return Err(invalid());
    }
    let id = parse_id(&id)?;
    run(state, move |state| read(state, |reader| {
        let (code, revision) = revision::scoped_result(reader, None, id.as_str())
            .map_err(|_| unavailable())?.ok_or_else(missing)?;
        Ok(Json(json!({"operation_id":id.as_str(),"result_code":code,"revision":wire_revision(revision)})))
    })).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatsQuery {
    from: String,
    to: String,
}

pub(super) async fn stats(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> Result<Json<candidate::Stats>, ApiError> {
    let query: StatsQuery = parse_query(raw)?;
    // Validate the requested window independently of whether a library is ready.
    candidate::stats_in_snapshot(None, None, &query.from, &query.to).map_err(|_| invalid())?;
    run(state, move |state| {
        read(state, |reader| {
            candidate::stats_in_snapshot(Some(reader), None, &query.from, &query.to)
                .map(Json)
                .map_err(|_| unavailable())
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryQuery {
    placement: String,
    limit: Option<usize>,
    offset: Option<usize>,
}

fn positive(value: &str) -> Result<i64, ApiError> {
    let number = value.parse::<i64>().map_err(|_| invalid())?;
    if number <= 0 || number.to_string() != value {
        return Err(invalid());
    }
    Ok(number)
}

fn wire_version(version: revision::Version) -> Value {
    let hash = revision::content_hash(&version.content);
    let mut output = json!(version);
    output["content_hash"] = Value::String(hash);
    wire_integer(&mut output, "revision");
    wire_integer(&mut output, "replacement");
    output
}

pub(super) async fn history(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>, ApiError> {
    let id = positive(&id)?;
    let query: HistoryQuery = parse_query(raw)?;
    let placement: PlacementId = query.placement.parse().map_err(|_| invalid())?;
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    let offset = query.offset.unwrap_or(0);
    if !(1..=MAX_LIMIT).contains(&limit) || i64::try_from(offset).is_err() {
        return Err(invalid());
    }
    run(state, move |state| read(state, |reader| {
        let current = revision::current(reader, id, &placement).map_err(revision_error)?;
        let mut versions = revision::detailed_history(reader, id, &placement).map_err(revision_error)?;
        if !versions.iter().any(|version| version.revision == current.revision) {
            versions.insert(0, current.clone());
        }
        let has_more = versions.len().saturating_sub(offset) > limit;
        let items: Vec<_> = versions.into_iter().skip(offset).take(limit).map(wire_version).collect();
        Ok(Json(json!({"memory_id":id.to_string(),"placement":placement.to_string(),"current":wire_version(current),
            "items":items,"limit":limit,"offset":offset,"has_more":has_more})))
    })).await
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Integer {
    String(String),
    Number(i64),
}

impl Integer {
    fn positive(self) -> Result<i64, ApiError> {
        match self {
            Self::String(value) => positive(&value),
            Self::Number(value) if (1..=9_007_199_254_740_991).contains(&value) => Ok(value),
            Self::Number(_) => Err(invalid()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviseBody {
    placement: String,
    expected_revision: Integer,
    expected_hash: Option<String>,
    operation_id: String,
    action: revision::RevisionAction,
    #[serde(alias = "body")]
    content: Option<String>,
    reason: String,
    evidence: Option<String>,
    #[serde(alias = "target_id")]
    target_memory_id: Option<Integer>,
    target_revision: Option<Integer>,
    restore_revision: Option<Integer>,
}

pub(super) async fn revise(
    State(state): State<AppState>,
    Path(id): Path<String>,
    LimitedBody(body): LimitedBody,
) -> Result<Json<Value>, ApiError> {
    let body: ReviseBody = decode(body)?;
    let request = revision::RevisionRequest {
        memory_id: positive(&id)?,
        placement: body.placement.parse().map_err(|_| invalid())?,
        expected_revision: body.expected_revision.positive()?,
        expected_hash: body.expected_hash,
        operation_id: parse_id(&body.operation_id)?.to_string(),
        action: body.action,
        content: body.content,
        reason: body.reason,
        evidence: body.evidence,
        target_memory_id: body.target_memory_id.map(Integer::positive).transpose()?,
        target_revision: body.target_revision.map(Integer::positive).transpose()?,
        restore_revision: body.restore_revision.map(Integer::positive).transpose()?,
    };
    if request
        .expected_hash
        .as_deref()
        .is_some_and(|hash| !candidate::valid_hash(hash))
    {
        return Err(invalid());
    }
    revision::validate_request(&request).map_err(|_| invalid())?;
    run(state, move |state| {
        let key = &request.operation_id;
        let receipt = write(state, key, |tx| {
            if let Some(historical) = request.restore_revision {
                let versions = revision::detailed_history(tx, request.memory_id, &request.placement)
                    .map_err(revision_error)?;
                if !versions.iter().any(|item| item.revision == historical) {
                    return Err(missing());
                }
            }
            revision::apply_revision(tx, None, &request).map(|(result, _)| Some(result)).map_err(revision_error)
        })?.ok_or_else(unavailable)?;
        let verified = read(state, |reader| {
            let (code, result) = revision::scoped_result(reader, None, key)
                .map_err(revision_error)?.ok_or_else(missing)?;
            if code != "committed" || result.as_ref() != Some(&receipt) {
                return Err(unavailable());
            }
            Ok(result)
        }).map_err(|_| unknown(key))?;
        Ok(Json(json!({"operation_id":key,"result_code":"committed","revision":wire_revision(verified)})))
    }).await
}
