# Testing

## On Linux, with one command

```sh
scripts/test-linux.sh                    # everything; scripts\test-linux.ps1 on Windows
scripts/test-linux.sh integration tls    # some steps
```

Needs only Docker with Compose. It starts PostgreSQL 16 twice, without and with TLS, on a private network
without published ports, runs the steps in a Linux container and removes what it created. The
repository is mounted read-only.

| Step | Checks |
|---|---|
| `lint`, `features`, `msrv`, `dependencies`, `package` | format, clippy, docs; every feature combination; Rust 1.85; advisories, licenses and sources; the packages build from their archives |
| `integration` | every test, doctest and example; **fails if one was skipped** |
| `tls` | the operating system's certificate store, before and after the test authority is installed *in the container* |
| `soak` | reliability; `RUSTORM_SOAK=short` (1 min), `extended` (10 min) or `long` (4 h) |

`PG_MAJOR` and `RUST_VERSION` choose versions. `KEEP_CACHE=1` keeps the build cache.

## Directly

| Command | Needs |
|---|---|
| `cargo test --workspace --all-features` | nothing; tests that need PostgreSQL are reported as *ignored* |
| `cargo test --workspace --all-features --tests -- --include-ignored` | both variables below |
| `cargo test -p rustorm --all-features --doc` | nothing; also compiles the README |

`RUSTORM_TEST_SERVER` is a connection string for a **disposable** server. Its database name
must start with `rustorm_test`, otherwise the tests refuse to run. The role must be allowed to
create databases and roles. Each test creates its own database and drops it.

`RUSTORM_TEST_PG_BIN` is the directory with `initdb` and `pg_ctl` (without shell quoting). The
restart and TLS tests use it to start private clusters in the temporary directory.

`DATABASE_URL` is never read.

```sh
initdb -D /tmp/rustorm-pg -U rustorm_test -A trust --no-sync
pg_ctl -D /tmp/rustorm-pg -o "-p 55432 -c fsync=off -c max_connections=300" -w start
createdb -h 127.0.0.1 -p 55432 -U rustorm_test rustorm_test
export RUSTORM_TEST_SERVER="Host=127.0.0.1;Port=55432;Database=rustorm_test;Username=rustorm_test;Password=x"
export RUSTORM_TEST_PG_BIN=/usr/lib/postgresql/16/bin
cargo test --workspace --all-features --tests -- --include-ignored
```

A cluster with `fsync=off` can be corrupted if it is killed. Delete it and run `initdb` again.

| File in `rustorm/tests` | Covers |
|---|---|
| `scenarios/mod.rs` | CRUD, queries, types, relations, unit of work, errors, migrations, savepoints; run by `parity_sync.rs` and `parity_async.rs` with identical assertions |
| `pool_sync.rs`, `pool_async.rs` | limits, timeouts, cancellation, session isolation, recovery, shutdown |
| `transactions.rs` | row locks, isolation, retries, deadlock, lost connection during `COMMIT`, concurrent migration runners |
| `replacement.rs` | 100 concurrent requests replace one record; exactly one wins |
| `restart.rs` | server crash and restart |
| `soak.rs` | load, crashes, cancellation and leaks over time; not part of `cargo test`, run it with `--test soak` |
| `tls_system_roots.rs` | the system's certificate store; only in the container |
| `tls.rs` | valid, unknown, mismatched, expired and client certificates; plain-text server |
| `redaction.rs` | no secrets or row data in logs and errors |
| `derive.rs`, `ui/` | macro diagnostics; refresh with `TRYBUILD=overwrite` and read the result |

`scripts/test-integration.sh` (or `.ps1`) runs all of this with both variables set, and fails if a test
was skipped.

Rules: never wait with a fixed sleep for something that can be polled (`common::eventually`), use
multi-threaded Tokio tests when a helper blocks, and add a scenario to `scenarios/mod.rs`
whenever both providers are affected.
