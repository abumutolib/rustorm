//! Routes and the translation of errors into status codes.
use crate::schema::Document;
use crate::store::{self, Replacement};
use axum::extract::{Path, State};
use axum::http::{header::RETRY_AFTER, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rustorm::prelude::*;
use serde::Deserialize;
use std::time::Duration;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Content {
    body: String,
    #[serde(default = "one_hour")]
    lifetime_seconds: u32,
}

fn one_hour() -> u32 {
    3600
}

impl Content {
    fn lifetime(&self) -> time::Duration {
        time::Duration::seconds(i64::from(self.lifetime_seconds))
    }
}

pub struct ApiError(OrmError);

impl From<OrmError> for ApiError {
    fn from(error: OrmError) -> Self {
        ApiError(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let error = self.0;
        // `Display` holds no values and no server message, so it may be logged. The client
        // gets the status only.
        tracing::error!(kind = ?error.kind(), %error, "request failed");
        match error.kind() {
            ErrorKind::NotFound => StatusCode::NOT_FOUND.into_response(),
            ErrorKind::UniqueViolation | ErrorKind::ConcurrencyConflict => {
                StatusCode::CONFLICT.into_response()
            }
            // Repeating a replacement with the same Idempotency-Key is always safe.
            kind if error.is_transient() || kind == ErrorKind::UnknownCommitOutcome => {
                (StatusCode::SERVICE_UNAVAILABLE, [(RETRY_AFTER, "1")]).into_response()
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }
}

type Pool = State<AsyncConnectionPool>;

async fn show(State(pool): Pool, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    // If the client disconnects, Axum drops this future: the server cancels the query and the
    // pool replaces the connection.
    Ok(match store::find(&pool, id).await? {
        Some(document) => Json(document).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    })
}

/// The client chooses the id, so sending the request twice cannot create two documents.
async fn create(
    State(pool): Pool,
    Path(id): Path<Uuid>,
    Json(content): Json<Content>,
) -> Result<(StatusCode, Json<Document>), ApiError> {
    let lifetime = content.lifetime();
    let document = store::document(id, content.body, lifetime);
    store::insert(&pool, &document).await?;
    Ok((StatusCode::CREATED, Json(document)))
}

async fn replace(
    State(pool): Pool,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(content): Json<Content>,
) -> Result<Response, ApiError> {
    let key = headers.get("idempotency-key").and_then(|v| v.to_str().ok());
    let Some(operation) = key.and_then(|key| Uuid::try_parse(key).ok()) else {
        let message = "the header Idempotency-Key must be a UUID";
        return Ok((StatusCode::BAD_REQUEST, message).into_response());
    };
    let lifetime = content.lifetime();
    let result = store::replace(&pool, id, operation, &content.body, lifetime).await?;
    Ok(match result {
        Replacement::Done(new) => (StatusCode::CREATED, Json(new)).into_response(),
        Replacement::Repeated(new) => (StatusCode::OK, Json(new)).into_response(),
        Replacement::AlreadyReplaced => StatusCode::CONFLICT.into_response(),
        Replacement::WrongOperation => StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Replacement::NotFound => StatusCode::NOT_FOUND.into_response(),
    })
}

/// Ready means: a request could get a connection now, and the server answers.
async fn ready(State(pool): Pool) -> StatusCode {
    let check = async {
        let mut db = pool.acquire().await?;
        db.raw_execute("SELECT 1", &[]).await
    };
    match tokio::time::timeout(Duration::from_secs(2), check).await {
        Ok(Ok(_)) => StatusCode::OK,
        _ => {
            tracing::warn!(stats = ?pool.stats(), "not ready");
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

pub fn router(pool: AsyncConnectionPool) -> Router {
    Router::new()
        .route("/documents/{id}", get(show).put(create))
        .route("/documents/{id}/replacement", post(replace))
        // Alive does not ask the database: restarting this process would not repair it.
        .route("/health/live", get(|| async { StatusCode::OK }))
        .route("/health/ready", get(ready))
        .with_state(pool)
}
