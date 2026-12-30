# R22: Release review

`cargo package` builds both crates from their archives, on Windows and on Linux. **Nothing was published.**

## Needs the owner

| Finding | Why it matters |
|---|---|
| **The names are taken on crates.io.** `rustorm` (last version 0.20.0) belongs to another project, `ivanceras/rustorm`; `rustorm-macros` (0.1.2) also exists, without a stated repository | Publishing under these names is impossible without the owners' consent. `cargo add rustorm` installs somebody else's code. Use Git with a fixed `rev`, a private registry, or new names |
| **There is no LICENSE file**, only `license = "MIT"` | The MIT license requires its text and a copyright line. Only the copyright holder can state the name |
| **A database password is in the Git history** (`rustorm/src/main.rs` and earlier versions) | Treat it as public and change it. The history was not rewritten |

## Checked

| Item | Result |
|---|---|
| Authors | the placeholder "Your Name" was removed; the field is optional |
| Description, repository, README, keywords, categories, docs.rs | set |
| Versions | both crates 0.3.0; the macro crate is required as `0.3.0` and must be published first |
| Minimum Rust version | 1.85, compiled with 1.85.0 |
| Package contents | sources, tests, examples and benchmark; no certificates, keys, logs or build output |
| Credentials in the working tree | none; test servers use placeholder passwords |
| Private keys and access tokens in the history | none found by pattern |
| Licenses, advisories, sources (`cargo deny`) | pass, with one reasoned exception for the optional `chrono` |
| Unknown registries or Git dependencies | none |

After publishing under another name, the derive macro needs no change: `#[rustorm(crate = "path")]` and a renamed dependency (`rustorm = { package = "..." }`) both work.
