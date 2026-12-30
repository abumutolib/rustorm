# R23: Continuous integration

**Written, never run on GitHub.** The Linux jobs call `scripts/test-linux.sh`, which did run locally in the same container, so mainly the runner itself is untested. The Windows job installs its database differently from the machine used here and is the most likely to need a correction.

| Workflow | Trigger | Jobs |
|---|---|---|
| [ci.yml](../../.github/workflows/ci.yml) | push to `master`, pull request, by hand | Linux: format, clippy, docs, packages; all feature combinations; Rust 1.85; advisories and licenses; all tests, doctests and examples on PostgreSQL 16; TLS with system certificates. Windows: all tests, doctests and examples |
| [extended.yml](../../.github/workflows/extended.yml) | weekly, by hand | ten-minute reliability test; PostgreSQL 14, 15, 17 and 18 |
| [release.yml](../../.github/workflows/release.yml) | tag `v*` | version and changelog check, then both workflows above, then the GitHub Release. Nothing is sent to crates.io |

**It cannot pass while database tests are skipped:** the integration scripts count ignored tests and fail if there is one, or if no test ran.

**Supply chain:** one action, `actions/checkout`, pinned to a commit. `cargo-deny` is verified by checksum. The token can only read, except in the last release job, which creates the release; no secrets are used, and credentials are not kept in the checkout. Pull requests from forks get no additional rights. Base images are pinned by version, not by digest.

## For the owner

1. Push a branch and open a pull request, or use *Actions → CI → Run workflow* after the files are on `master`.
2. Every job must be green. In `integration` and `windows` look for the line `passed N, skipped 0`.
3. Run *Extended* once before the first release. Release tags run it again; the steps are in [CONTRIBUTING](../../CONTRIBUTING.md#releasing).
4. In the branch protection for `master`, require all `linux (...)` jobs and `windows`.
