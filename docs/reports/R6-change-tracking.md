# R6 — Derive macro, change tracking, relations

Mapping mistakes are compile errors. The unit of work respects soft delete, row versions and filters, and refuses to repeat a commit of unknown outcome. Relations load in two statements and no longer require `i32` keys.

Evidence: `derive.rs` (1 passing and 9 failing programs), scenarios `unit_of_work`, `relationships_with_any_key_type` (integer and UUID keys), `soft_delete_everywhere`

Open: no composite keys and no automatic change detection.
