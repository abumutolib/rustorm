/// Represents a single WHERE condition with a parameterized value.
///
/// All conditions use `$N` placeholders for safety — no raw value interpolation.
pub(crate) struct WhereClause {
    pub sql: String,
    pub value: Box<dyn postgres::types::ToSql + Sync + Send>,
}

/// Logical grouping of WHERE clauses.
#[allow(dead_code)]
pub(crate) enum WhereGroup {
    /// A single condition
    Clause(WhereClause),
    /// AND group of conditions
    And(Vec<WhereGroup>),
    /// OR group of conditions
    Or(Vec<WhereGroup>),
}

impl WhereGroup {
    /// Render to SQL with parameterized placeholders starting at `$offset`.
    /// Returns the SQL fragment and advances `offset`.
    pub fn to_sql(&self, offset: &mut i32) -> String {
        match self {
            WhereGroup::Clause(c) => {
                let sql = c.sql.replace("{}", &format!("${}", offset));
                *offset += 1;
                sql
            }
            WhereGroup::And(groups) => {
                let parts: Vec<String> = groups.iter().map(|g| g.to_sql(offset)).collect();
                if parts.len() == 1 {
                    parts[0].clone()
                } else {
                    format!("({})", parts.join(" AND "))
                }
            }
            WhereGroup::Or(groups) => {
                let parts: Vec<String> = groups.iter().map(|g| g.to_sql(offset)).collect();
                if parts.len() == 1 {
                    parts[0].clone()
                } else {
                    format!("({})", parts.join(" OR "))
                }
            }
        }
    }

    /// Collect all parameter values in order (depth-first).
    #[allow(dead_code)]
    pub fn collect_params(&self) -> Vec<&(dyn postgres::types::ToSql + Sync)> {
        match self {
            WhereGroup::Clause(c) => vec![&*c.value],
            WhereGroup::And(groups) | WhereGroup::Or(groups) => {
                groups.iter().flat_map(|g| g.collect_params()).collect()
            }
        }
    }
}
