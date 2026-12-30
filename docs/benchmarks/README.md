# Benchmarks

| Version | Results |
|---|---|
| 0.3.0 | [summary](0.3.0/README.md) · [full table, Windows, durable commits](0.3.0/windows-durable.md) |

Harness: [rustorm/benches/orm.rs](../../rustorm/benches/orm.rs). It starts its own server, so it needs
only the directory with `initdb`:

```sh
export RUSTORM_TEST_PG_BIN=/usr/lib/postgresql/16/bin
cargo bench -p rustorm --all-features --bench orm
```

`RUSTORM_BENCH_RUNS` changes the number of rounds. No regression threshold is enforced: machines
differ too much. Compare ratios within one run, never microseconds between two machines.
