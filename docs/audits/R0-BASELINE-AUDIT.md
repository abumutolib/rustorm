# R0 — Baseline audit

Subject: commit `6684f3e`, version 0.2.0. Line numbers refer to that commit
(`git show 6684f3e:<file>`), paths to `rustorm/src` unless stated otherwise.

**Status of a finding.** *Confirmed*: reproduced by running 0.2.0 against a private PostgreSQL 16.15.
*Read*: follows from the code, not executed on 0.2.0. *Proposed*: a missing capability, not a defect.

**Severity.** P0: data loss, exposure of credentials, or a false report of success. P1: failure in
normal production conditions. P2: wrong behaviour with a workaround. P3: minor.

## What existed

Derive macro; `DbContext` and `DbSet` with CRUD, batches, soft delete and row version; query builder
with OR groups, sorting, paging and aggregates; one-to-many and many-to-one loading; unit of work;
automatic and named migrations; raw global filters; interceptors; seeding; a blocking pool; UUID and
chrono types. Blocking only, plain text only. 2 integration tests, 2 running and 22 ignored doctests,
none against a database. No CI. All of it still exists in 0.3.0.

## P0

| ID | Where | Finding | Status | Correction | Tests |
|---|---|---|---|---|---|
| A-01 | `config.rs:16` | Derived `Debug` prints the password. | Confirmed | Manual `Debug`; private field | `config::tests::formatting_redacts_the_password` |
| A-02 | `config.rs:50` | A malformed connection string error quotes part of the password. | Confirmed | Errors never quote input | `config::tests::bad_input_is_rejected_without_leaking` |
| A-03 | `config.rs:50` | `SslMode=Require` is ignored: the connection is plain text. | Confirmed | Verified TLS or an error | `tls.rs` |
| A-04 | `migration/diff.rs:9`, `migrator.rs:83` | `migrate()` drops columns missing from the entity, so a rename destroys data. | Confirmed | Refused; explicit opt-in | `auto_migration_never_destroys_implicitly` |
| A-05 | `tracking/tracker.rs:119` | Unit of work physically deletes `#[soft_delete]` rows. | Confirmed | One delete path for both | `soft_delete_everywhere` |
| A-06 | `context.rs:332`, all `tx.commit()` | Committing an aborted transaction returns `Ok` although nothing is stored. | Confirmed | Aborted state detected | `transactions_and_savepoints` |
| A-07 | `pool.rs:148` | Session state (`search_path`, role, open transaction) reaches the next borrower. | Confirmed for `search_path` | Reset before reuse | `session_state_does_not_leak` |
| A-08 | `main.rs:68,196` | A database password is committed in the example. | Confirmed | Read from the environment. **It stays in Git history: rotate it.** | — |

## P1

| ID | Where | Finding | Status | Correction | Tests |
|---|---|---|---|---|---|
| A-10 | `pool.rs:74-79` | A failed connection attempt lowers capacity permanently. | Read | Drop guard | `failed_connects_release_capacity` |
| A-11 | `pool.rs:101,143` | `take()` never releases capacity. | Confirmed | Released on extraction | `extraction_releases_capacity_once` |
| A-12 | `pool.rs:89` | Waiting for a connection has no limit. | Confirmed | Acquire timeout | `waiting_is_bounded_and_wakes_up` |
| A-13 | `pool.rs:63` | Dead connections are handed out. | Confirmed | Check before use | `dead_and_expired_connections_are_replaced`, `restart.rs` |
| A-14 | `query/builder.rs:591` | A global filter containing `OR` disables the other conditions, soft delete included. | Confirmed | Parentheses | `global_filters_cannot_be_bypassed` |
| A-15 | `dbset.rs:115,178` | Global filters do not restrict writes. | Read | Applied to writes | same |
| A-16 | `query/builder.rs:372,421`, `relation/include.rs:58,165` | Relations panic unless keys are `i32`. | Confirmed for UUID | Generic keys | `relationships_with_any_key_type` |
| A-17 | `relation/include.rs:46` | Relations ignore soft delete and global filters. | Confirmed for soft delete | Filters applied | same |
| A-18 | `query/builder.rs:208`, `dbset.rs` | Column and table names go into SQL unchecked: injection if a name comes from input. | Confirmed for `order_by` | Validated and quoted | `unsafe_or_contradictory_queries_are_rejected` |
| A-19 | `rustorm-macros/src/lib.rs:111` | An implicit `id` key is missing from generated tables. | Confirmed | Resolved before generation | `crud_and_generated_values`, `ui/pass.rs` |
| A-20 | `entity.rs:35` | A schema mismatch panics in `from_row`. | Read | `Decode` error | `schema_mismatch_is_an_error_not_a_panic` |
| A-21 | `migrator.rs:55,83` | No lock: concurrent runners can collide. | Read | Advisory lock | `concurrent_runners_apply_each_migration_once` |
| A-22 | `tracking/tracker.rs:119` | Deleting a tracked entity ignores `row_version`. | Read | Version compared | `optimistic_concurrency` |

## P2

| ID | Where | Finding | Status | Correction | Tests |
|---|---|---|---|---|---|
| A-30 | `rustorm-macros/src/lib.rs:122` | Without a key, the first field silently becomes the key. | Read | Compile error | `ui/fail_missing_key.rs` |
| A-31 | `rustorm-macros/src/lib.rs:337` | Unknown types become `TEXT` and fail at run time. | Read | Compile error | `ui/fail_unsupported_type.rs` |
| A-32 | `interceptor.rs:97`, `tracker.rs`, `include.rs` | Interceptors miss the unit of work, batches, relations and raw SQL. | Read | One execution path | `interceptors_see_every_operation_and_can_suppress` |
| A-33 | `dbset.rs:347` | `count` panics when an interceptor suppresses it. | Confirmed | Returns 0 | same |
| A-34 | `migration/schema.rs:97-163` | Schema reading joins by constraint name only and sees only `public`. | Read | Catalog queries by table | `identifiers_are_quoted` |
| A-35 | `migration/diff.rs:91` | Migrating a `SMALLSERIAL` table twice fails. | Confirmed | Types compared correctly | `every_type_round_trips` |
| A-36 | `migrator.rs:202` | Automatic migration names have one-second resolution and collide. | Read | Nanoseconds | — |
| A-37 | `migrator.rs:151` | `drop_tables` inserts names unchecked and cascades. | Read | Quoted; cascade is separate | `dropping_tables_is_exact` |
| A-38 | `query/builder.rs:267` | `single()` loads every matching row. | Read | `LIMIT 2` | `queries` |
| A-39 | `pool.rs:60` | A poisoned lock makes every later pool call panic. | Read | Recovered or `PoolClosed` | `a_panicking_borrower_returns_its_connection` |
| A-40 | `error.rs` | Server messages containing row values are part of `Display`. | Read | Classification only | `redaction.rs` |

## P3

| ID | Where | Finding | Status | Correction |
|---|---|---|---|---|
| A-50 | `README.md` | Documents a `.load()` method and `MigrationOp` shapes that do not exist. | Read | README is compiled as a test |
| A-51 | `rustorm-macros/src/lib.rs:51-278` | Mistakes surface as macro panics without a location. | Read | Located errors |
| A-52 | `Cargo.toml` | `main.rs` in a library crate builds a binary for every user. | Read | Moved to `examples/showcase.rs` |

Compatibility effects of all corrections are listed in the
[upgrade guide](../migration-guides/0.2-to-0.3.md).

## Defects found in the new code by its own tests

Fixed before completion; recorded because they show what the tests can detect.

| Finding | Test |
|---|---|
| `with_retry` with an async closure produced a future that is not `Send` and could not be spawned | `serialization_failures_are_retried_as_a_whole` |
| Rejected certificates were classified as transient connection errors | `tls.rs` |
| Pool statistics counted a connection twice during checkout | `contention_never_exceeds_the_limit` |
| One old non-transactional migration made later batches non-atomic | `versioned_migrations` |

Found by the independent code review and covered by a test:

| Finding | Severity | Test |
|---|---|---|
| Runners waiting for the lock deadlocked with `CREATE INDEX CONCURRENTLY` and could leave an invalid index recorded as applied | P1 | `concurrent_runners_build_an_index_concurrently` |
| Updating with an old copy restored a soft-deleted row | P2 | `a_stale_update_does_not_undelete` |
| The description of `RawSql` in errors could contain a password | P2 | `descriptions_do_not_reveal_literals` |
| Type aliases and foreign keys with foreign names were reported as different forever | P3 | `schema_comparison_settles` |

Four corrections had no test at first. They have one now, and each test fails when the defect is put
back:

| Finding | Test |
|---|---|
| The minimum fill of the async pool could exceed the limit by one connection in a race | `filling_reserves_capacity_before_counting` (unit test) |
| After a network loss each dead idle connection was waited for separately | `a_dead_network_costs_one_check_and_not_one_per_connection`, both pools |
| A transaction block could stay open after an unusual commit error | `a_failed_commit_never_leaves_the_block_open` |
| A cancelled migration kept its session lock | `a_cancelled_migration_does_not_keep_the_lock` |

Writing the second test showed that the correction had **never worked in the blocking pool**: the
driver waited for the vanished server while the dead client was being dropped. Such clients are now
dropped in a helper thread.

## Proposed capabilities

Async provider, TLS, transaction options, savepoints, locks, retries, typed columns, versioned
migrations, error classification, tracing, CI, benchmarks. Their status is in the
[tracker](../roadmap/IMPLEMENTATION-STATUS.md).
