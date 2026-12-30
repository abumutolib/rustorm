# ADR-010: API compatibility and versioning

Status: accepted, 2026-12-29

## Context

Several corrections change behaviour that programs may rely on, although the old behaviour was harmful.

## Decision

Release as 0.3.0, a breaking version under Cargo's rules for 0.x. Signatures are kept where possible. Changes without a compile error are listed first in the upgrade guide. Public enums are `#[non_exhaustive]`. The minimum Rust version is 1.85 and is raised only in minor versions; the exception is `time`, see [ADR-011](ADR-011-date-and-time.md).

## Alternatives

- 0.2.1: rejected, `migrate()` and filters behave differently.
- 1.0: rejected, there is no production experience yet.

## Consequences

`tokio-postgres` types in the API tie its major version to Rustorm's.

## Compatibility

See the [upgrade guide](../migration-guides/0.2-to-0.3.md).

## Verification

`examples/simple_select.rs` and `showcase.rs` from 0.2 run with only their connection setup changed. The MSRV job builds the library with Rust 1.85.
