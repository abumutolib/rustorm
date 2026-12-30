# R4 — Transactions

Isolation levels, read-only mode, local timeouts, savepoints, four lock strengths with `NOWAIT` and `SKIP LOCKED`, bounded retries, row versions and conditional updates. Aborted and unknown commits are reported as such. Decision: [ADR-005](../decisions/ADR-005-transactions-and-cancellation.md).

Evidence: `transactions.rs` (11 tests), `replacement.rs` (100 concurrent requests, two pools)

Open: resolving an unknown outcome is up to the application.
