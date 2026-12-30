# R7 — Migrations

Versioned migrations with checksums, status, rollback, risk classes and an advisory lock. The automatic comparison refuses to lose data. The review found a deadlock with concurrent index builds; it was reproduced and fixed. Decision: [ADR-007](../decisions/ADR-007-migrations.md).

Evidence: scenarios `versioned_migrations`, `auto_migration_never_destroys_implicitly`, `schema_comparison_settles`; `transactions.rs` with 8 and 6 concurrent runners

Closed later: raw SQL needs its own confirmation, and the comparison covers more, see [R17](R17-CORRECTNESS.md).
