# R16: Prepared statement cache

**Implemented, tested and measured.** On by default with 128 statements per connection. Design and the behaviour for `DISCARD ALL`, `SET ROLE`, `search_path`, migrations, rollback and shutdown: [ADR-012](../decisions/ADR-012-statement-cache.md).

| Requirement | Evidence |
|---|---|
| Statements never cross connections; they disappear with the connection | `cached_statements_live_and_die_with_their_connection`, both pools |
| Statements survive recycling; session state does not | the same test, and `session_state_does_not_leak` |
| Bounded, evicts the least recently used | statement cache scenarios, both providers |
| Repairs itself after `DISCARD ALL`, `DEALLOCATE ALL` and schema changes | the same scenarios |
| No replay inside a transaction | the same scenarios: the error is returned and marked as retryable |
| Correct with many tasks and evictions | `cached_statements_under_concurrency` |
| No values in keys or statistics | by construction: the key is the SQL text, statistics are numbers |

**Effect:** short statements take 37 to 61 % less time than with the plain driver given SQL text, 1000-row reads 13 to 16 % less. [Measurements](../benchmarks/0.3.0/README.md).

**Found by its tests:** a statement can become outdated again between preparing and executing it while another session alters the table. One repetition was not enough; there are now at most three attempts, and only for errors that prove nothing ran.

**Limitation:** transaction-pooling proxies are unsupported, also with the cache turned off.
