# Document service

A small Axum service that shows how Rustorm is meant to be used in production. It stores
documents and replaces them exactly once, even if requests are repeated, compete with each
other or lose their connection during `COMMIT`.

```sh
export APP_DB_HOST=db.internal APP_DB_NAME=documents APP_DB_USER=app APP_DB_PASSWORD=...
export APP_DB_CA_FILE=/etc/ssl/company-ca.pem   # leave out to use the system's authorities
cargo run -p axum-app -- migrate --dry-run      # what would change
cargo run -p axum-app -- migrate                # a deployment step, not part of the start
RUST_LOG=info,rustorm=debug cargo run -p axum-app
```

For a local server without TLS set `APP_DB_TLS=disable`. `APP_DB_PORT` and `APP_LISTEN` are
optional.

| Request | Answer |
|---|---|
| `PUT /documents/{id}` with `{"body": "...", "lifetime_seconds": 60}` | 201, or 409 if the id exists |
| `GET /documents/{id}` | 200, or 404 if unknown or expired |
| `POST /documents/{id}/replacement` with the header `Idempotency-Key: <uuid>` | 201; 200 for a repetition; 409 if another request was first; 422 if the key belongs to another document |
| `GET /health/live`, `GET /health/ready` | process is up; a database connection works |

Any request can also answer 503 with `Retry-After` while the database is unreachable or busy.

## Decisions worth copying

| Topic | Where | Decision |
|---|---|---|
| Features | [Cargo.toml](Cargo.toml) | `default-features = false` with `async`, `time`, `tls-rustls`, `tracing`: neither the blocking driver nor `chrono` is built |
| Pool | [config.rs](src/config.rs) | instances × `max_connections` stays below the server's limit; waiting for a connection ends after 3 s instead of piling up requests |
| TLS | [config.rs](src/config.rs) | certificate and host name are verified by default; plain text has to be asked for by name |
| Timeouts | [config.rs](src/config.rs) | connect 5 s; the *server* ends statements after 10 s and waits for locks after 3 s |
| Transactions | [store.rs](src/store.rs) | lock the row first, then check, then write; an early `return` rolls back |
| Deadlocks | [store.rs](src/store.rs) | `RetryPolicy` repeats the whole transaction, and only errors that guarantee a rollback |
| Unknown commit | [store.rs](src/store.rs) | never repeated blindly: the receipt, read under the same lock, tells what happened |
| Cancellation | [http.rs](src/http.rs) | a disconnected client drops the handler; the query is cancelled and the session is not reused |
| Errors | [http.rs](src/http.rs) | the status follows `error.kind()`; the log line contains no values |
| Statement cache | — | on by default, 128 per connection. Turn it off with `.statement_cache(0)` behind a transaction-pooling proxy |
| Migrations | [schema.rs](src/schema.rs) | versioned, listed with `--dry-run`, raw SQL confirmed one by one |

[tests/service.rs](tests/service.rs) checks these promises: 100 concurrent requests from two
instances, and a commit whose answer is lost with and without the change being stored.
