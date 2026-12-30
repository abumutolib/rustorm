# Implementation status

As of 2026-12-30, version 0.3.0 (unreleased). VERIFIED means that a listed test or command ran
successfully. IMPLEMENTED means written but not executed where it matters.

| ID | Description | Status | Evidence | Remaining risk |
|---|---|---|---|---|
| R0 | Baseline audit | VERIFIED | [audit](../audits/R0-BASELINE-AUDIT.md) | findings marked *Read* were not reproduced on 0.2.0 |
| R1 | Connection pools | VERIFIED | `pool_sync`, `pool_async`, `restart` | the blocking pool has no background thread |
| R2 | Configuration, secrets, TLS | VERIFIED | `config::tests`, `tls`, `tls_system_roots` | TLS is off unless requested |
| R3 | Async provider | VERIFIED | `parity_sync`, `parity_async` | no production use yet |
| R4 | Transactions, locks, concurrency | VERIFIED | `transactions`, `replacement` | unknown outcomes need an operation id in the application |
| R5 | Query builder, identifiers, types | VERIFIED | scenarios | — |
| R6 | Derive macro, unit of work, relations | VERIFIED | `derive`, scenarios | no composite keys |
| R7 | Migrations | VERIFIED | scenarios, `transactions` | indexes and `CHECK` are not compared |
| R8 | Error classification | VERIFIED | scenarios, `tls` | TLS errors are recognised by a driver phrase |
| R9 | Observability | VERIFIED | `redaction` | log content tested with the blocking provider only |
| R10 | Test suites | VERIFIED | 131 tests, 27 doctests, 14 examples on Windows and Linux | — |
| R11 | Benchmarks | replaced by R20 | | |
| R12 | CI | replaced by R23 | | |
| R13 | Examples and README | VERIFIED | all executed; README compiled | — |
| R14 | AI customization | IMPLEMENTED | links checked | not tried in each assistant |
| R15 | `time`, optional `chrono` | VERIFIED | [report](../reports/R15-DATE-TIME.md) | `time` advisory on Rust below 1.88 if a program parses dates |
| R16 | Prepared statement cache | VERIFIED | [report](../reports/R16-STATEMENT-CACHE.md) | transaction-pooling proxies unsupported |
| R17 | Correctness gaps | VERIFIED | [report](../reports/R17-CORRECTNESS.md) | no strict overall limit for blocking calls |
| R18 | Linux and containers | VERIFIED | [report](../reports/R18-LINUX-VALIDATION.md) | x86-64 only, on WSL 2 |
| R19 | Reliability | VERIFIED | [report](../reports/R19-RELIABILITY.md) | minutes, not days |
| R20 | Benchmarks with durable commits | VERIFIED | [report](../reports/R20-BENCHMARKS.md) | one machine, Windows |
| R21 | Integration example | VERIFIED | [report](../reports/R21-INTEGRATION.md) | not a real service |
| R22 | Release review | VERIFIED | [report](../reports/R22-RELEASE-REVIEW.md) | **crate names are taken; LICENSE file is missing** |
| R23 | CI | IMPLEMENTED | [report](../reports/R23-CI.md) | **never run on GitHub** |

## Deferred

| ID | Description | Why |
|---|---|---|
| D-01 | Remove the `chrono` feature | planned for 0.4, breaks existing programs |
| D-02 | Composite primary keys, many-to-many helper | new features, not needed for the target scenarios |
| D-03 | PgBouncer in transaction mode | needs unnamed statements; the drivers do not offer them for all calls |
| D-04 | Cancelling blocking queries over TLS | possible through the driver, no Rustorm API |
| D-05 | Comparison of indexes, `UNIQUE` and `CHECK` | versioned migrations cover the need |
| D-06 | Migration CLI, reverse engineering, other databases | outside the scope of 0.3 |
