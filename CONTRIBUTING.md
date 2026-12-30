# Contributing

You need Rust stable and, for integration tests, a disposable PostgreSQL 16.
[docs/testing](docs/testing/README.md) shows how to start one.

```sh
cargo fmt --all
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-features
cargo test --workspace --all-features --tests -- --include-ignored
```

- Open an issue before a large change.
- Behaviour changes need a test that fails without them. If both providers are affected, put it in
  `rustorm/tests/scenarios/mod.rs`.
- Add a line to the changelog, and to the upgrade guide if existing programs can notice the change.
- Rustorm stays a general-purpose ORM: nothing specific to one application.
- The rules in [AGENTS.md](AGENTS.md) apply to people as well.
