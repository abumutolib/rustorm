use std::collections::HashMap;
use std::marker::PhantomData;
use postgres::Client;

use crate::entity::Entity;
use crate::error::OrmResult;
use super::types::{Related, WithOne};

/// Eager-loads a one-to-many relationship.
///
/// The FK column is on the **child** table (R) and points to the parent's (T) primary key.
///
/// Created via `DbSet::include_many::<R>("fk_column")`.
///
/// # Example
/// ```ignore
/// // User (parent) has many Posts (child) via posts.user_id
/// let result = ctx.set::<User>()
///     .include_many::<Post>("user_id")
///     .all()?;
/// ```
pub struct IncludeMany<'a, T: Entity, R: Entity> {
    client: &'a mut Client,
    fk_column: String,
    _t: PhantomData<T>,
    _r: PhantomData<R>,
}

impl<'a, T: Entity, R: Entity> IncludeMany<'a, T, R> {
    pub(crate) fn new(client: &'a mut Client, fk_column: &str) -> Self {
        IncludeMany {
            client,
            fk_column: fk_column.to_string(),
            _t: PhantomData,
            _r: PhantomData,
        }
    }

    /// Load all parent entities with their related children.
    ///
    /// Executes two queries:
    /// 1. `SELECT * FROM parents`
    /// 2. `SELECT * FROM children WHERE fk = ANY(parent_pks)`
    ///
    /// Then groups children by their FK value.
    pub fn all(&mut self) -> OrmResult<Vec<Related<T, R>>> {
        let parent_sql = format!(
            "SELECT {} FROM {}",
            T::columns().join(", "),
            T::table_name()
        );
        let parent_rows = self.client.query(&parent_sql, &[])?;
        if parent_rows.is_empty() {
            return Ok(Vec::new());
        }

        let pk_col = T::primary_key();
        let parent_ids: Vec<i32> = parent_rows.iter().map(|r| r.get(pk_col)).collect();

        let child_sql = format!(
            "SELECT {} FROM {} WHERE {} = ANY($1)",
            R::columns().join(", "),
            R::table_name(),
            self.fk_column
        );
        let child_rows = self.client.query(&child_sql, &[&parent_ids])?;

        let fk_col = self.fk_column.as_str();
        let mut groups: HashMap<i32, Vec<R>> = HashMap::new();
        for row in &child_rows {
            let fk: i32 = row.get(fk_col);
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

    /// Load a single parent by primary key with its related children.
    pub fn find(&mut self, id: i32) -> OrmResult<Option<Related<T, R>>> {
        let parent_sql = format!(
            "SELECT {} FROM {} WHERE {} = $1",
            T::columns().join(", "),
            T::table_name(),
            T::primary_key()
        );
        let parent_rows = self.client.query(&parent_sql, &[&id])?;
        let parent_row = match parent_rows.first() {
            Some(row) => row,
            None => return Ok(None),
        };

        let child_sql = format!(
            "SELECT {} FROM {} WHERE {} = $1",
            R::columns().join(", "),
            R::table_name(),
            self.fk_column
        );
        let child_rows = self.client.query(&child_sql, &[&id])?;

        Ok(Some(Related {
            entity: T::from_row(parent_row),
            related: child_rows.iter().map(R::from_row).collect(),
        }))
    }
}

/// Eager-loads a many-to-one or one-to-one relationship.
///
/// The FK column is on the **parent** table (T) and points to the related entity's (R) primary key.
///
/// Created via `DbSet::include_one::<R>("fk_column")`.
///
/// # Example
/// ```ignore
/// // Post (parent) belongs to User (related) via posts.user_id
/// let result = ctx.set::<Post>()
///     .include_one::<User>("user_id")
///     .all()?;
/// ```
pub struct IncludeOne<'a, T: Entity, R: Entity> {
    client: &'a mut Client,
    fk_column: String,
    _t: PhantomData<T>,
    _r: PhantomData<R>,
}

impl<'a, T: Entity, R: Entity> IncludeOne<'a, T, R> {
    pub(crate) fn new(client: &'a mut Client, fk_column: &str) -> Self {
        IncludeOne {
            client,
            fk_column: fk_column.to_string(),
            _t: PhantomData,
            _r: PhantomData,
        }
    }

    /// Load all parent entities with their single related entity.
    ///
    /// Executes two queries:
    /// 1. `SELECT * FROM parents`
    /// 2. `SELECT * FROM related WHERE pk = ANY(unique_fk_values)`
    ///
    /// Handles nullable FKs — if the FK is NULL, `related` will be `None`.
    pub fn all(&mut self) -> OrmResult<Vec<WithOne<T, R>>> {
        let parent_sql = format!(
            "SELECT {} FROM {}",
            T::columns().join(", "),
            T::table_name()
        );
        let parent_rows = self.client.query(&parent_sql, &[])?;
        if parent_rows.is_empty() {
            return Ok(Vec::new());
        }

        let fk_col = self.fk_column.as_str();
        let fk_values: Vec<Option<i32>> = parent_rows
            .iter()
            .map(|r| r.get(fk_col))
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
        let related_rows = self.client.query(&related_sql, &[&unique_fks])?;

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

    /// Load a single parent by primary key with its related entity.
    pub fn find(&mut self, id: i32) -> OrmResult<Option<WithOne<T, R>>> {
        let parent_sql = format!(
            "SELECT {} FROM {} WHERE {} = $1",
            T::columns().join(", "),
            T::table_name(),
            T::primary_key()
        );
        let parent_rows = self.client.query(&parent_sql, &[&id])?;
        let parent_row = match parent_rows.first() {
            Some(row) => row,
            None => return Ok(None),
        };

        let fk_val: Option<i32> = parent_row.get(self.fk_column.as_str());
        let related = if let Some(fk) = fk_val {
            let related_sql = format!(
                "SELECT {} FROM {} WHERE {} = $1",
                R::columns().join(", "),
                R::table_name(),
                R::primary_key()
            );
            let related_rows = self.client.query(&related_sql, &[&fk])?;
            related_rows.first().map(R::from_row)
        } else {
            None
        };

        Ok(Some(WithOne {
            entity: T::from_row(parent_row),
            related,
        }))
    }
}
