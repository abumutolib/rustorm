# R5 — Query builder

Values are bound, names validated and quoted. Typed columns, `IN`, nested groups, set-based writes, exact aggregates and more data types are new. Decision: [ADR-006](../decisions/ADR-006-sql-and-identifiers.md).

Evidence: scenarios `queries`, `unsafe_or_contradictory_queries_are_rejected`, `identifiers_are_quoted`, `every_type_round_trips`

Closed later: statements are cached, see [R16](R16-STATEMENT-CACHE.md).
