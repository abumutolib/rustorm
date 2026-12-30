//! The guarantees the service promises, over real HTTP and against a real server.
#[path = "../../../rustorm/tests/common/mod.rs"]
mod common;

use axum_app::store::{self, Replacement};
use axum_app::{config, http, schema};
use common::{Proxy, TestDb};
use rustorm::prelude::*;
use time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

async fn start(config: &DbConfig) -> (AsyncConnectionPool, std::net::SocketAddr) {
    let pool = config::pool(config.clone()).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = http::router(pool.clone());
    tokio::spawn(async move { axum::serve(listener, router).await });
    (pool, address)
}

async fn migrated() -> TestDb {
    let test = TestDb::new();
    let mut db = AsyncDbContext::connect_with(&test.config).await.unwrap();
    let mut migrator = db.migrator();
    assert_eq!(migrator.run(&schema::migrations()).await.unwrap(), [1, 2]);
    // The entities and the migrated tables agree.
    let tables = [schema::Document::table_def(), schema::Receipt::table_def()];
    let drift = db.migration_sql(&tables).await.unwrap();
    assert!(drift.is_up_to_date(), "{drift}");
    test
}

/// A minimal HTTP client: status and body.
async fn send(
    address: std::net::SocketAddr,
    line: &str,
    key: Option<Uuid>,
    body: &str,
) -> (u16, String) {
    let key = key.map_or(String::new(), |k| format!("Idempotency-Key: {k}\r\n"));
    let request = format!(
        "{line} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Type: application/json\r\n{key}Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    let status = answer[9..12].parse().unwrap();
    (status, answer.split_once("\r\n\r\n").unwrap().1.into())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn documents_over_http() {
    let test = migrated().await;
    let (pool, address) = start(&test.config).await;
    let id = Uuid::new_v4();
    let url = format!("/documents/{id}");
    let put = format!("PUT {url}");
    assert_eq!(send(address, "GET /health/live", None, "").await.0, 200);
    assert_eq!(send(address, "GET /health/ready", None, "").await.0, 200);
    assert_eq!(send(address, &format!("GET {url}"), None, "").await.0, 404);
    let (status, created) = send(address, &put, None, r#"{"body":"one"}"#).await;
    assert_eq!(status, 201);
    assert!(created.contains("Z\""), "RFC 3339 in UTC: {created}");
    assert_eq!(send(address, &put, None, r#"{"body":"two"}"#).await.0, 409);
    assert_eq!(
        send(address, &format!("GET {url}"), None, "").await,
        (200, created)
    );

    let replace = format!("POST {url}/replacement");
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    let body = r#"{"body":"next"}"#;
    assert_eq!(send(address, &replace, None, body).await.0, 400);
    let (status, new) = send(address, &replace, Some(first), body).await;
    assert_eq!(status, 201);
    assert_eq!(send(address, &replace, Some(first), body).await, (200, new));
    assert_eq!(send(address, &replace, Some(second), body).await.0, 409);
    let missing = format!("POST /documents/{second}/replacement");
    assert_eq!(send(address, &missing, Some(second), body).await.0, 404);
    // An expired document is not found.
    let short = format!("PUT /documents/{second}");
    let expired = r#"{"body":"x","lifetime_seconds":0}"#;
    assert_eq!(send(address, &short, None, expired).await.0, 201);
    let expired = format!("GET /documents/{second}");
    assert_eq!(send(address, &expired, None, "").await.0, 404);
    // A key belongs to one document.
    let other = format!("POST /documents/{second}/replacement");
    assert_eq!(send(address, &other, Some(first), body).await.0, 422);

    assert!(pool.close(std::time::Duration::from_secs(5)).await);
    assert_eq!(send(address, "GET /health/ready", None, "").await.0, 503);
    assert_eq!(send(address, "GET /health/live", None, "").await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn many_requests_replace_once() {
    let test = migrated().await;
    // Two pools stand for two instances of the service.
    let pools = [
        config::pool(test.config.clone()).await.unwrap(),
        config::pool(test.config.clone()).await.unwrap(),
    ];
    let old = store::document(Uuid::new_v4(), "old".into(), Duration::HOUR);
    store::insert(&pools[0], &old).await.unwrap();
    let operations: Vec<_> = (0..10).map(|_| Uuid::new_v4()).collect();
    let tasks: Vec<_> = (0..100)
        .map(|n| {
            let (pool, operation, old) = (pools[n % 2].clone(), operations[n % 10], old.id);
            tokio::spawn(async move {
                store::replace(&pool, old, operation, "new", Duration::HOUR).await
            })
        })
        .collect();
    let (mut done, mut repeated, mut refused) = (0, 0, 0);
    for task in tasks {
        match task.await.unwrap().unwrap() {
            Replacement::Done(_) => done += 1,
            Replacement::Repeated(_) => repeated += 1,
            Replacement::AlreadyReplaced => refused += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((done, repeated, refused), (1, 9, 90));
    assert_eq!(test.scalar("SELECT count(*) FROM documents"), "2");
}

/// The answer to COMMIT is lost, once with the change stored and once without.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_SERVER"]
async fn a_lost_commit_is_resolved_through_the_receipt() {
    let test = migrated().await;
    for stored in [true, false] {
        let proxy = Proxy::start(&test.config, None);
        let config = proxy.config(&test.config);
        let pool = config::pool(config).await.unwrap();
        let old = store::document(Uuid::new_v4(), "old".into(), Duration::HOUR);
        store::insert(&pool, &old).await.unwrap();
        proxy.lose_next_commit(stored);
        let operation = Uuid::new_v4();
        let result = store::replace(&pool, old.id, operation, "new", Duration::HOUR).await;
        assert!(proxy.lost_a_commit());
        let new = match result.unwrap() {
            Replacement::Repeated(new) if stored => new,
            Replacement::Done(new) if !stored => new,
            other => panic!("stored: {stored}, {other:?}"),
        };
        let successor = format!("SELECT replaced_by FROM documents WHERE id = '{}'", old.id);
        assert_eq!(test.scalar(&successor), new.id.to_string());
        let count = format!(
            "SELECT count(*) FROM operation_receipts WHERE old_id = '{}'",
            old.id
        );
        assert_eq!(test.scalar(&count), "1");
    }
}
