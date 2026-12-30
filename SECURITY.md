# Security

## Reporting

Please do not open a public issue. Use *Report a vulnerability* on the Security tab of
https://github.com/abumutolib/rustorm (the maintainer must enable private reporting there). Only the
latest version receives fixes.

## What Rustorm guarantees

- Values are sent as parameters. Table and column names are validated and quoted.
- TLS, when required, verifies chain, host name and expiry, and never falls back to plain text.
- Passwords do not appear in `Debug`, `Display`, errors or events.
- Errors and events do not contain row values or PostgreSQL's messages.
- A pooled connection is reset before someone else gets it.
- Cached statements are found by their SQL text; values are never part of the key or the statistics.
- Raw SQL in a versioned migration does not run without `allow_raw_sql()`.

## Dependencies

`cargo deny` checks advisories, licenses and sources. One exception exists: `chrono` is unmaintained
(RUSTSEC-2026-0543). It is built only with the optional feature `chrono`; the default and the
recommended configuration do not contain it. See [ADR-011](docs/decisions/ADR-011-date-and-time.md).

## What remains your responsibility

- Credentials that were ever committed stay in the Git history. Treat them as public and change them.
- **TLS is off by default.** Require it for any connection that leaves the machine.
- `where_raw`, `raw_query`, `raw_execute`, `add_global_filter`, `MigrationOp::RawSql`,
  `AlterColumnType` and `#[sql_type]` take SQL as it is. Never build it from user input.
- Global filters are a convenience, not isolation between tenants. Use row-level security.
- `source()` and `db_error()` return the original server error, which can contain row values.
- `QueryEvent::sql` contains raw SQL as you wrote it.
- The password stays in memory as long as the configuration or pool exists.
- Give the application a role without rights to change the schema, and run migrations with another.
