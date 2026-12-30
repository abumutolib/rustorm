# Benchmarks of 0.3.0

One developer machine. Not a promise about your hardware.

## Method

- Intel Core i7-12700H, 32 GB RAM, Windows 11, rustc 1.100.0, release build; PostgreSQL 16.15 on the same
  machine over loopback, without TLS. On a real network the round trip dominates even more.
- Durable settings: `fsync`, `synchronous_commit` and `full_page_writes` are on. `wal_sync_method` is
  `open_datasync`, which on Windows does not guarantee that the drive's own cache is flushed, so
  commits on a server can be slower.
- 9 rounds. In each, all variants of an operation run one after the other in changing order. The
  machine switches between a fast and a slow state; the last column of the full table therefore
  compares variants within the same round.
- Errors stop the program. There were none.

An earlier measurement, with `fsync=off` and one round, was several times slower in absolute terms and
is not comparable. These numbers replace it.

## Results

P50 in microseconds. "Driver" is the plain driver with SQL text, "prepared" the same with a statement
prepared once by hand.

| Operation | Driver | Prepared | Rustorm, cache off | Rustorm, cache on |
|---|---|---|---|---|
| read one row, sync | 121 | 43 | 124 | 47 |
| read one row, async | 163 | 57 | 166 | 65 |
| read 1000 rows, async | 569 | 460 | 595 | 476 |
| insert, sync | 191 | 107 | 197 | 111 |
| insert, async | 245 | 133 | 258 | 146 |
| lock a row and update it, async | 587 | 326 | 642 | 369 |
| atomic replacement of a record, 4 statements, async | 754 | 420 | 820 | 459 |

| Pool, async, 8 connections, 64 tasks | Per second | P50 | P99 |
|---|---|---|---|
| cache off | 14420 | 3731 | 37237 |
| cache on | 20244 | 2401 | 37116 |

## Reading them

- **Rustorm adds 2 to 9 % to the driver** doing the same work without preparation.
- **The statement cache takes 37 to 61 % off short statements** compared with the driver given SQL text,
  and 13 to 16 % off a query with 1000 rows, where transferring rows dominates.
- **The cache costs server memory:** 128 statements with 1 to 128 conditions took 6 MiB in one
  connection.
- **Isolation has a price.** Checking out, resetting and returning a connection takes 87 µs with the
  blocking pool and 120 µs with the async one, of which the caller sees 56 µs. Several operations in
  one checkout pay it once.
- **The high P99 under contention is waiting time:** 64 callers share 8 connections.
