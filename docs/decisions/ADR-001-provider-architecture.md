# ADR-001: One core for the blocking and async providers

Status: accepted, 2026-12-29

## Context

The blocking API must stay, and services on Tokio need a native async one. Two copies of the ORM would drift apart. Wrapping the blocking client in `spawn_blocking` would hide a thread per query and could not cancel one.

## Decision

All logic is `async` code generic over a sealed `Driver` trait. The blocking implementation returns futures that are already complete, so its public methods poll once and return. A macro generates both sets of public methods. Types take the client as a parameter that defaults to the enabled provider.

## Alternatives

- Two implementations: rejected, double maintenance.
- `block_on` around the async client: rejected, needs a runtime inside a blocking library and panics inside another runtime.
- `maybe-async`: rejected, its features are exclusive while Cargo features must be additive.

## Consequences

One place to fix a bug. The generic parameter shows up in some error messages. Polling once panics if a future is ever pending, which would be a programming error in the driver module.

## Compatibility

Existing blocking code compiles unchanged.

## Verification

`tests/scenarios/mod.rs` runs the same assertions on both providers. CI builds each provider alone and both together.
