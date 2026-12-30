# R20: Benchmarks

**Measured on Windows with durable commits.** Method, results and interpretation: [summary](../benchmarks/0.3.0/README.md), [full table](../benchmarks/0.3.0/windows-durable.md).

| Question | Answer |
|---|---|
| What does Rustorm add to the driver? | 2 to 9 % for the same work without preparation |
| What does the statement cache bring? | 37 to 61 % for short statements |
| What does it cost? | about 6 MiB per connection for 128 large statements |
| What does session isolation cost? | 87 µs per checkout (blocking), 120 µs (async, 56 µs of it visible to the caller) |

No isolation, check or error was weakened for these numbers.

**Not measured:** Linux, a real network, TLS, another machine. Absolute values there will differ.
