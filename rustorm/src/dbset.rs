use std::marker::PhantomData;
use postgres::Client;
use crate::entity::Entity;
use crate::error::OrmResult;
use crate::query::builder::QueryBuilder;
use crate::relation::include::{IncludeMany, IncludeOne};

/// A typed set representing a database table — the primary entry point for CRUD operations.
///
/// Inspired by Entity Framework's `DbSet<T>`, this provides:
/// - `add()` — INSERT a new entity
/// - `find()` — SELECT by primary key
/// - `all()` — SELECT all rows
/// - `update()` — UPDATE by primary key
/// - `remove()` — DELETE by primary key
/// - `count()` — COUNT rows
///
/// Obtained via `DbContext::set::<T>()`.
pub struct DbSet<'a, T: Entity> {
    client: &'a mut Client,
    _marker: PhantomData<T>,
}

impl<'a, T: Entity> DbSet<'a, T> {
    pub(crate) fn new(client: &'a mut Client) -> Self {
        DbSet {
            client,
            _marker: PhantomData,
        }
    }

    /// Insert a new entity into the table.
    /// Returns the number of affected rows (1 on success).
    pub fn add(&mut self, entity: &T) -> OrmResult<u64> {
        let columns = T::insert_columns();
        let placeholders: Vec<String> = (1..=columns.len())
            .map(|i| format!("${}", i))
            .collect();

        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            T::table_name(),
            columns.join(", "),
            placeholders.join(", ")
        );

        let params = entity.insert_params();
        let param_refs: Vec<&(dyn postgres::types::ToSql + Sync)> =
            params.into_iter().collect();
        let rows = self.client.execute(&sql, &param_refs)?;
        Ok(rows)
    }

    /// Find an entity by its primary key (i32).
    /// Returns `None` if no row matches.
    pub fn find(&mut self, id: i32) -> OrmResult<Option<T>> {
        let sql = format!(
            "SELECT {} FROM {} WHERE {} = $1",
            T::columns().join(", "),
            T::table_name(),
            T::primary_key()
        );

        let rows = self.client.query(&sql, &[&id])?;
        Ok(rows.first().map(T::from_row))
    }

    /// Retrieve all entities from the table.
    pub fn all(&mut self) -> OrmResult<Vec<T>> {
        let sql = format!(
            "SELECT {} FROM {}",
            T::columns().join(", "),
            T::table_name()
        );

        let rows = self.client.query(&sql, &[])?;
        Ok(rows.iter().map(T::from_row).collect())
    }

    /// Delete an entity by its primary key.
    /// Returns the number of affected rows (1 on success, 0 if not found).
    pub fn remove(&mut self, id: i32) -> OrmResult<u64> {
        let sql = format!(
            "DELETE FROM {} WHERE {} = $1",
            T::table_name(),
            T::primary_key()
        );

        let rows = self.client.execute(&sql, &[&id])?;
        Ok(rows)
    }

    /// Update an entity using its primary key to identify the row.
    /// All non-auto-increment columns are updated.
    /// Returns the number of affected rows.
    pub fn update(&mut self, entity: &T) -> OrmResult<u64> {
        let columns = T::insert_columns();
        let set_clauses: Vec<String> = columns
            .iter()
            .enumerate()
            .map(|(i, col)| format!("{} = ${}", col, i + 1))
            .collect();

        let pk_placeholder = format!("${}", columns.len() + 1);

        let sql = format!(
            "UPDATE {} SET {} WHERE {} = {}",
            T::table_name(),
            set_clauses.join(", "),
            T::primary_key(),
            pk_placeholder
        );

        let mut params = entity.insert_params();
        params.push(entity.primary_key_value());
        let param_refs: Vec<&(dyn postgres::types::ToSql + Sync)> =
            params.into_iter().collect();
        let rows = self.client.execute(&sql, &param_refs)?;
        Ok(rows)
    }

    /// Start building a filtered query — returns a chainable `QueryBuilder`.
    ///
    /// This is the LINQ-like entry point:
    /// ```ignore
    /// ctx.set::<User>().query()
    ///     .where_eq("name", "Alice")
    ///     .where_gt("age", 18)
    ///     .order_by("name")
    ///     .limit(10)
    ///     .to_list()?;
    /// ```
    pub fn query(&mut self) -> QueryBuilder<'_, T> {
        QueryBuilder::new(self.client)
    }

    // ─── Relationship Includes ────────────────────────────────

    /// Eager-load a **one-to-many** relationship.
    ///
    /// The `fk_column` is the column on the **child** table (R) that
    /// references this entity's primary key.
    ///
    /// ```ignore
    /// // User has many Posts via posts.user_id
    /// let result = ctx.set::<User>()
    ///     .include_many::<Post>("user_id")
    ///     .all()?;
    /// ```
    pub fn include_many<R: Entity>(&mut self, fk_column: &str) -> IncludeMany<'_, T, R> {
        IncludeMany::new(self.client, fk_column)
    }

    /// Eager-load a **many-to-one** (or one-to-one) relationship.
    ///
    /// The `fk_column` is the column on **this** entity's table (T) that
    /// references the related entity's primary key.
    ///
    /// ```ignore
    /// // Post belongs to User via posts.user_id
    /// let result = ctx.set::<Post>()
    ///     .include_one::<User>("user_id")
    ///     .all()?;
    /// ```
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
        let placeholders: Vec<String> = (1..=columns.len())
            .map(|i| format!("${}", i))
            .collect();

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
    /// Returns the total number of deleted rows.
    pub fn remove_range(&mut self, ids: &[i32]) -> OrmResult<u64> {
        if ids.is_empty() {
            return Ok(0);
        }

        let sql = format!(
            "DELETE FROM {} WHERE {} = $1",
            T::table_name(),
            T::primary_key()
        );

        let mut total = 0u64;
        let mut tx = self.client.transaction()?;
        for id in ids {
            total += tx.execute(&sql, &[id])?;
        }
        tx.commit()?;
        Ok(total)
    }

    /// Count all entities in the table.
    pub fn count(&mut self) -> OrmResult<i64> {
        let sql = format!("SELECT COUNT(*) FROM {}", T::table_name());
        let rows = self.client.query(&sql, &[])?;
        let count: i64 = rows[0].get(0);
        Ok(count)
    }
}
