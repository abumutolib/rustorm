# Conventions

- Rust 1.85, edition 2021, rustfmt defaults, no clippy warnings in any feature combination.
- No `unsafe`, no global mutable state, no `unwrap` on anything a user or server controls.
- Public API returns `OrmResult`. New failure modes get an `ErrorKind`.
- Public enums and event structs are `#[non_exhaustive]`.
- Features are additive. Provider code sits behind `sync` or `async`; everything else must
  compile with either alone.
- Comments explain why. Document limits where the reader meets them.
- Public documentation is in English; examples in it must compile.
