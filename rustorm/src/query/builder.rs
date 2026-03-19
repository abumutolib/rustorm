use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Arc;
use postgres::Client;
use postgres::types::ToSql;

use crate::entity::Entity;
use crate::error::OrmResult;
use crate::query::filter::{WhereClause, WhereGroup};
use crate::relation::types::{Related, WithOne};
use crate::interceptor::{self, QueryInterceptor};

/// Sort direction for ORDER BY clauses.
#[derive(Clone)]
pub enum SortOrder {
    Asc,
    Desc,
}

/// A fluent, chainable query builder — inspired by LINQ.
///
/// Obtained via `DbSet::query()` or `DbContext::set::<T>().query()`.
///
/// # Example
/// ```ignore
/// let users = ctx.set::<User>().query()
///     .where_eq("name", "Alice")
///     .where_gt("age", 18)
///     .order_by("name", SortOrder::Asc)
///     .limit(10)
///     .offset(20)
///     .to_list()?;
/// ```
pub struct QueryBuilder<'a, T: Entity> {
    client: &'a mut Client,
    where_groups: Vec<WhereGroup>,
    raw_filters: Vec<String>,
    interceptors: Vec<Arc<dyn QueryInterceptor>>,
    order_clauses: Vec<(String, SortOrder)>,
    limit_val: Option<i64>,
    offset_val: Option<i64>,
    _marker: PhantomData<T>,
}

impl<'a, T: Entity> QueryBuilder<'a, T> {
    pub(crate) fn with_filters(
        client: &'a mut Client,
        raw_filters: Vec<String>,
        interceptors: Vec<Arc<dyn QueryInterceptor>>,
    ) -> Self {
        QueryBuilder {
            client,
            where_groups: Vec::new(),
            raw_filters,
            interceptors,
            order_clauses: Vec::new(),
            limit_val: None,
            offset_val: None,
            _marker: PhantomData,
        }
    }

    // ─── WHERE Filters ───────────────────────────────────────────

    /// WHERE column = value
    pub fn where_eq<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} = {{}}", column),
            value: Box::new(value),
        }));
        self
    }

    /// WHERE column != value
    pub fn where_neq<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} != {{}}", column),
            value: Box::new(value),
        }));
        self
    }

    /// WHERE column > value
    pub fn where_gt<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} > {{}}", column),
            value: Box::new(value),
        }));
        self
    }

    /// WHERE column >= value
    pub fn where_gte<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} >= {{}}", column),
            value: Box::new(value),
        }));
        self
    }

    /// WHERE column < value
    pub fn where_lt<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} < {{}}", column),
            value: Box::new(value),
        }));
        self
    }

    /// WHERE column <= value
    pub fn where_lte<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} <= {{}}", column),
            value: Box::new(value),
        }));
        self
    }

    /// WHERE column LIKE pattern (e.g., "%alice%")
    pub fn where_like(mut self, column: &str, pattern: String) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} LIKE {{}}", column),
            value: Box::new(pattern),
        }));
        self
    }

    /// WHERE column ILIKE pattern (case-insensitive LIKE, PostgreSQL extension)
    pub fn where_ilike(mut self, column: &str, pattern: String) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} ILIKE {{}}", column),
            value: Box::new(pattern),
        }));
        self
    }

    /// WHERE column IS NULL
    pub fn where_null(mut self, column: &str) -> Self {
        // IS NULL doesn't need a parameter, but we need a consistent structure.
        // We use a dummy bool value that won't be collected.
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} IS NULL", column),
            value: Box::new(IsNullMarker),
        }));
        self
    }

    /// WHERE column IS NOT NULL
    pub fn where_not_null(mut self, column: &str) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} IS NOT NULL", column),
            value: Box::new(IsNullMarker),
        }));
        self
    }

    /// WHERE column BETWEEN low AND high
    pub fn where_between<V: ToSql + Sync + Send + Clone + 'static>(
        mut self,
        column: &str,
        low: V,
        high: V,
    ) -> Self {
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} >= {{}}", column),
            value: Box::new(low),
        }));
        self.where_groups.push(WhereGroup::Clause(WhereClause {
            sql: format!("{} <= {{}}", column),
            value: Box::new(high),
        }));
        self
    }

    /// Group conditions with OR logic.
    ///
    /// ```ignore
    /// .or(|q| q.where_eq("status", "active").where_eq("role", "admin"))
    /// ```
    /// Produces: `(status = $1 OR role = $2)`
    pub fn or<F>(mut self, f: F) -> Self
    where
        F: FnOnce(OrBuilder) -> OrBuilder,
    {
        let or_builder = f(OrBuilder::new());
        if !or_builder.clauses.is_empty() {
            self.where_groups.push(WhereGroup::Or(
                or_builder.clauses.into_iter().map(WhereGroup::Clause).collect(),
            ));
        }
        self
    }

    // ─── ORDER BY ────────────────────────────────────────────────

    /// ORDER BY column ASC
    pub fn order_by(mut self, column: &str) -> Self {
        self.order_clauses.push((column.to_string(), SortOrder::Asc));
        self
    }

    /// ORDER BY column DESC
    pub fn order_by_desc(mut self, column: &str) -> Self {
        self.order_clauses.push((column.to_string(), SortOrder::Desc));
        self
    }

    // ─── LIMIT / OFFSET ─────────────────────────────────────────

    /// LIMIT N
    pub fn limit(mut self, n: i64) -> Self {
        self.limit_val = Some(n);
        self
    }

    /// OFFSET N
    pub fn offset(mut self, n: i64) -> Self {
        self.offset_val = Some(n);
        self
    }

    /// Shorthand for LIMIT + OFFSET pagination.
    /// Page numbers are 1-based.
    pub fn paginate(self, page: i64, per_page: i64) -> Self {
        let offset = (page.max(1) - 1) * per_page;
        self.limit(per_page).offset(offset)
    }

    // ─── Terminal Operations ─────────────────────────────────────

    /// Execute the query and return all matching entities.
    pub fn to_list(self) -> OrmResult<Vec<T>> {
        let (sql, param_boxes, interceptors, client) = self.into_select_parts();
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            param_boxes.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect();
        let rows = interceptor::intercepted_query(&interceptors, client, &sql, &param_refs)?;
        Ok(rows.iter().map(T::from_row).collect())
    }

    /// Execute the query and return the first match, or `None`.
    pub fn first(self) -> OrmResult<Option<T>> {
        let builder = self.limit(1);
        let mut results = builder.to_list()?;
        Ok(if results.is_empty() {
            None
        } else {
            Some(results.swap_remove(0))
        })
    }

    /// Execute the query and return exactly one result, or error.
    pub fn single(self) -> OrmResult<T> {
        let results = self.to_list()?;
        match results.len() {
            0 => Err(crate::error::OrmError::NotFound(
                format!("No matching {} found", T::table_name()),
            )),
            1 => Ok(results.into_iter().next().unwrap()),
            n => Err(crate::error::OrmError::Validation(
                format!("Expected 1 result from {}, got {}", T::table_name(), n),
            )),
        }
    }

    /// Check if any matching row exists.
    pub fn any(self) -> OrmResult<bool> {
        let count = self.count()?;
        Ok(count > 0)
    }

    /// Count matching rows.
    pub fn count(self) -> OrmResult<i64> {
        let (sql, param_boxes, interceptors, client) = self.into_aggregate_parts("COUNT(*)");
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            param_boxes.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect();
        let rows = interceptor::intercepted_query(&interceptors, client, &sql, &param_refs)?;
        Ok(rows[0].get(0))
    }

    /// SUM of a column. Returns `None` if no rows match.
    pub fn sum(self, column: &str) -> OrmResult<Option<f64>> {
        let expr = format!("SUM({}::float8)", column);
        let (sql, param_boxes, interceptors, client) = self.into_aggregate_parts(&expr);
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            param_boxes.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect();
        let rows = interceptor::intercepted_query(&interceptors, client, &sql, &param_refs)?;
        Ok(rows[0].get(0))
    }

    /// AVG of a column. Returns `None` if no rows match.
    pub fn avg(self, column: &str) -> OrmResult<Option<f64>> {
        let expr = format!("AVG({}::float8)", column);
        let (sql, param_boxes, interceptors, client) = self.into_aggregate_parts(&expr);
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            param_boxes.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect();
        let rows = interceptor::intercepted_query(&interceptors, client, &sql, &param_refs)?;
        Ok(rows[0].get(0))
    }

    /// MIN of a column. Returns `None` if no rows match.
    pub fn min(self, column: &str) -> OrmResult<Option<f64>> {
        let expr = format!("MIN({}::float8)", column);
        let (sql, param_boxes, interceptors, client) = self.into_aggregate_parts(&expr);
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            param_boxes.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect();
        let rows = interceptor::intercepted_query(&interceptors, client, &sql, &param_refs)?;
        Ok(rows[0].get(0))
    }

    /// MAX of a column. Returns `None` if no rows match.
    pub fn max(self, column: &str) -> OrmResult<Option<f64>> {
        let expr = format!("MAX({}::float8)", column);
        let (sql, param_boxes, interceptors, client) = self.into_aggregate_parts(&expr);
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            param_boxes.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect();
        let rows = interceptor::intercepted_query(&interceptors, client, &sql, &param_refs)?;
        Ok(rows[0].get(0))
    }

    // ─── Include (Eager Loading) Terminals ───────────────────

    /// Execute the filtered query and eager-load a **one-to-many** relationship.
    ///
    /// The `fk_column` is the column on the child table (R) that references
    /// this entity's primary key.
    ///
    /// ```ignore
    /// let users_with_posts = ctx.set::<User>().query()
    ///     .where_like("name", "%Alice%".to_string())
    ///     .include_many::<Post>("user_id")?;
    /// ```
    pub fn include_many<R: Entity>(self, fk_column: &str) -> OrmResult<Vec<Related<T, R>>> {
        let (sql, param_boxes, interceptors, client) = self.into_select_parts();
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            param_boxes.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect();
        let parent_rows = interceptor::intercepted_query(&interceptors, client, &sql, &param_refs)?;
        if parent_rows.is_empty() {
            return Ok(Vec::new());
        }

        let pk_col = T::primary_key();
        let parent_ids: Vec<i32> = parent_rows.iter().map(|r| r.get(pk_col)).collect();

        let child_sql = format!(
            "SELECT {} FROM {} WHERE {} = ANY($1)",
            R::columns().join(", "),
            R::table_name(),
            fk_column
        );
        let child_rows = client.query(&child_sql, &[&parent_ids])?;

        let mut groups: HashMap<i32, Vec<R>> = HashMap::new();
        for row in &child_rows {
            let fk: i32 = row.get(fk_column);
            groups.entry(fk).or_default().push(R::from_row(row));
        }

        Ok(parent_rows
            .iter()
            .map(|row| {
                let pk: i32 = row.get(pk_col);
                Related {
                    entity: T::from_row(row),
                    related: groups.remove(&pk).unwrap_or_default(),
                }
            })
            .collect())
    }

    /// Execute the filtered query and eager-load a **many-to-one** relationship.
    ///
    /// The `fk_column` is the column on **this** entity's table (T) that references
    /// the related entity's primary key.
    ///
    /// ```ignore
    /// let posts_with_author = ctx.set::<Post>().query()
    ///     .where_gt("id", 0)
    ///     .include_one::<User>("user_id")?;
    /// ```
    pub fn include_one<R: Entity>(self, fk_column: &str) -> OrmResult<Vec<WithOne<T, R>>> {
        let (sql, param_boxes, interceptors, client) = self.into_select_parts();
        let param_refs: Vec<&(dyn ToSql + Sync)> =
            param_boxes.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect();
        let parent_rows = interceptor::intercepted_query(&interceptors, client, &sql, &param_refs)?;
        if parent_rows.is_empty() {
            return Ok(Vec::new());
        }

        let fk_values: Vec<Option<i32>> = parent_rows
            .iter()
            .map(|r| r.get(fk_column))
            .collect();

        let unique_fks: Vec<i32> = {
            let mut seen = std::collections::HashSet::new();
            fk_values
                .iter()
                .filter_map(|v| *v)
                .filter(|v| seen.insert(*v))
                .collect()
        };

        if unique_fks.is_empty() {
            return Ok(parent_rows
                .iter()
                .map(|row| WithOne {
                    entity: T::from_row(row),
                    related: None,
                })
                .collect());
        }

        let related_sql = format!(
            "SELECT {} FROM {} WHERE {} = ANY($1)",
            R::columns().join(", "),
            R::table_name(),
            R::primary_key()
        );
        let related_rows = client.query(&related_sql, &[&unique_fks])?;

        let rel_pk = R::primary_key();
        let related_map: HashMap<i32, usize> = related_rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r.get::<_, i32>(rel_pk), i))
            .collect();

        Ok(parent_rows
            .iter()
            .zip(fk_values.iter())
            .map(|(row, fk)| {
                let related = fk.and_then(|fk_val| {
                    related_map
                        .get(&fk_val)
                        .map(|&idx| R::from_row(&related_rows[idx]))
                });
                WithOne {
                    entity: T::from_row(row),
                    related,
                }
            })
            .collect())
    }

    // ─── SQL Generation (private) ────────────────────────────────

    #[allow(dead_code)]
    fn build_where_and_params(where_groups: &[WhereGroup]) -> (String, Vec<&(dyn ToSql + Sync)>) {
        if where_groups.is_empty() {
            return (String::new(), Vec::new());
        }

        let mut offset = 1i32;
        let mut params: Vec<&(dyn ToSql + Sync)> = Vec::new();
        let mut fragments: Vec<String> = Vec::new();

        for group in where_groups {
            // IS NULL/IS NOT NULL clauses don't consume a parameter
            if is_null_clause(group) {
                fragments.push(null_clause_sql(group));
            } else {
                fragments.push(group.to_sql(&mut offset));
                params.extend(group.collect_params());
            }
        }

        let where_sql = format!(" WHERE {}", fragments.join(" AND "));
        (where_sql, params)
    }

    fn build_order_sql(order_clauses: &[(String, SortOrder)]) -> String {
        if order_clauses.is_empty() {
            return String::new();
        }

        let parts: Vec<String> = order_clauses
            .iter()
            .map(|(col, dir)| {
                let d = match dir {
                    SortOrder::Asc => "ASC",
                    SortOrder::Desc => "DESC",
                };
                format!("{} {}", col, d)
            })
            .collect();

        format!(" ORDER BY {}", parts.join(", "))
    }

    fn build_limit_offset_sql(limit_val: Option<i64>, offset_val: Option<i64>) -> String {
        let mut sql = String::new();
        if let Some(limit) = limit_val {
            sql.push_str(&format!(" LIMIT {}", limit));
        }
        if let Some(offset) = offset_val {
            sql.push_str(&format!(" OFFSET {}", offset));
        }
        sql
    }

    /// Consume self, build a SELECT query, and return (sql, owned_params, interceptors, client).
    fn into_select_parts(
        self,
    ) -> (String, Vec<Box<dyn ToSql + Sync + Send>>, Vec<Arc<dyn QueryInterceptor>>, &'a mut Client) {
        let (where_sql, owned_params) = Self::build_where_owned(self.where_groups, &self.raw_filters);
        let order_sql = Self::build_order_sql(&self.order_clauses);
        let limit_offset_sql = Self::build_limit_offset_sql(self.limit_val, self.offset_val);

        let sql = format!(
            "SELECT {} FROM {}{}{}{}",
            T::columns().join(", "),
            T::table_name(),
            where_sql,
            order_sql,
            limit_offset_sql
        );

        (sql, owned_params, self.interceptors, self.client)
    }

    /// Consume self, build an aggregate query, and return (sql, owned_params, interceptors, client).
    fn into_aggregate_parts(
        self,
        aggregate_expr: &str,
    ) -> (String, Vec<Box<dyn ToSql + Sync + Send>>, Vec<Arc<dyn QueryInterceptor>>, &'a mut Client) {
        let (where_sql, owned_params) = Self::build_where_owned(self.where_groups, &self.raw_filters);

        let sql = format!(
            "SELECT {} FROM {}{}",
            aggregate_expr,
            T::table_name(),
            where_sql
        );

        (sql, owned_params, self.interceptors, self.client)
    }

    /// Build WHERE clause from parameterized groups + raw filter strings.
    fn build_where_owned(
        where_groups: Vec<WhereGroup>,
        raw_filters: &[String],
    ) -> (String, Vec<Box<dyn ToSql + Sync + Send>>) {
        if where_groups.is_empty() && raw_filters.is_empty() {
            return (String::new(), Vec::new());
        }

        let mut offset = 1i32;
        let mut fragments: Vec<String> = Vec::new();
        let mut owned_params: Vec<Box<dyn ToSql + Sync + Send>> = Vec::new();

        // First pass: build SQL fragments (need immutable borrow)
        for group in &where_groups {
            if is_null_clause(group) {
                fragments.push(null_clause_sql(group));
            } else {
                fragments.push(group.to_sql(&mut offset));
            }
        }

        // Second pass: extract owned values (consumes the groups)
        for group in where_groups {
            collect_owned_params(group, &mut owned_params);
        }

        // Append raw filters (no parameters)
        for filter in raw_filters {
            fragments.push(filter.clone());
        }

        if fragments.is_empty() {
            return (String::new(), Vec::new());
        }

        let where_sql = format!(" WHERE {}", fragments.join(" AND "));
        (where_sql, owned_params)
    }
}

// ─── OR Builder ──────────────────────────────────────────────────

/// Helper for building OR groups inside `QueryBuilder::or()`.
pub struct OrBuilder {
    pub(crate) clauses: Vec<WhereClause>,
}

impl OrBuilder {
    fn new() -> Self {
        OrBuilder { clauses: Vec::new() }
    }

    pub fn where_eq<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.clauses.push(WhereClause {
            sql: format!("{} = {{}}", column),
            value: Box::new(value),
        });
        self
    }

    pub fn where_neq<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.clauses.push(WhereClause {
            sql: format!("{} != {{}}", column),
            value: Box::new(value),
        });
        self
    }

    pub fn where_gt<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.clauses.push(WhereClause {
            sql: format!("{} > {{}}", column),
            value: Box::new(value),
        });
        self
    }

    pub fn where_gte<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.clauses.push(WhereClause {
            sql: format!("{} >= {{}}", column),
            value: Box::new(value),
        });
        self
    }

    pub fn where_lt<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.clauses.push(WhereClause {
            sql: format!("{} < {{}}", column),
            value: Box::new(value),
        });
        self
    }

    pub fn where_lte<V: ToSql + Sync + Send + 'static>(
        mut self,
        column: &str,
        value: V,
    ) -> Self {
        self.clauses.push(WhereClause {
            sql: format!("{} <= {{}}", column),
            value: Box::new(value),
        });
        self
    }

    pub fn where_like(mut self, column: &str, pattern: String) -> Self {
        self.clauses.push(WhereClause {
            sql: format!("{} LIKE {{}}", column),
            value: Box::new(pattern),
        });
        self
    }
}

// ─── IS NULL Marker ──────────────────────────────────────────────

/// Internal marker type for IS NULL / IS NOT NULL clauses.
/// These clauses don't use a parameter placeholder.
#[derive(Debug)]
struct IsNullMarker;

impl postgres::types::ToSql for IsNullMarker {
    fn to_sql(
        &self,
        _ty: &postgres::types::Type,
        _out: &mut postgres::types::private::BytesMut,
    ) -> Result<postgres::types::IsNull, Box<dyn std::error::Error + Sync + Send>> {
        Ok(postgres::types::IsNull::Yes)
    }

    fn accepts(_ty: &postgres::types::Type) -> bool {
        true
    }

    postgres::types::to_sql_checked!();
}

/// Check if a WhereGroup is an IS NULL/IS NOT NULL clause (no parameter needed).
fn is_null_clause(group: &WhereGroup) -> bool {
    match group {
        WhereGroup::Clause(c) => c.sql.contains("IS NULL") || c.sql.contains("IS NOT NULL"),
        _ => false,
    }
}

/// Get the raw SQL for an IS NULL clause (no placeholder substitution).
fn null_clause_sql(group: &WhereGroup) -> String {
    match group {
        WhereGroup::Clause(c) => c.sql.clone(),
        _ => unreachable!(),
    }
}

/// Recursively consume a WhereGroup and collect owned parameter boxes.
/// Skips IS NULL markers.
fn collect_owned_params(
    group: WhereGroup,
    out: &mut Vec<Box<dyn postgres::types::ToSql + Sync + Send>>,
) {
    match group {
        WhereGroup::Clause(c) => {
            if !c.sql.contains("IS NULL") && !c.sql.contains("IS NOT NULL") {
                out.push(c.value);
            }
        }
        WhereGroup::And(groups) | WhereGroup::Or(groups) => {
            for g in groups {
                collect_owned_params(g, out);
            }
        }
    }
}
