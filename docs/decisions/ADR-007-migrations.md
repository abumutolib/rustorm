# ADR-007: Migration execution and locking

Status: accepted, 2026-12-29

## Context

`migrate()` could drop columns, and several application instances may start at once.

## Decision

Versioned migrations with a stored checksum, run under a database-wide advisory lock. Waiting runners poll outside a transaction, because an open snapshot would deadlock with `CREATE INDEX CONCURRENTLY`. If all pending migrations are transactional, they commit together. Those marked non-transactional run one by one under a session lock. Every operation has a risk class; destructive ones need `allow_destructive()` per migration. The automatic comparison refuses to lose or convert data.

Raw SQL is not parsed. It could do anything, so it counts as destructive and needs its own confirmation, `allow_raw_sql()`, by which a person states that they have read it. `Migrator::dry_run` lists the pending operations with SQL and risk, and executes nothing.

The comparison covers columns, types, nullability, defaults declared with `#[sql_default]`, primary keys and foreign keys. Not compared are indexes, `UNIQUE` and `CHECK` constraints, constraints over several columns, and defaults that only the database has. Differences that it cannot resolve are reported in `MigrationResult::unsupported` instead of being passed over.

## Alternatives

- A lock row in a table: survives a crash and needs manual cleanup.
- SQL files with a command line tool: not needed yet; `RawSql` accepts file contents.
- Guessing renames: rejected, a wrong guess destroys data.
- Searching raw SQL for dangerous words: rejected, functions, `DO` blocks and comments defeat it.

## Consequences

Adding `NOT NULL` fails if the table contains nulls; the transaction is then rolled back. Defaults are compared as text, so an unusual spelling can look different and be set again, which is harmless. A column without `#[sql_default]` keeps whatever default the database has. The checksum detects accidents, not attacks. The advisory lock does not work through a transaction-pooling proxy for non-transactional migrations. A non-transactional migration that fails halfway stays partly applied and must be repeatable.

## Compatibility

The history table of 0.2 is extended in place.

## Verification

`schema_drift_*`, `drift_in_empty_tables_*`, `raw_sql_needs_its_own_authorization`, `versioned_migrations`, `history_of_version_0_2_is_upgraded`, `concurrent_runners_apply_each_migration_once` (8 runners), `concurrent_runners_build_an_index_concurrently` (6 runners), `a_blocked_migration_runner_gives_up`, `a_cancelled_migration_does_not_keep_the_lock`.
