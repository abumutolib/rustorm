# ADR-012: Prepared statement cache

Status: accepted, 2026-12-29

## Context

The drivers prepare SQL text on every call. That costs an additional round trip and a parse, more than everything Rustorm itself does ([measurements](../benchmarks/0.3.0/README.md)).

## Decision

Each connection owns a least-recently-used cache of prepared statements, 128 by default. It is used by generated statements and by raw SQL with parameters. `DbConfig::statement_cache(n)` changes the size; 0 turns it off.

- **Key:** the SQL text. Values are never part of it. The server derives the parameter types from the text, so equal text means equal types. `where_in` binds one array, so its length does not create new statements.
- **Ownership:** the cache belongs to the connection and needs no lock. Statements are never shared between connections.
- **Eviction:** the evicted statement is closed on the server.
- **Pool:** statements survive the reset on return. They hold no session state. The reset runs `RESET ALL`, but not `DEALLOCATE ALL` or `DISCARD ALL`.
- **Stale statements:** two errors mean that a statement was not executed: SQLSTATE 26000 (it no longer exists) and 0A000 raised by `RevalidateCachedQuery` (its result type changed). Outside a transaction the statement is prepared again and executed, at most three attempts in all. Inside one, PostgreSQL has already aborted the transaction, so the error is returned; `is_retryable_transaction()` is true for it, and the next attempt prepares anew.
- **Metrics:** `PoolStats::statement_cache` counts hits, misses, evictions, invalidations, failed preparations and the current size. No SQL is exposed.

On by default, because the gain applies to nearly every program, and repeating is limited to errors that prove nothing ran.

## What happens when

| Event | Effect |
|---|---|
| `DISCARD ALL`, `DEALLOCATE ALL` through raw SQL | the next use gets 26000 and prepares again |
| `RESET ALL`, `SET ROLE` | none; PostgreSQL plans again when the role matters |
| `SET search_path` | PostgreSQL resolves names again; if the columns differ, the statement is prepared again |
| migration in another process | plans are renewed by the server; changed result types as described above |
| rollback | statements stay; preparing is not transactional |
| connection replaced or pool closed | the cache goes with the connection |

## Alternatives

- One cache for the pool: prepared statements exist per server session, so it could save nothing.
- Unnamed statements with explicit types: one round trip without a cache, but still a parse each time, and every type must be known to the client.
- Off by default: rejected, see above.

## Consequences

- Server memory grows with the number of distinct statements per connection. 128 statements with 1 to 128 conditions took 6 MiB per connection in the benchmark. Lower the size for many connections with large generated queries.
- A proxy that pools **transactions** gives each transaction another server session. Prepared statements then fail or, worse, a name could belong to somebody else's statement. Use `statement_cache(0)`; even then the driver uses named statements for one call, so transaction pooling remains unsupported. Session pooling works like a direct connection.

## Compatibility

No signature changes. `DbContext` now holds a wrapper that dereferences to `postgres::Client`.

## Verification

The statement cache scenarios on both providers, the pool suites, and the benchmark.
