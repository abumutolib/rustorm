# rustorm-query-builder

- Values become parameters, names go through `quote_ident`, combined conditions get parentheses.
- Raw fragments are renumbered when they are combined. Test a raw fragment behind another filter.
- Reject contradictory combinations with `Validation` instead of ignoring one of them.
- Aggregates must see the same rows as `to_list`, including limit and offset.
- Extend the scenarios `queries` and `unsafe_or_contradictory_queries_are_rejected`.
