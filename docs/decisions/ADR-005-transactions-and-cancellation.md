# ADR-005: Transactions, cancellation and unknown outcomes

Status: accepted, 2026-12-29

## Context

In async code any await can be the last one. A lost connection during `COMMIT` leaves the result unknown, and PostgreSQL answers `COMMIT` in a failed transaction with a rollback that looks like success.

## Decision

One transaction type issues the SQL for both providers and rolls back when dropped. Committing sends `SELECT 1; COMMIT`, so a failed transaction produces an error. Losing the connection at that point yields `UnknownCommitOutcome`. The unit of work marks itself as in doubt before it sends the commit and then refuses to save until the caller discards the changes.

## Alternatives

- Driver transaction types: cannot tell these cases apart and differ between providers.
- Retrying a commit automatically: could apply it twice.
- Checking `txid_status` after reconnecting: possible later; needs an extra round trip in every transaction.

## Consequences

Callers need an operation id to resolve an unknown outcome; `replacement.rs` shows how.

## Compatibility

`DbContext::transaction` keeps its signature and now reports ignored failures.

## Verification

`transactions.rs` cuts the connection before and after the server receives `COMMIT`, and cancels `save_changes` during a slow commit.
