use crate::driver::{DefaultClient, Driver, OwnedParam, Param};
use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};
use crate::interceptor::{param_refs, Scope};
use crate::query::builder::QueryBuilder;
use crate::relation::include::{IncludeMany, IncludeOne};
use crate::sql::{self, DeleteMode, Op, MAX_PARAMS};
use crate::transaction::{Transaction, TransactionOptions};
use std::marker::PhantomData;
use tokio_postgres::types::ToSql;

/// A typed set representing a database table — the primary entry point for CRUD operations.
///
/// Obtained via `DbContext::set::<T>()` or `Transaction::set::<T>()`; operations
/// execute immediately on that context's connection. Methods are blocking on a
/// [`DbContext`](crate::DbContext) and `async` on an `AsyncDbContext`.
///
/// Global filters restrict reads **and** writes: a row hidden by a filter can
/// be neither found nor changed. Soft-deleted rows are hidden from reads.
pub struct DbSet<'a, T: Entity, C: Driver = DefaultClient> {
    client: &'a mut C,
    scope: Scope,
    _marker: PhantomData<fn() -> T>,
}

impl<'a, T: Entity, C: Driver> DbSet<'a, T, C> {
    pub(crate) fn new(client: &'a mut C, scope: Scope) -> Self {
        DbSet {
            client,
            scope,
            _marker: PhantomData,
        }
    }

    /// Start a filtered query — returns a chainable [`QueryBuilder`].
    pub fn query(&mut self) -> QueryBuilder<'_, T, C> {
        QueryBuilder::new(self.client, self.scope.clone())
    }

    /// A [`QueryBuilder`] that includes soft-deleted rows. Other global filters still apply.
    pub fn with_deleted(&mut self) -> QueryBuilder<'_, T, C> {
        let scope = Scope {
            include_deleted: true,
            ..self.scope.clone()
        };
        QueryBuilder::new(self.client, scope)
    }

    /// Eager-load a **one-to-many** relationship; `fk_column` is on `R`.
    pub fn include_many<R: Entity>(&mut self, fk_column: &str) -> IncludeMany<'_, T, R, C> {
        IncludeMany::new(self.client, self.scope.clone(), fk_column)
    }

    /// Eager-load a **many-to-one** (or one-to-one) relationship; `fk_column` is on `T`.
    pub fn include_one<R: Entity>(&mut self, fk_column: &str) -> IncludeOne<'_, T, R, C> {
        IncludeOne::new(self.client, self.scope.clone(), fk_column)
    }

    async fn do_add(&mut self, entity: &T) -> OrmResult<u64> {
        let op = sql::insert_op(entity)?;
        self.scope.run(self.client, &op).await
    }

    /// Run a write with RETURNING and decode the row it produced.
    async fn returning(&mut self, mut op: Op) -> OrmResult<T> {
        op.sql.push_str(&format!(
            " RETURNING {}",
            sql::quoted_columns(T::columns())?
        ));
        let params = param_refs(&op.params);
        let rows = self
            .scope
            .query(self.client, op.operation, Some(op.table), &op.sql, &params)
            .await?;
        match rows.first() {
            Some(row) => T::try_from_row(row),
            None if op.versioned => Err(op.conflict()),
            None => Err(OrmError::NotFound(format!(
                "No matching {} found",
                op.table
            ))),
        }
    }

    async fn do_add_range(&mut self, entities: &[T]) -> OrmResult<u64> {
        if entities.is_empty() {
            return Ok(0);
        }
        // shortcut: at most 1000 rows per statement; raise it if huge imports need COPY-like speed.
        let per_statement = (MAX_PARAMS / T::insert_columns().len().max(1)).clamp(1, 1000);
        let per_statement = if T::insert_columns().is_empty() {
            1
        } else {
            per_statement
        };
        if entities.len() <= per_statement {
            return insert_rows(self.client, &self.scope, entities).await;
        }
        let options = TransactionOptions::default();
        let mut tx = Transaction::begin(&mut *self.client, self.scope.clone(), &options).await?;
        let mut total = 0;
        for chunk in entities.chunks(per_statement) {
            let (client, scope) = tx.parts();
            total += insert_rows(client, scope, chunk).await?;
        }
        tx.do_commit().await?;
        Ok(total)
    }

    async fn do_update(&mut self, entity: &T) -> OrmResult<u64> {
        let op = sql::update_op(entity, self.scope.global_filters::<T>())?;
        self.scope.run(self.client, &op).await
    }

    /// DELETE / soft delete / restore where the primary key satisfies `condition`.
    async fn delete_where(
        &mut self,
        mode: DeleteMode,
        condition: &str,
        param: Param<'_>,
    ) -> OrmResult<u64> {
        let (operation, head) = sql::delete_head::<T>(mode)?;
        let mut conditions = vec![format!(
            "{} {condition}",
            sql::quote_ident(T::primary_key())?
        )];
        conditions.extend_from_slice(self.scope.global_filters::<T>());
        let sql = head + &sql::where_sql(&conditions);
        let table = Some(T::table_name());
        let rows = self
            .scope
            .execute(self.client, operation, table, &sql, &[param])
            .await?;
        Ok(rows.unwrap_or(0))
    }

    async fn do_remove_entity(&mut self, entity: &T) -> OrmResult<u64> {
        let id = entity.primary_key_value_owned();
        let op = sql::delete_op(id, Some(entity), self.scope.global_filters::<T>())?;
        self.scope.run(self.client, &op).await
    }

    async fn do_find(&mut self, id: Param<'_>) -> OrmResult<Option<T>> {
        let mut conditions = vec![format!("{} = $1", sql::quote_ident(T::primary_key())?)];
        conditions.extend(self.scope.read_filters::<T>()?);
        let sql = format!(
            "SELECT {} FROM {}{}",
            sql::quoted_columns(T::columns())?,
            sql::quote_ident(T::table_name())?,
            sql::where_sql(&conditions)
        );
        let table = Some(T::table_name());
        let rows = self
            .scope
            .query(self.client, "SELECT", table, &sql, &[id])
            .await?;
        rows.first().map(T::try_from_row).transpose()
    }
}

async fn insert_rows<T: Entity, C: Driver>(
    client: &mut C,
    scope: &Scope,
    entities: &[T],
) -> OrmResult<u64> {
    let op = Op {
        sql: sql::insert_sql::<T>(entities.len())?,
        params: entities
            .iter()
            .flat_map(|e| -> Vec<OwnedParam> { e.insert_params_owned() })
            .collect(),
        table: T::table_name(),
        operation: "INSERT",
        versioned: false,
    };
    scope.run(client, &op).await
}

macro_rules! dbset_api {
    ($client:ty, [$($async:tt)?], $wait:ident) => {
        impl<T: Entity> DbSet<'_, T, $client> {
            /// Insert an entity. Returns the number of affected rows (1 on success).
            pub $($async)? fn add(&mut self, entity: &T) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_add(entity))
            }

            /// Insert an entity and return the stored row, including generated values.
            pub $($async)? fn add_returning(&mut self, entity: &T) -> OrmResult<T> {
                crate::driver::$wait!(async { self.returning(sql::insert_op(entity)?).await })
            }

            /// Insert all entities or none of them.
            pub $($async)? fn add_range(&mut self, entities: &[T]) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_add_range(entities))
            }

            /// Find an entity by its primary key. Hidden and soft-deleted rows are `None`.
            pub $($async)? fn find<K: ToSql + Sync>(&mut self, id: K) -> OrmResult<Option<T>> {
                crate::driver::$wait!(self.do_find(&id))
            }

            /// Retrieve all visible entities.
            pub $($async)? fn all(&mut self) -> OrmResult<Vec<T>> {
                crate::driver::$wait!(self.query().do_to_list())
            }

            /// Count all visible entities.
            pub $($async)? fn count(&mut self) -> OrmResult<i64> {
                crate::driver::$wait!(self.query().do_count())
            }

            /// Update every column of an entity, identified by its primary key.
            ///
            /// With `#[row_version]` the row must still have the entity's version,
            /// which is then incremented; otherwise `Concurrency` is returned. The
            /// entity in memory keeps its old version: re-read it, or use
            /// [`update_returning`](Self::update_returning).
            pub $($async)? fn update(&mut self, entity: &T) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_update(entity))
            }

            /// Like [`update`](Self::update), returning the stored row with its new
            /// version. A missing row is `NotFound` (or `Concurrency` when versioned).
            pub $($async)? fn update_returning(&mut self, entity: &T) -> OrmResult<T> {
                crate::driver::$wait!(async {
                    let op = sql::update_op(entity, self.scope.global_filters::<T>())?;
                    self.returning(op).await
                })
            }

            /// Delete by primary key; marks the row instead for `#[soft_delete]` entities.
            /// The row version is not checked: use [`remove_entity`](Self::remove_entity).
            pub $($async)? fn remove<K: ToSql + Sync>(&mut self, id: K) -> OrmResult<u64> {
                crate::driver::$wait!(self.delete_where(DeleteMode::Respect, "= $1", &id))
            }

            /// Delete this exact entity: with `#[row_version]`, a stale one is a
            /// `Concurrency` error.
            pub $($async)? fn remove_entity(&mut self, entity: &T) -> OrmResult<u64> {
                crate::driver::$wait!(self.do_remove_entity(entity))
            }

            /// Delete all rows with these primary keys in one statement.
            pub $($async)? fn remove_range<K: ToSql + Sync>(&mut self, ids: &[K]) -> OrmResult<u64> {
                if ids.is_empty() {
                    return Ok(0);
                }
                crate::driver::$wait!(self.delete_where(DeleteMode::Respect, "= ANY($1)", &ids))
            }

            /// Physically delete a row regardless of soft-delete settings.
            pub $($async)? fn force_remove<K: ToSql + Sync>(&mut self, id: K) -> OrmResult<u64> {
                crate::driver::$wait!(self.delete_where(DeleteMode::Force, "= $1", &id))
            }

            /// Undo a soft delete. `Validation` error if the entity does not use soft delete.
            pub $($async)? fn restore<K: ToSql + Sync>(&mut self, id: K) -> OrmResult<u64> {
                crate::driver::$wait!(self.delete_where(DeleteMode::Restore, "= $1", &id))
            }
        }
    };
}
crate::driver::for_each_provider!(dbset_api);
