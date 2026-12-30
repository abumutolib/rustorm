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

## Releasing

1. Set the version in `rustorm/Cargo.toml` (twice: the package and `rustorm-macros`) and in
   `rustorm-macros/Cargo.toml`, and the tag in the README. Run `cargo check` to update `Cargo.lock`.
2. Date the changelog section: `## 0.3.0 (2027-01-15)`.
3. Run `sh scripts/release-notes.sh v0.3.0`. It prints the release notes or says what is missing.
4. Commit, push `master`, and wait until CI is green.
5. `git tag -a v0.3.0 -m "Rustorm 0.3.0" && git push origin v0.3.0`

The tag starts the [Release](.github/workflows/release.yml) workflow: all checks again, the slow ones
too, and then the GitHub Release. If a check fails, no release appears. Never move a published tag;
fix the problem and release the next version. For a trial, use a version such as `0.3.0-rc.1`.
