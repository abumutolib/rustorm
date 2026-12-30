# ADR-009: Observability and redaction

Status: accepted, 2026-12-29

## Context

Operators need to see slow and failing statements, but PostgreSQL puts row values into messages.

## Decision

Interceptors see every statement. The optional `tracing` feature emits operation, table, duration, rows and SQLSTATE, plus pool and transaction events. SQL text, values and server messages are left out. `Display` and `Debug` of errors follow the same rule; the original stays reachable through `db_error()` and `source()`.

## Alternatives

- Logging redacted SQL: raw SQL can contain data that no redaction recognises reliably.
- A metrics dependency: `PoolStats` and events are enough to feed any system.

## Consequences

Reporters that print the whole source chain reveal the server message. This is documented in the README.

## Compatibility

`QueryEvent` is now `#[non_exhaustive]`.

## Verification

`redaction.rs` searches the full trace output for a password, row values and SQL.
