# R19: Reliability

**Passed, on Linux, in 609 seconds.** Reproduce with `RUSTORM_SOAK=extended scripts/test-linux.sh soak`. PostgreSQL 16.16, rustc 1.98.1, release build, a private server on the same machine. `short` (54 s) also passed on Windows. The four-hour profile was **not** run.

## Load and faults

Seven phases, run twice, 40 s each: pools of 1 to 32 connections with 1 to 500 tasks. The tasks read, transfer money under row locks, replace records with an operation id, update by version, send more SQL shapes than the cache holds, cancel queries and abandon transactions.

Meanwhile sessions are killed, a column type is altered, migration runners compete, connections expire after 3 s, and the server is stopped and started 10 times. The last pool is closed under full load.

## Checked after every phase

- The sum of all balances is unchanged; every record has exactly one current version.
- Every acknowledged replacement is in the database.
- The pool never exceeded its limit, gives out its full capacity again, and leaves no session on the server.
- Only errors that the faults explain occurred.

## Results

| Measure | Value |
|---|---|
| Successful async operations | 1,383,409 |
| Blocking transactions, 4 connections, 16 threads | 227,145; 106 failed as expected |
| Median lookup in the same phase, first and last | 81 µs and 79 µs |
| Live heap between the same phases | −4 KiB |
| Tokio tasks left | 0 |

| Pool | Tasks | s | Operations | per s | P50 µs | P99 µs | Max. waiting | Cache hits / evicted / outdated | Unknown commits that had succeeded | Heap KiB | Failures by kind |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 8 | 50 | 40 | 136448 | 3411 | 81 | 4488 | 46 | 79 % / 424 / 34 | 0 of 0 | 355 | ConcurrencyConflict 54, Connection 83, UnknownCommitOutcome 2 |
| 1 | 1 | 40 | 16312 | 408 | 186 | 1757 | 1 | 79 % / 53 / 1 | 0 of 0 | 71 | Connection 40, UnknownCommitOutcome 1 |
| 1 | 10 | 40 | 20109 | 503 | 78 | 1145 | 10 | 78 % / 53 / 2 | 0 of 0 | 75 | Connection 241, UnknownCommitOutcome 1 |
| 2 | 50 | 40 | 41528 | 1038 | 71 | 1625 | 50 | 77 % / 89 / 9 | 0 of 1 | 179 | ConcurrencyConflict 1, Connection 705, UnknownCommitOutcome 3 |
| 16 | 100 | 40 | 170629 | 4266 | 171 | 9912 | 92 | 78 % / 518 / 74 | 0 of 0 | 355 | ConcurrencyConflict 167, Connection 1800, UnknownCommitOutcome 1 |
| 32 | 500 | 42 | 167913 | 4198 | 605 | 16510 | 481 | 79 % / 570 / 160 | 0 of 1 | 351 | ConcurrencyConflict 518, Connection 10525, UnknownCommitOutcome 6 |
| 8 | 50 | 40 | 144797 | 3620 | 67 | 3963 | 46 | 79 % / 427 / 34 | 0 of 1 | 355 | ConcurrencyConflict 54, Connection 84, UnknownCommitOutcome 5 |
| 8 | 50 | 40 | 141841 | 3546 | 73 | 3838 | 47 | 78 % / 503 / 30 | 0 of 1 | 355 | ConcurrencyConflict 44, Connection 81, UnknownCommitOutcome 1 |
| 1 | 1 | 40 | 20627 | 516 | 80 | 1553 | 1 | 79 % / 73 / 7 | 0 of 0 | 107 | Connection 45, UnknownCommitOutcome 1 |
| 1 | 10 | 40 | 19712 | 493 | 84 | 1146 | 10 | 78 % / 74 / 3 | 0 of 0 | 75 | Connection 351, UnknownCommitOutcome 1 |
| 2 | 50 | 40 | 41262 | 1032 | 76 | 1559 | 50 | 78 % / 146 / 13 | 0 of 1 | 180 | ConcurrencyConflict 1, Connection 580, UnknownCommitOutcome 2 |
| 16 | 100 | 40 | 162956 | 4074 | 186 | 9935 | 91 | 78 % / 503 / 73 | 0 of 3 | 356 | ConcurrencyConflict 170, Connection 1273, UnknownCommitOutcome 6 |
| 32 | 500 | 44 | 163029 | 4076 | 559 | 16343 | 484 | 79 % / 561 / 126 | 0 of 2 | 351 | ConcurrencyConflict 469, Connection 10606, UnknownCommitOutcome 8 |
| 8 | 50 | 40 | 136246 | 3406 | 79 | 4478 | 47 | 79 % / 494 / 36 | 0 of 1 | 351 | ConcurrencyConflict 44, Connection 81, PoolClosed 50, UnknownCommitOutcome 2 |

`Connection` counts refused work while the server was down or a session had been killed. "Unknown commits that had succeeded" covers replacements, which leave a receipt to look up; `UnknownCommitOutcome` counts all transactions.

## Limits of this evidence

Ten minutes show no quick leak; they say nothing about days. Client and server shared one machine, so real network faults were only imitated.
