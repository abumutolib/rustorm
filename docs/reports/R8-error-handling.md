# R8 — Error handling

Errors carry a kind derived from SQLSTATE and helpers for the usual decisions. Decision: [ADR-008](../decisions/ADR-008-errors-and-retry.md).

Evidence: `errors_are_classified_by_sqlstate`, `schema_mismatch_is_an_error_not_a_panic`, `tls.rs`

Open: a statement timeout and a cancellation share SQLSTATE 57014.
