# R15: Date and time

**Implemented and tested.** `time` is on by default, `chrono` is an optional feature for existing code. Decision, type table and consequences: [ADR-011](../decisions/ADR-011-date-and-time.md).

| Question | Answer |
|---|---|
| Does the recommended configuration contain `chrono`? | No. `scripts/test-features.sh` checks the dependency tree for all targets and fails otherwise |
| Can both be used together? | Yes, and each works alone with either provider |
| What does an existing program change? | It adds `features = ["chrono"]`. Moving to `time` needs no database change |
| Is a time zone converted silently? | No. The instant is kept; the original offset cannot be stored by `TIMESTAMPTZ` and is documented as lost |
| Why is there still an exception in `deny.toml`? | The check covers all features, including the optional one. Removal is planned with the feature in 0.4 |

**Tested on both providers:** round trips with and without an offset, nullable values and arrays, filters and ordering, microsecond limits, dates before 1970 and 2000, `infinity`, years beyond 9999, and the generated column types. Tests: `time_*` in `scenarios/mod.rs`, `uuid_and_time.rs`.

**Limitation:** on Rust 1.85 to 1.87 Cargo selects a version of `time` with RUSTSEC-2026-0009, a denial of service in RFC 2822 parsing. Rustorm does not enable parsing. Programs that do should use Rust 1.88 or newer.
