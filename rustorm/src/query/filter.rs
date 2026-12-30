use crate::driver::OwnedParam;
use crate::error::{OrmError, OrmResult};
use crate::sql::{quote_ident, renumber};
use std::fmt;

/// One node of a WHERE tree. Values are always bound as parameters; column
/// names are validated and quoted when the tree is rendered.
pub(crate) enum Cond {
    Compare {
        column: String,
        op: &'static str,
        value: OwnedParam,
    },
    Null {
        column: String,
        negate: bool,
    },
    /// `= ANY($n)` / `<> ALL($n)` with an array parameter, so any list length,
    /// including zero, is one placeholder and valid SQL.
    In {
        column: String,
        negate: bool,
        values: OwnedParam,
    },
    /// Trusted SQL whose `$1..$n` refer to `params`.
    Raw {
        sql: String,
        params: Vec<OwnedParam>,
    },
    Not(Box<Cond>),
    Group {
        any: bool,
        items: Vec<Cond>,
    },
}

impl Cond {
    pub fn render(self, params: &mut Vec<OwnedParam>) -> OrmResult<String> {
        Ok(match self {
            Cond::Compare { column, op, value } => {
                params.push(value);
                format!("{} {op} ${}", quote_ident(&column)?, params.len())
            }
            Cond::Null { column, negate } => {
                let not = if negate { "NOT " } else { "" };
                format!("{} IS {not}NULL", quote_ident(&column)?)
            }
            Cond::In {
                column,
                negate,
                values,
            } => {
                params.push(values);
                let op = if negate { "<> ALL" } else { "= ANY" };
                format!("{} {op}(${})", quote_ident(&column)?, params.len())
            }
            Cond::Raw { sql, params: own } => {
                let (sql, highest) = renumber(&sql, params.len());
                if highest != own.len() {
                    return Err(OrmError::Validation(format!(
                        "raw condition uses ${highest} but {} parameter(s) were given",
                        own.len()
                    )));
                }
                params.extend(own);
                format!("({sql})")
            }
            Cond::Not(inner) => format!("NOT ({})", inner.render(params)?),
            Cond::Group { any, items } => {
                let parts: OrmResult<Vec<_>> =
                    items.into_iter().map(|item| item.render(params)).collect();
                match (parts?.as_slice(), any) {
                    // The identity of each operator, so an empty group is still valid SQL.
                    ([], true) => "FALSE".into(),
                    ([], false) => "TRUE".into(),
                    (parts, any) => {
                        format!("({})", parts.join(if any { " OR " } else { " AND " }))
                    }
                }
            }
        })
    }
}

/// A typed condition built from a [`Column`](crate::query::column::Column).
pub struct Filter(pub(crate) Cond);

impl Filter {
    pub fn and(self, other: Filter) -> Filter {
        Filter(Cond::Group {
            any: false,
            items: vec![self.0, other.0],
        })
    }

    pub fn or(self, other: Filter) -> Filter {
        Filter(Cond::Group {
            any: true,
            items: vec![self.0, other.0],
        })
    }
}

impl std::ops::Not for Filter {
    type Output = Filter;
    fn not(self) -> Filter {
        Filter(Cond::Not(Box::new(self.0)))
    }
}

impl fmt::Debug for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Filter(..)")
    }
}
