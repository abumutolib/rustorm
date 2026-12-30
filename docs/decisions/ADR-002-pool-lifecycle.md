# ADR-002: Own pools with guard-based accounting

Status: accepted, 2026-12-29

## Context

The old pool lost capacity on errors, waited forever, and shared session state between borrowers.

## Decision

Two small pools, one per provider, with the same settings. Capacity is a guard that is released on drop. A connection is checked with a round trip before use and reset with `RESET_SQL` afterwards; if either fails, it is discarded. A connection whose query was cancelled is always discarded, after asking the server to cancel the query. Waiting is first come, first served.

## Alternatives

- `r2d2`, `deadpool`, `bb8`: workable, but two libraries with different semantics, and the reset, cancellation and statistics would still have to be written.
- `DISCARD ALL`: cannot run in the same batch as the rollback, and would empty the statement cache ([ADR-012](ADR-012-statement-cache.md)).
- Trusting `is_closed()`: does not notice a peer that vanished.

## Consequences

Each checkout costs a round trip, and each return another one. The blocking pool has no background thread: idle connections expire on use, and `min_connections` is established only once. Its reset runs in the caller's thread and is limited only by `network_timeout` ([ADR-013](ADR-013-timeouts.md)). Dead blocking clients are dropped in a helper thread, because the driver waits for the server there.

## Compatibility

`ConnectionPool::new` and `get` stay. `take` is deprecated because it takes a connection out of the limit.

## Verification

`pool_sync.rs`, `pool_async.rs` (including 300 randomly cancelled transactions), `restart.rs`.
