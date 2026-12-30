# ADR-008: Error classification and retry

Status: accepted, 2026-12-29

## Context

Callers could only compare message texts, and repeating the wrong operation is dangerous.

## Decision

`ErrorKind` is derived from SQLSTATE. `is_transient` says that a condition may pass; `is_retryable_transaction` says that PostgreSQL rolled back and asks for a repeat, which holds only for serialization failures and deadlocks. Retrying is opt-in, bounded, and repeats the whole transaction. The async provider uses a loop (`RetryPolicy::attempts`).

## Alternatives

- Automatic retry: rejected, side effects outside the database would repeat unnoticed.
- An async closure like in the blocking API: the compiler cannot prove its future `Send`, so it fails inside `tokio::spawn`.

## Consequences

SQLSTATE 57014 covers both a statement timeout and a cancellation; PostgreSQL does not distinguish them.

## Compatibility

Existing `OrmError` variants stay; new ones were added.

## Verification

`errors_are_classified_by_sqlstate`, `serialization_failures_are_retried_as_a_whole`, `blocking_retry_is_bounded_and_selective`.
