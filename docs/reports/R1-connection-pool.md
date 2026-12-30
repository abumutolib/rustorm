# R1 — Connection pool

Capacity is held by drop guards, waiting is bounded, connections are checked before use and reset after it, and settings are validated. Statistics, idle and lifetime limits and shutdown are new. Decision: [ADR-002](../decisions/ADR-002-pool-lifecycle.md).

Evidence: `pool_sync.rs` (9 tests), `pool_async.rs` (10), `restart.rs` (1)

Open: the blocking pool has no background thread. Its reset is limited by `network_timeout` since [R17](R17-CORRECTNESS.md).
