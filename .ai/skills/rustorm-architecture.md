# rustorm-architecture

Read docs/architecture/README.md first.

- Only `driver.rs`, `pool/` and `config.rs` may know which provider is in use.
- Every statement goes through `interceptor.rs`; every identifier through `sql.rs`.
- Prefer extending an existing type to adding a layer. A new trait needs two real implementations.
- A changed decision needs a new or superseding ADR.
