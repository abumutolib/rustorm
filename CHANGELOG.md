# Changelog

## 0.3.0 (unreleased)

See [the upgrade guide](docs/migration-guides/0.2-to-0.3.md) for everything that may need changes.

### Added

- Native async provider: `AsyncDbContext`, `AsyncDbSet`, `AsyncConnectionPool` (feature `async`).
- Verified TLS with system or custom roots and client certificates (feature `tls-rustls`).
- Pool builder with timeouts, lifetimes, statistics and shutdown.
- Transactions with isolation level, timeouts, savepoints, row locks and bounded retries.
- Typed columns, `where_in`, `pluck`, set-based `update` and `delete`, `add_returning`.
- Versioned migrations with checksums, status, rollback and a lock against concurrent runners.
- `time` types (feature `time`, on by default); `chrono` types moved to the feature `chrono`.
- Prepared statement cache per connection, with statistics in `PoolStats`.
- `network_timeout`, `statement_timeout`, `lock_timeout` and `statement_cache` in `DbConfig`.
- `Migrator::dry_run`, `allow_raw_sql`, `#[sql_default]`; the schema comparison covers nullability,
  declared defaults and primary keys, and reports what it cannot resolve.
- `ErrorKind`, SQLSTATE access, and `UnknownCommitOutcome`.
- `TracingInterceptor` (feature `tracing`), JSON and decimal support, arrays, dates and times.
- Derive attributes `generated`, `sql_type`, `not_mapped` and `rustorm(crate = "..")`.

### Changed

- **`chrono` is no longer enabled by default.**
- `migrate()` refuses to lose or convert data.
- Raw SQL in a versioned migration must be confirmed.
- Soft delete and global filters apply everywhere, including `save_changes`.
- Identifiers are validated and quoted. Mapping mistakes are compile errors.
- `row_version` conflicts are detected for deletes too.
- Minimum Rust version is 1.85.

### Fixed

- Connecting to a server that accepts and stays silent never returned with the blocking provider.
- The pool lost capacity after a failed connection attempt and after `take()`, handed out dead
  connections, waited without limit, and leaked session state to the next borrower.
- Committing an aborted transaction reported success.
- Passwords appeared in `Debug` output and connection string errors.
- Relations panicked for keys other than `i32`.
- Schema mismatches panicked instead of returning an error.
- The implicit `id` primary key was missing from generated tables.
- Interceptors missed the unit of work, batches, relations and raw SQL.

### Deprecated

- `ConnectionPool::take`.

## 0.2.0

- Add PostgreSQL UUID support for `Uuid` and `Option<Uuid>` entity fields.
- Add `TIMESTAMPTZ` support for `DateTime<Utc>` and nullable timestamps.
- Add `TIMESTAMP` support for `NaiveDateTime`.
- Generalize primary-key lookup, delete, restore, and range-delete operations while preserving integer-key compatibility.

