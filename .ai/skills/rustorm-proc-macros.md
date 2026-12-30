# rustorm-proc-macros

- Return `syn::Error` with the span of the offending field or attribute. Never panic.
- Generated code uses absolute paths through `__private` and respects `#[rustorm(crate = ..)]`.
- Each new error gets a `tests/ui/fail_*.rs`. Refresh with `TRYBUILD=overwrite`, then read the text
  as a user would.
