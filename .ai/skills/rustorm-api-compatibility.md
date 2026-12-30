# rustorm-api-compatibility

- Under 0.x a minor version may break. Still prefer deprecation when the old call can be kept safely.
- A change that compiles but behaves differently is the worst kind: put it first in the upgrade guide.
- `examples/simple_select.rs` and `showcase.rs` represent programs written for 0.2. Keep them running.
- Feature names, the history table and connection string keys are public too.
