# rustorm-benchmarking

- `cargo bench -p rustorm --all-features --bench orm` on an otherwise idle machine.
- Compare with the plain driver doing the same work, prepared or not prepared on both sides.
- Publish machine, versions and server settings with the numbers. Never publish estimates.
- Treat differences below 10 % in one run as noise.
- No optimisation may weaken a check, a reset or an error.
