# R18: Linux validation

**Passed.** Debian 13 in a container, kernel 6.18 (WSL 2), x86-64, rustc 1.98.1. Run it with `scripts/test-linux.sh`; it needs only Docker. [What each step does](../testing/README.md).

| Check | Result |
|---|---|
| All tests, PostgreSQL 16 | 131 passed, 0 skipped |
| All tests, PostgreSQL 17.11 | 131 passed, 0 skipped; the tests that start their own server used 18.7 |
| All tests, PostgreSQL 18.7 | 131 passed, 0 skipped |
| Doctests and all 14 examples | passed with each of the three |
| System certificate store | refused before, accepted after the test authority was installed in the container; both providers |
| Format, clippy, documentation, 17 feature combinations, packages | passed |
| Rust 1.85.0 | the library compiles with all features |
| Example service over verified TLS | migrates, answers, and ends with exit code 0 after `SIGTERM` |

The servers are found by container name, so name resolution and a non-loopback network are part of every test. The database network has no route out and no published ports.

## What Linux revealed

No defect in the library. Seven tests failed for assumptions that only held on the Windows machine, and were corrected:

- six sent traffic through a proxy on the local machine but kept the server's host name;
- one used an invented password, which a server without password checks had accepted.

An eighth compared the exact wording of a compiler message, which differs between Rust versions. It is now a documentation test that checks only the error code.

## Not covered

- PostgreSQL 14 and 15: the images could not be downloaded here. [extended.yml](../../.github/workflows/extended.yml) includes them.
- ARM, Alpine or other systems with musl, and a kernel outside WSL.
