# ADR-004: Verified TLS or none

Status: accepted, 2026-12-29

## Context

Version 0.2 ignored `SslMode`. Libpq's `prefer` and `require` modes accept forged certificates.

## Decision

Two modes: disabled, and required with full verification of chain, host name and expiry. TLS uses rustls with the aws-lc-rs provider. A required connection never falls back. The password is private, never formatted, and never quoted in errors. TLS keys that are not understood are errors.

## Alternatives

- `native-tls`: differs per platform, and makes disabling verification easy.
- The `ring` provider: deprecated by rustls.
- An "accept invalid" switch for development: rejected; a private CA takes one line.

## Consequences

`require` is stricter than in libpq. aws-lc-rs needs a C compiler. The password stays in memory as a plain string; it is not wiped.

## Compatibility

Plain text remains the default so that local use keeps working. Production configuration should require TLS.

## Verification

`tls.rs` checks valid, unknown, mismatched, expired and client certificates and a server without TLS, on both providers. `redaction.rs` checks logs and errors.
