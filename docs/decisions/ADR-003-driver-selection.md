# ADR-003: postgres and tokio-postgres

Status: accepted, 2026-12-29

## Context

The project needs a wire protocol implementation for both providers and rules out other ORMs and SQLx.

## Decision

Keep `postgres` for blocking use and add `tokio-postgres`. The first is built on the second, so types, rows and errors are shared.

## Alternatives

- An own protocol implementation: out of scope and risky.
- `spawn_blocking`: see ADR-001.

## Consequences

`tokio-postgres` types are part of the public API and are re-exported. The driver has no accessor for TLS errors, so Rustorm recognises them by a fixed phrase; if that changes, a TLS error would be reported as a connection error.

## Compatibility

`postgres::Client` is still accepted by `DbContext::from_client`.

## Verification

Parity scenarios; `tls.rs` pins the error classification.
