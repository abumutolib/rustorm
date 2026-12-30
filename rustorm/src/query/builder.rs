use std::marker::PhantomData;
use tokio_postgres::types::{FromSqlOwned, ToSql};

use super::column::{IntoOrder, Order};
use super::filter::{Cond, Filter};
use crate::driver::{DefaultClient, Driver, OwnedParam};
use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};
use crate::interceptor::{param_refs, Scope};
use crate::relation::include;
use crate::relation::types::{Related, WithOne};
use crate::sql::{delete_head, quote_ident, quoted_columns, where_sql, DeleteMode, Op};

/// Sort direction for ORDER BY clauses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

#[derive(Clone, Copy, PartialEq)]
enum LockWait {
    Block,
    NoWait,
    SkipLocked,
}

/// A fluent, chainable query builder — inspired by LINQ.
///
/// Obtained via `DbSet::query()`. Values are always bound as parameters. Column
/// names are validated and quoted, so a name that is not a plain identifier
/// makes the query fail with [`OrmError::Validation`] instead of reaching the
/// server; use [`where_raw`](Self::where_raw) for expressions.
///
/// Terminal methods (`to_list`, `first`, …) are blocking on a [`DbContext`] and
/// `async` on an `AsyncDbContext`; everything else is identical.
///
/// ```no_run
/// # use rustorm::prelude::*;
/// # #[derive(Entity)] struct User { #[primary_key] id: i32, name: String, age: i32 }
/// # #[cfg(feature = "sync")]
/// # fn run(ctx: &mut DbContext) -> OrmResult<()> {
/// let users = ctx.set::<User>().query()
///     .where_eq("name", "Alice")
///     .filter(User::AGE.gt(18))
///     .order_by(User::NAME.desc())
///     .limit(10)
///     .to_list()?;
/// # Ok(()) }
/// ```
///
/// [`DbContext`]: crate::DbContext
#[must_use = "a query does nothing until a terminal method runs it"]
pub struct QueryBuilder<'a, T: Entity, C: Driver = DefaultClient> {
    client: &'a mut C,
    scope: Scope,
    conds: Vec<Cond>,
    orders: Vec<Order>,
    limit: Option<i64>,
    offset: Option<i64>,
    distinct: bool,
    lock: Option<&'static str>,
    lock_wait: Option<LockWait>,
    _marker: PhantomData<fn() -> T>,
}

macro_rules! compare_methods {
    ($($(#[$doc:meta])* $name:ident => $op:literal),* $(,)?) => {$(
        $(#[$doc])*
        pub fn $name<V: ToSql + Sync + Send + 'static>(self, column: &str, value: V) -> Self {
            self.push(Cond::Compare { column: column.into(), op: $op, value: Box::new(value) })
        }
    )*};
}

/// Conditions available on both `QueryBuilder` and `OrBuilder`.
macro_rules! where_methods {
    () => {
        compare_methods! {
            /// `column = value`. Comparing with `None` never matches; use `where_null`.
            where_eq => "=",
            /// `column <> value`. Rows where the column is NULL do not match.
            where_neq => "<>",
            /// `column > value`
            where_gt => ">",
            /// `column >= value`
            where_gte => ">=",
            /// `column < value`
            where_lt => "<",
            /// `column <= value`
            where_lte => "<=",
        }

        /// `column LIKE pattern`. Escape user input with
        /// [`escape_like`](crate::sql::escape_like).
        pub fn where_like(self, column: &str, pattern: impl Into<String>) -> Self {
            self.push(Cond::Compare {
                column: column.into(),
                op: "LIKE",
                value: Box::new(pattern.into()),
            })
        }

        /// `column ILIKE pattern` (case-insensitive LIKE, PostgreSQL extension)
        pub fn where_ilike(self, column: &str, pattern: impl Into<String>) -> Self {
            self.push(Cond::Compare {
                column: column.into(),
                op: "ILIKE",
                value: Box::new(pattern.into()),
            })
        }

        /// `column IS NULL`
        pub fn where_null(self, column: &str) -> Self {
            self.push(Cond::Null {
                column: column.into(),
                negate: false,
            })
        }

        /// `column IS NOT NULL`
        pub fn where_not_null(self, column: &str) -> Self {
            self.push(Cond::Null {
                column: column.into(),
                negate: true,
            })
        }

        /// `column` equals any of `values`. An empty list matches nothing.
        pub fn where_in<V: ToSql + Sync + Send + 'static>(
            self,
            column: &str,
            values: Vec<V>,
        ) -> Self {
            self.push(Cond::In {
                column: column.into(),
                negate: false,
                values: Box::new(values),
            })
        }

        /// `column` differs from all `values`. An empty list matches everything;
        /// NULL columns never match a non-empty list.
        pub fn where_not_in<V: ToSql + Sync + Send + 'static>(
            self,
            column: &str,
            values: Vec<V>,
        ) -> Self {
            self.push(Cond::In {
                column: column.into(),
                negate: true,
                values: Box::new(values),
            })
        }

        /// `low <= column <= high`
        pub fn where_between<V: ToSql + Sync + Send + Clone + 'static>(
            self,
            column: &str,
            low: V,
            high: V,
        ) -> Self {
            let bound = |op, value: V| Cond::Compare {
                column: column.into(),
                op,
                value: Box::new(value),
            };
            let items = vec![bound(">=", low), bound("<=", high)];
            self.push(Cond::Group { any: false, items })
        }

        /// A typed condition, e.g. `User::ID.eq(7)`.
        pub fn filter(self, filter: Filter) -> Self {
            self.push(filter.0)
        }

        /// A **trusted** SQL condition; `$1..$n` refer to `params`.
        ///
        /// Never build `sql` from user input: pass values through `params`.
        pub fn where_raw(self, sql: &str, params: Vec<OwnedParam>) -> Self {
            self.push(Cond::Raw {
                sql: sql.into(),
                params,
            })
        }

        /// Group conditions with OR logic: `(status = $1 OR role = $2)`.
        pub fn or(self, f: impl FnOnce(OrBuilder) -> OrBuilder) -> Self {
            let items = f(OrBuilder { conds: Vec::new() }).conds;
            if items.is_empty() {
                return self;
            }
            self.push(Cond::Group { any: true, items })
        }

        /// Group conditions with AND logic, for nesting inside [`or`](Self::or).
        pub fn and(self, f: impl FnOnce(OrBuilder) -> OrBuilder) -> Self {
            let items = f(OrBuilder { conds: Vec::new() }).conds;
            if items.is_empty() {
                return self;
            }
            self.push(Cond::Group { any: false, items })
        }
    };
}

/// Collects the conditions of one `or(..)` / `and(..)` group.
pub struct OrBuilder {
    conds: Vec<Cond>,
}

impl OrBuilder {
    fn push(mut self, cond: Cond) -> Self {
        self.conds.push(cond);
        self
    }
    where_methods!();
}

/// Assignments for [`QueryBuilder::update`].
#[derive(Default)]
pub struct SetBuilder {
    values: Vec<(String, OwnedParam)>,
}

impl SetBuilder {
    /// `column = value`
    pub fn set<V: ToSql + Sync + Send + 'static>(mut self, column: &str, value: V) -> Self {
        self.values.push((column.into(), Box::new(value)));
        self
    }
}

impl<'a, T: Entity, C: Driver> QueryBuilder<'a, T, C> {
    pub(crate) fn new(client: &'a mut C, scope: Scope) -> Self {
        QueryBuilder {
            client,
            scope,
            conds: Vec::new(),
            orders: Vec::new(),
            limit: None,
            offset: None,
            distinct: false,
            lock: None,
            lock_wait: None,
            _marker: PhantomData,
        }
    }

    pub(crate) fn push(mut self, cond: Cond) -> Self {
        self.conds.push(cond);
        self
    }

    where_methods!();

    // ─── Shape ───────────────────────────────────────────────────

    /// Append an ORDER BY term: a column name (ascending), `User::NAME` or `User::NAME.desc()`.
    pub fn order_by(mut self, order: impl IntoOrder) -> Self {
        self.orders.push(order.into_order());
        self
    }

    /// Append `ORDER BY column DESC`.
    pub fn order_by_desc(self, column: &str) -> Self {
        self.order_by(Order {
            column: column.into(),
            descending: true,
        })
    }

    /// Return at most `n` rows.
    pub fn limit(mut self, n: i64) -> Self {
        self.limit = Some(n);
        self
    }

    /// Skip `n` rows.
    pub fn offset(mut self, n: i64) -> Self {
        self.offset = Some(n);
        self
    }

    /// LIMIT + OFFSET pagination; pages are 1-based.
    ///
    /// Cost grows with the page number. For deep paging use a keyset instead:
    /// `where_gt("id", last_id).order_by("id").limit(n)`, or for composite keys
    /// `where_raw("(created_at, id) > ($1, $2)", ..)`.
    pub fn paginate(self, page: i64, per_page: i64) -> Self {
        let offset = (page.max(1) - 1).saturating_mul(per_page);
        self.limit(per_page).offset(offset)
    }

    /// Remove duplicate rows.
    pub fn distinct(mut self) -> Self {
        self.distinct = true;
        self
    }

    // ─── Row locks ───────────────────────────────────────────────

    /// `FOR UPDATE`. Like all row locks it is held until the transaction ends,
    /// so outside an explicit transaction it is released immediately.
    pub fn for_update(self) -> Self {
        self.lock("FOR UPDATE")
    }

    /// `FOR NO KEY UPDATE`: like `for_update` but does not block foreign-key checks.
    pub fn for_no_key_update(self) -> Self {
        self.lock("FOR NO KEY UPDATE")
    }

    /// `FOR SHARE`
    pub fn for_share(self) -> Self {
        self.lock("FOR SHARE")
    }

    /// `FOR KEY SHARE`
    pub fn for_key_share(self) -> Self {
        self.lock("FOR KEY SHARE")
    }

    /// Fail with `ErrorKind::LockNotAvailable` instead of waiting for a locked row.
    pub fn nowait(self) -> Self {
        self.wait(LockWait::NoWait)
    }

    /// Leave out rows that are locked by others.
    pub fn skip_locked(self) -> Self {
        self.wait(LockWait::SkipLocked)
    }

    fn lock(mut self, clause: &'static str) -> Self {
        self.lock = Some(clause);
        self
    }

    fn wait(mut self, wait: LockWait) -> Self {
        // `Block` is never set by callers; it marks two contradictory requests.
        self.lock_wait = Some(match self.lock_wait {
            Some(previous) if previous != wait => LockWait::Block,
            _ => wait,
        });
        self
    }

    fn lock_sql(&self) -> OrmResult<String> {
        let invalid = |m: &str| Err(OrmError::Validation(m.into()));
        let Some(lock) = self.lock else {
            return match self.lock_wait {
                Some(_) => invalid("nowait()/skip_locked() need a row lock such as for_update()"),
                None => Ok(String::new()),
            };
        };
        if self.distinct {
            return invalid("row locks cannot be combined with distinct()");
        }
        Ok(match self.lock_wait {
            None => format!(" {lock}"),
            Some(LockWait::NoWait) => format!(" {lock} NOWAIT"),
            Some(LockWait::SkipLocked) => format!(" {lock} SKIP LOCKED"),
            Some(LockWait::Block) => {
                return invalid("nowait() and skip_locked() exclude each other")
            }
        })
    }

    // ─── SQL generation ──────────────────────────────────────────

    fn take_where(&mut self, params: &mut Vec<OwnedParam>) -> OrmResult<String> {
        let mut parts = Vec::new();
        for cond in std::mem::take(&mut self.conds) {
            parts.push(cond.render(params)?);
        }
        parts.extend(self.scope.read_filters::<T>()?);
        Ok(where_sql(&parts))
    }

    fn tail_sql(&self) -> OrmResult<String> {
        let mut sql = String::new();
        for (i, order) in self.orders.iter().enumerate() {
            sql.push_str(if i == 0 { " ORDER BY " } else { ", " });
            sql.push_str(&quote_ident(&order.column)?);
            sql.push_str(if order.descending { " DESC" } else { " ASC" });
        }
        for (keyword, value) in [("LIMIT", self.limit), ("OFFSET", self.offset)] {
            if let Some(n) = value {
                if n < 0 {
                    return Err(OrmError::Validation(format!(
                        "{keyword} must not be negative"
                    )));
                }
                sql.push_str(&format!(" {keyword} {n}"));
            }
        }
        Ok(sql)
    }

    fn select_sql(&mut self, columns: &str) -> OrmResult<(String, Vec<OwnedParam>)> {
        let mut params = Vec::new();
        let filter = self.take_where(&mut params)?;
        let sql = format!(
            "SELECT {}{columns} FROM {}{filter}{}{}",
            if self.distinct { "DISTINCT " } else { "" },
            quote_ident(T::table_name())?,
            self.tail_sql()?,
            self.lock_sql()?,
        );
        Ok((sql, params))
    }

    async fn run_select(mut self, columns: &str) -> OrmResult<(Vec<tokio_postgres::Row>, Self)> {
        let (sql, params) = self.select_sql(columns)?;
        let rows = self
            .scope
            .query(
                self.client,
                "SELECT",
                Some(T::table_name()),
                &sql,
                &param_refs(&params),
            )
            .await?;
        Ok((rows, self))
    }

    pub(crate) async fn do_to_list(self) -> OrmResult<Vec<T>> {
        let columns = quoted_columns(T::columns())?;
        let (rows, _) = self.run_select(&columns).await?;
        rows.iter().map(T::try_from_row).collect()
    }

    async fn do_first(self) -> OrmResult<Option<T>> {
        let limit = self.limit.map_or(1, |n| n.min(1));
        Ok(self.limit(limit).do_to_list().await?.pop())
    }

    async fn do_single_or_default(self) -> OrmResult<Option<T>> {
        // Two rows are enough to prove the result is not unique.
        let limit = self.limit.map_or(2, |n| n.min(2));
        let mut rows = self.limit(limit).do_to_list().await?;
        match rows.len() {
            0 | 1 => Ok(rows.pop()),
            _ => Err(OrmError::Validation(format!(
                "Expected at most 1 result from {}, got more",
                T::table_name()
            ))),
        }
    }

    async fn do_single(self) -> OrmResult<T> {
        self.do_single_or_default()
            .await?
            .ok_or_else(|| OrmError::NotFound(format!("No matching {} found", T::table_name())))
    }

    /// Evaluate one scalar over the matching rows; `None` when suppressed.
    async fn scalar<V: FromSqlOwned>(mut self, expression: &str) -> OrmResult<Option<V>> {
        if self.lock.is_some() || self.lock_wait.is_some() {
            return Err(OrmError::Validation(
                "row locks cannot be combined with aggregates".into(),
            ));
        }
        let sliced = self.distinct || self.limit.is_some() || self.offset.is_some();
        let mut params = Vec::new();
        let source = if sliced {
            // Aggregate exactly the rows `to_list` would return.
            let (inner, inner_params) = self.select_sql(&quoted_columns(T::columns())?)?;
            params = inner_params;
            format!("({inner}) AS q")
        } else {
            let filter = self.take_where(&mut params)?;
            format!("{}{filter}", quote_ident(T::table_name())?)
        };
        let sql = format!("SELECT {expression} FROM {source}");
        let rows = self
            .scope
            .query(
                self.client,
                "SELECT",
                Some(T::table_name()),
                &sql,
                &param_refs(&params),
            )
            .await?;
        match rows.first() {
            Some(row) => Ok(Some(row.try_get(0)?)),
            None => Ok(None),
        }
    }

    pub(crate) async fn do_count(self) -> OrmResult<i64> {
        Ok(self.scalar("COUNT(*)").await?.unwrap_or(0))
    }

    async fn do_any(self) -> OrmResult<bool> {
        let limit = self.limit.map_or(1, |n| n.min(1));
        Ok(self.limit(limit).do_count().await? > 0)
    }

    async fn aggregate(self, function: &str, column: &str) -> OrmResult<Option<f64>> {
        let expression = format!("{function}({}::float8)", quote_ident(column)?);
        Ok(self.scalar::<Option<f64>>(&expression).await?.flatten())
    }

    async fn do_sum_as<V: FromSqlOwned>(self, column: &str) -> OrmResult<Option<V>> {
        let expression = format!("SUM({})", quote_ident(column)?);
        Ok(self.scalar::<Option<V>>(&expression).await?.flatten())
    }

    async fn do_pluck<V: FromSqlOwned>(self, column: &str) -> OrmResult<Vec<V>> {
        let (rows, _) = self.run_select(&quote_ident(column)?).await?;
        rows.iter().map(|row| Ok(row.try_get(0)?)).collect()
    }

    // ─── Bulk writes ─────────────────────────────────────────────

    /// The WHERE clause of a bulk write, which must be an explicit choice.
    fn write_where(&mut self, params: &mut Vec<OwnedParam>) -> OrmResult<String> {
        if self.conds.is_empty() {
            return Err(OrmError::Validation(
                "bulk update/delete needs a condition; use where_raw(\"TRUE\", vec![]) to affect \
                 every row"
                    .into(),
            ));
        }
        let shaped = !self.orders.is_empty()
            || self.limit.is_some()
            || self.offset.is_some()
            || self.distinct
            || self.lock.is_some()
            || self.lock_wait.is_some();
        if shaped {
            return Err(OrmError::Validation(
                "bulk update/delete supports conditions only".into(),
            ));
        }
        self.take_where(params)
    }

    async fn do_update(mut self, f: impl FnOnce(SetBuilder) -> SetBuilder) -> OrmResult<u64> {
        let mut params = Vec::new();
        let mut set = Vec::new();
        for (column, value) in f(SetBuilder::default()).values {
            params.push(value);
            set.push(format!("{} = ${}", quote_ident(&column)?, params.len()));
        }
        if set.is_empty() {
            return Err(OrmError::Validation("update() sets no columns".into()));
        }
        if let Some(version) = T::row_version_column() {
            let version = quote_ident(version)?;
            set.push(format!("{version} = {version} + 1"));
        }
        let filter = self.write_where(&mut params)?;
        let table = quote_ident(T::table_name())?;
        let op = Op {
            table: T::table_name(),
            operation: "UPDATE",
            sql: format!("UPDATE {table} SET {}{filter}", set.join(", ")),
            params,
            versioned: false,
        };
        self.scope.run(self.client, &op).await
    }

    async fn do_delete(mut self) -> OrmResult<u64> {
        let mut params = Vec::new();
        let filter = self.write_where(&mut params)?;
        let (operation, head) = delete_head::<T>(DeleteMode::Respect)?;
        let op = Op {
            table: T::table_name(),
            operation,
            sql: head + &filter,
            params,
            versioned: false,
        };
        self.scope.run(self.client, &op).await
    }

    // ─── Eager loading ───────────────────────────────────────────

    /// Parents plus the text form of `key`, which groups any key type uniformly.
    async fn parents(
        self,
        key: &str,
    ) -> OrmResult<(Vec<T>, Vec<Option<String>>, &'a mut C, Scope)> {
        if self.distinct {
            return Err(OrmError::Validation(
                "eager loading cannot be combined with distinct()".into(),
            ));
        }
        let columns = include::keyed_columns::<T>(key)?;
        let (rows, this) = self.run_select(&columns).await?;
        let (parents, keys) = include::split_rows(&rows)?;
        Ok((parents, keys, this.client, this.scope))
    }

    pub(crate) async fn do_include_many<R: Entity>(
        self,
        fk: &str,
    ) -> OrmResult<Vec<Related<T, R>>> {
        let (parents, keys, client, scope) = self.parents(T::primary_key()).await?;
        include::attach_many(client, &scope, parents, keys, fk).await
    }

    pub(crate) async fn do_include_one<R: Entity>(self, fk: &str) -> OrmResult<Vec<WithOne<T, R>>> {
        let (parents, keys, client, scope) = self.parents(fk).await?;
        include::attach_one(client, &scope, parents, keys, fk).await
    }
}

macro_rules! query_api {
    ($client:ty, [$($async:tt)?], $wait:ident) => {
        impl<'a, T: Entity> QueryBuilder<'a, T, $client> {
            /// Return all matching entities.
            pub $($async)? fn to_list(self) -> OrmResult<Vec<T>> {
                crate::driver::$wait!(self.do_to_list())
            }

            /// Return the first match in the requested order, or `None`.
            /// Further matches are ignored; use `single` when there must be only one.
            pub $($async)? fn first(self) -> OrmResult<Option<T>> {
                crate::driver::$wait!(self.do_first())
            }

            /// The LINQ name for [`first`](Self::first).
            pub $($async)? fn first_or_default(self) -> OrmResult<Option<T>> {
                crate::driver::$wait!(self.do_first())
            }

            /// Return the only match. No match is `NotFound`, several are `Validation`.
            pub $($async)? fn single(self) -> OrmResult<T> {
                crate::driver::$wait!(self.do_single())
            }

            /// Return the only match or `None`; several matches are a `Validation` error.
            pub $($async)? fn single_or_default(self) -> OrmResult<Option<T>> {
                crate::driver::$wait!(self.do_single_or_default())
            }

            /// Whether any row matches.
            pub $($async)? fn any(self) -> OrmResult<bool> {
                crate::driver::$wait!(self.do_any())
            }

            /// Count matching rows, honouring `limit`, `offset` and `distinct`.
            pub $($async)? fn count(self) -> OrmResult<i64> {
                crate::driver::$wait!(self.do_count())
            }

            /// SUM as `f64`; `None` if no rows match. Use [`sum_as`](Self::sum_as) for exact values.
            pub $($async)? fn sum(self, column: &str) -> OrmResult<Option<f64>> {
                crate::driver::$wait!(self.aggregate("SUM", column))
            }

            /// SUM in PostgreSQL's own result type: `i64` for INTEGER columns,
            /// `Decimal` (feature `decimal`) for BIGINT and NUMERIC.
            pub $($async)? fn sum_as<V: FromSqlOwned>(self, column: &str) -> OrmResult<Option<V>> {
                crate::driver::$wait!(self.do_sum_as(column))
            }

            /// AVG as `f64`; `None` if no rows match.
            pub $($async)? fn avg(self, column: &str) -> OrmResult<Option<f64>> {
                crate::driver::$wait!(self.aggregate("AVG", column))
            }

            /// MIN as `f64`; `None` if no rows match.
            pub $($async)? fn min(self, column: &str) -> OrmResult<Option<f64>> {
                crate::driver::$wait!(self.aggregate("MIN", column))
            }

            /// MAX as `f64`; `None` if no rows match.
            pub $($async)? fn max(self, column: &str) -> OrmResult<Option<f64>> {
                crate::driver::$wait!(self.aggregate("MAX", column))
            }

            /// Fetch a single column of the matching rows.
            pub $($async)? fn pluck<V: FromSqlOwned>(self, column: &str) -> OrmResult<Vec<V>> {
                crate::driver::$wait!(self.do_pluck(column))
            }

            /// Update every matching row and return how many changed.
            ///
            /// With conditions on the current state this is a compare-and-swap:
            /// exactly one of several concurrent callers sees `1`. A
            /// `#[row_version]` column is incremented. At least one condition is required.
            pub $($async)? fn update(
                self,
                f: impl FnOnce(SetBuilder) -> SetBuilder,
            ) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_update(f))
            }

            /// Delete every matching row (soft-delete entities are marked instead).
            /// At least one condition is required.
            pub $($async)? fn delete(self) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_delete())
            }

            /// Load matching entities with their children (one extra query in total).
            /// `fk_column` is the column of `R` that references `T`'s primary key.
            pub $($async)? fn include_many<R: Entity>(
                self,
                fk_column: &str,
            ) -> OrmResult<Vec<Related<T, R>>> {
                crate::driver::$wait!(self.do_include_many(fk_column))
            }

            /// Load matching entities with the entity they reference (one extra query in total).
            /// `fk_column` is the column of `T` that references `R`'s primary key.
            pub $($async)? fn include_one<R: Entity>(
                self,
                fk_column: &str,
            ) -> OrmResult<Vec<WithOne<T, R>>> {
                crate::driver::$wait!(self.do_include_one(fk_column))
            }
        }
    };
}
crate::driver::for_each_provider!(query_api);
