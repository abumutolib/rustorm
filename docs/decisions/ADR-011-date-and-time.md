# ADR-011: `time` by default, `chrono` optional

Status: accepted, 2026-12-29

## Context

Version 0.2 mapped `chrono` types unconditionally. RUSTSEC-2026-0543 marks `chrono` as unmaintained. It has no known vulnerability, but every user of Rustorm would inherit the advisory.

## Decision

Two independent features map the same PostgreSQL types:

| PostgreSQL | `time` (default) | `chrono` |
|---|---|---|
| `TIMESTAMPTZ` | `OffsetDateTime` | `DateTime<Utc>` |
| `TIMESTAMP` | `PrimitiveDateTime` | `NaiveDateTime` |
| `DATE` | `Date` | `NaiveDate` |
| `TIME` | `Time` | `NaiveTime` |

Both can be enabled together, so a program can move one entity at a time. Neither converts between the other's types.

## Alternatives

- Remove `chrono`: rejected, 0.2 programs could not upgrade in steps.
- Keep `chrono` as the default: rejected, new programs would start with an unmaintained dependency.
- `jiff`: the driver supports it, but nobody has asked for a third set of types.

## Consequences

- PostgreSQL stores an instant, not an offset. A value written as `12:00 +05:00` is read back as `07:00 UTC`: equal, but displayed differently.
- PostgreSQL stores microseconds. Finer parts are cut off, towards 2000-01-01.
- `infinity`, and years beyond 9999, are decoding errors, not panics. `TIME '24:00:00'` reads as midnight.
- `time` before 0.3.47 has RUSTSEC-2026-0009, a denial of service in its RFC 2822 parser. The fixed versions need Rust 1.88. Rustorm never enables the `parsing` feature, but a program on Rust 1.85 to 1.87 that parses dates itself is affected and should update Rust.
- `deny.toml` keeps an exception for RUSTSEC-2026-0543 because the check covers all features. `scripts/test-features.sh` fails if `chrono` appears in the recommended configuration.

## Compatibility

The default feature set changed. Programs with `chrono` fields enable the feature and change nothing else.

Removal plan: drop the `chrono` feature together with the exception in 0.4. The owner decides when 0.4 comes.

## Verification

The `time_*` scenarios on both providers, `uuid_and_time.rs`, and the feature script.
