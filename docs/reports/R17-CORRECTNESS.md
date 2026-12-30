# R17: Remaining correctness gaps

| Gap | Result | Test |
|---|---|---|
| Four corrections without a test | tests written; each fails when the defect is put back | [audit](../audits/R0-BASELINE-AUDIT.md#defects-found-in-the-new-code-by-its-own-tests) |
| R17.1: comparison ignored nullability, defaults and primary keys | compared and corrected; what cannot be resolved is reported as `Unsupported` | `schema_drift_*`, `drift_in_empty_tables_*` |
| R17.2: raw SQL in migrations was not controlled | needs `allow_raw_sql()`, separate from `allow_destructive()`; `dry_run` shows it first. No parser guesses what it does | `raw_sql_needs_its_own_authorization` |
| R17.3: the blocking provider could hang while connecting | `connect_timeout` covers the whole attempt; keepalive finds vanished peers; server-side limits can be set | `a_silent_server_hits_the_connect_timeout`, `a_dead_network_costs_one_check_and_not_one_per_connection`, `session_timeouts_*` |
| R17.4: system certificates were tested only for rejection | the same server is refused before and accepted after its authority is installed in the container | `tls_system_roots.rs` |

**Found on the way:** an earlier correction, "each dead idle connection is waited for only once", never worked in the blocking pool, because the driver waits for the server while a client is dropped. Corrected.

**Not guaranteed:** a strict overall limit for a blocking call. [ADR-013](../decisions/ADR-013-timeouts.md) explains what each timeout covers.
