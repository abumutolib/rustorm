use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};
use crate::interceptor::{self, QueryInterceptor};
use crate::query::builder::QueryBuilder;
use crate::relation::include::{IncludeMany, IncludeOne};
use postgres::Client;
use std::marker::PhantomData;
use std::sync::Arc;

/// A typed set representing a database table — the primary entry point for CRUD operations.
///
/// Inspired by Entity Framework's `DbSet<T>`, this provides:
/// - `add()` — INSERT a new entity
/// - `find()` — SELECT by primary key
/// - `all()` — SELECT all rows
/// - `update()` — UPDATE by primary key (with optimistic concurrency support)
/// - `remove()` — DELETE by primary key (or soft-delete if enabled)
/// - `count()` — COUNT rows
/// - `restore()` — undo soft-delete
/// - `force_remove()` — hard delete even on soft-delete entities
/// - `with_deleted()` — query including soft-deleted rows
///
/// Obtained via `DbContext::set::<T>()`.
pub struct DbSet<'a, T: Entity> {
    client: &'a mut Client,
    filters: Vec<String>,
    interceptors: Vec<Arc<dyn QueryInterceptor>>,
    _marker: PhantomData<T>,
}

impl<'a, T: Entity> DbSet<'a, T> {
    pub(crate) fn new(
        client: &'a mut Client,
        filters: Vec<String>,
        interceptors: Vec<Arc<dyn QueryInterceptor>>,
    ) -> Self {
        DbSet {
            client,
            filters,
            interceptors,
            _marker: PhantomData,
        }
    }

    /// Build a WHERE clause from global filters.
    fn filter_sql(&self) -> String {
        if self.filters.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", self.filters.join(" AND "))
        }
    }

    /// Build a WHERE clause combining pk = $1 with global filters.
    fn pk_filter_sql(&self) -> String {
        let mut conditions = vec![format!("{} = $1", T::primary_key())];
        conditions.extend(self.filters.iter().cloned());
        format!(" WHERE {}", conditions.join(" AND "))
    }

    /// Insert a new entity into the table.
    /// Returns the number of affected rows (1 on success).
    pub fn add(&mut self, entity: &T) -> OrmResult<u64> {
        let columns = T::insert_columns();
        let placeholders: Vec<String> = (1..=columns.len()).map(|i| format!("${}", i)).collect();

        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            T::table_name(),
            columns.join(", "),
            placeholders.join(", ")
        );

        let params = entity.insert_params();
        let param_refs: Vec<&(dyn postgres::types::ToSql + Sync)> = params.into_iter().collect();
        interceptor::intercepted_execute(&self.interceptors, self.client, &sql, &param_refs)
    }

    /// Find an entity by its primary key.
    /// Returns `None` if no row matches.
    /// Respects soft-delete filters — soft-deleted rows are excluded.
    pub fn find<K>(&mut self, id: K) -> OrmResult<Option<T>>
    where
        K: postgres::types::ToSql + Sync,
    {
        let sql = format!(
            "SELECT {} FROM {}{}",
            T::columns().join(", "),
            T::table_name(),
            self.pk_filter_sql()
        );

        let rows = interceptor::intercepted_query(&self.interceptors, self.client, &sql, &[&id])?;
        Ok(rows.first().map(T::from_row))
    }

    /// Retrieve all entities from the table.
    /// Respects soft-delete filters — soft-deleted rows are excluded.
    pub fn all(&mut self) -> OrmResult<Vec<T>> {
        let sql = format!(
            "SELECT {} FROM {}{}",
            T::columns().join(", "),
            T::table_name(),
            self.filter_sql()
        );

        let rows = interceptor::intercepted_query(&self.interceptors, self.client, &sql, &[])?;
        Ok(rows.iter().map(T::from_row).collect())
    }

    /// Delete an entity by its primary key.
    ///
    /// If the entity has `#[soft_delete]`, performs an `UPDATE SET is_deleted = true`
    /// instead of a hard `DELETE`. Use `force_remove()` for a real DELETE.
    pub fn remove<K>(&mut self, id: K) -> OrmResult<u64>
    where
        K: postgres::types::ToSql + Sync,
    {
        if let Some(col) = T::soft_delete_column() {
            let sql = format!(
                "UPDATE {} SET {} = true WHERE {} = $1",
                T::table_name(),
                col,
                T::primary_key()
            );
            interceptor::intercepted_execute(&self.interceptors, self.client, &sql, &[&id])
        } else {
            let sql = format!(
                "DELETE FROM {} WHERE {} = $1",
                T::table_name(),
                T::primary_key()
            );
            interceptor::intercepted_execute(&self.interceptors, self.client, &sql, &[&id])
        }
    }

    /// Hard-delete an entity regardless of soft-delete settings.
    pub fn force_remove<K>(&mut self, id: K) -> OrmResult<u64>
    where
        K: postgres::types::ToSql + Sync,
    {
        let sql = format!(
            "DELETE FROM {} WHERE {} = $1",
            T::table_name(),
            T::primary_key()
        );
        interceptor::intercepted_execute(&self.interceptors, self.client, &sql, &[&id])
    }

    /// Restore a soft-deleted entity by setting the soft-delete column to false.
    ///
    /// Returns an error if the entity type does not use soft delete.
    pub fn restore<K>(&mut self, id: K) -> OrmResult<u64>
    where
        K: postgres::types::ToSql + Sync,
    {
        if let Some(col) = T::soft_delete_column() {
            let sql = format!(
                "UPDATE {} SET {} = false WHERE {} = $1",
                T::table_name(),
                col,
                T::primary_key()
            );
            interceptor::intercepted_execute(&self.interceptors, self.client, &sql, &[&id])
        } else {
            Err(OrmError::Validation(
                "restore() is only available for soft-delete entities".into(),
            ))
        }
    }

    /// Update an entity using its primary key to identify the row.
    ///
    /// If the entity has `#[row_version]`, uses optimistic concurrency:
    /// the UPDATE includes `WHERE version = <current>` and auto-increments
    /// the version column. Returns `ConcurrencyError` if the row was
    /// modified by another process.
    pub fn update(&mut self, entity: &T) -> OrmResult<u64> {
        let columns = T::insert_columns();
        let rv_col = T::row_version_column();

        let mut set_clauses: Vec<String> = Vec::new();
        let mut param_list: Vec<&(dyn postgres::types::ToSql + Sync)> = Vec::new();
        let all_params = entity.insert_params();
        let mut param_idx = 1usize;

        for (i, col) in columns.iter().enumerate() {
            if rv_col == Some(*col) {
                continue; // handled separately
            }
            set_clauses.push(format!("{} = ${}", col, param_idx));
            param_list.push(all_params[i]);
            param_idx += 1;
        }

        // Auto-increment row version in SQL
        if let Some(rv) = rv_col {
            set_clauses.push(format!("{} = {} + 1", rv, rv));
        }

        // WHERE pk = $N
        let mut where_parts = vec![format!("{} = ${}", T::primary_key(), param_idx)];
        param_list.push(entity.primary_key_value());
        param_idx += 1;

        // AND row_version = $N (optimistic concurrency check)
        let rv_box = entity.row_version_value();
        if let Some(ref rv_val) = rv_box {
            where_parts.push(format!("{} = ${}", rv_col.unwrap(), param_idx));
            param_list.push(&**rv_val);
        }

        let sql = format!(
            "UPDATE {} SET {} WHERE {}",
            T::table_name(),
            set_clauses.join(", "),
            where_parts.join(" AND ")
        );

        let rows =
            interceptor::intercepted_execute(&self.interceptors, self.client, &sql, &param_list)?;

        if rv_col.is_some() && rows == 0 {
            return Err(OrmError::Concurrency(format!(
                "Concurrency conflict on {}: row was modified by another process",
                T::table_name()
            )));
        }

        Ok(rows)
    }

    /// Start building a filtered query — returns a chainable `QueryBuilder`.
    ///
    /// Global filters and soft-delete filters are automatically applied.
    ///
    /// ```ignore
    /// ctx.set::<User>().query()
    ///     .where_eq("name", "Alice")
    ///     .where_gt("age", 18)
    ///     .order_by("name")
    ///     .limit(10)
    ///     .to_list()?;
    /// ```
    pub fn query(&mut self) -> QueryBuilder<'_, T> {
        QueryBuilder::with_filters(self.client, self.filters.clone(), self.interceptors.clone())
    }

    /// Get a `QueryBuilder` that includes soft-deleted rows.
    ///
    /// Removes the automatic soft-delete filter while keeping other global filters.
    pub fn with_deleted(&mut self) -> QueryBuilder<'_, T> {
        let sd_filter = T::soft_delete_column().map(|c| format!("{} = false", c));
        let filters: Vec<String> = self
            .filters
            .iter()
            .filter(|f| sd_filter.as_ref() != Some(f))
            .cloned()
            .collect();
        QueryBuilder::with_filters(self.client, filters, self.interceptors.clone())
    }

    // ─── Relationship Includes ────────────────────────────────

    /// Eager-load a **one-to-many** relationship.
    pub fn include_many<R: Entity>(&mut self, fk_column: &str) -> IncludeMany<'_, T, R> {
        IncludeMany::new(self.client, fk_column)
    }

    /// Eager-load a **many-to-one** (or one-to-one) relationship.
    pub fn include_one<R: Entity>(&mut self, fk_column: &str) -> IncludeOne<'_, T, R> {
        IncludeOne::new(self.client, fk_column)
    }

    /// Insert multiple entities in a single transaction.
    /// Returns the total number of inserted rows.
    pub fn add_range(&mut self, entities: &[T]) -> OrmResult<u64> {
        if entities.is_empty() {
            return Ok(0);
        }

        let columns = T::insert_columns();
        let placeholders: Vec<String> = (1..=columns.len()).map(|i| format!("${}", i)).collect();

        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            T::table_name(),
            columns.join(", "),
            placeholders.join(", ")
        );

        let mut total = 0u64;
        let mut tx = self.client.transaction()?;
        for entity in entities {
            let params = entity.insert_params();
            let param_refs: Vec<&(dyn postgres::types::ToSql + Sync)> =
                params.into_iter().collect();
            total += tx.execute(&sql, &param_refs)?;
        }
        tx.commit()?;
        Ok(total)
    }

    /// Delete multiple entities by their primary keys.
    /// Respects soft-delete — uses UPDATE for soft-delete entities.
    pub fn remove_range<K>(&mut self, ids: &[K]) -> OrmResult<u64>
    where
        K: postgres::types::ToSql + Sync,
    {
        if ids.is_empty() {
            return Ok(0);
        }

        let sql = if let Some(col) = T::soft_delete_column() {
            format!(
                "UPDATE {} SET {} = true WHERE {} = $1",
                T::table_name(),
                col,
                T::primary_key()
            )
        } else {
            format!(
                "DELETE FROM {} WHERE {} = $1",
                T::table_name(),
                T::primary_key()
            )
        };

        let mut total = 0u64;
        let mut tx = self.client.transaction()?;
        for id in ids {
            total += tx.execute(&sql, &[id])?;
        }
        tx.commit()?;
        Ok(total)
    }

    /// Count all entities in the table.
    /// Respects soft-delete filters — soft-deleted rows are excluded.
    pub fn count(&mut self) -> OrmResult<i64> {
        let sql = format!(
            "SELECT COUNT(*) FROM {}{}",
            T::table_name(),
            self.filter_sql()
        );
        let rows = interceptor::intercepted_query(&self.interceptors, self.client, &sql, &[])?;
        let count: i64 = rows[0].get(0);
        Ok(count)
    }
}
