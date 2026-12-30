use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
use tokio_postgres::types::ToSql;
use tokio_postgres::Row;

use super::types::{Related, WithOne};
use crate::driver::{DefaultClient, Driver, OwnedParam, Param};
use crate::entity::Entity;
use crate::error::{OrmError, OrmResult};
use crate::interceptor::{param_refs, Scope};
use crate::query::builder::QueryBuilder;
use crate::query::filter::Cond;
use crate::sql::{ident_parts, quote_ident, quoted_columns, where_sql, MAX_PARAMS};

/// Alias of the key column added to eager-loading queries.
const KEY: &str = "__rustorm_key";

/// `T`'s columns followed by `key` as text, so any key type can be grouped.
pub(crate) fn keyed_columns<T: Entity>(key: &str) -> OrmResult<String> {
    Ok(format!(
        "{}, {}::text AS \"{KEY}\"",
        quoted_columns(T::columns())?,
        quote_ident(key)?
    ))
}

pub(crate) fn split_rows<T: Entity>(rows: &[Row]) -> OrmResult<(Vec<T>, Vec<Option<String>>)> {
    let entities: OrmResult<Vec<T>> = rows.iter().map(T::try_from_row).collect();
    let keys: Result<Vec<_>, _> = rows.iter().map(|r| r.try_get(KEY)).collect();
    Ok((entities?, keys?))
}

/// Load the `R` rows whose `column` equals one of `keys`, including the key as text.
async fn load_by_key<R: Entity, C: Driver>(
    client: &mut C,
    scope: &Scope,
    column: &str,
    keys: &[Param<'_>],
) -> OrmResult<Vec<Row>> {
    // `with_deleted()` on the parent does not reveal deleted related rows.
    let scope = Scope {
        include_deleted: false,
        ..scope.clone()
    };
    let mut found = Vec::new();
    for chunk in keys.chunks(MAX_PARAMS) {
        let placeholders: Vec<String> = (1..=chunk.len()).map(|i| format!("${i}")).collect();
        let mut conditions = vec![format!(
            "{} IN ({})",
            quote_ident(column)?,
            placeholders.join(", ")
        )];
        conditions.extend(scope.read_filters::<R>()?);
        let sql = format!(
            "SELECT {} FROM {}{}",
            keyed_columns::<R>(column)?,
            quote_ident(R::table_name())?,
            where_sql(&conditions)
        );
        let table = Some(R::table_name());
        found.extend(scope.query(client, "SELECT", table, &sql, chunk).await?);
    }
    Ok(found)
}

pub(crate) async fn attach_many<T: Entity, R: Entity, C: Driver>(
    client: &mut C,
    scope: &Scope,
    parents: Vec<T>,
    keys: Vec<Option<String>>,
    fk: &str,
) -> OrmResult<Vec<Related<T, R>>> {
    let owned: Vec<OwnedParam> = parents
        .iter()
        .map(Entity::primary_key_value_owned)
        .collect();
    let rows = load_by_key::<R, C>(client, scope, fk, &param_refs(&owned)).await?;
    let (children, child_keys) = split_rows::<R>(&rows)?;
    let mut groups: HashMap<Option<String>, Vec<R>> = HashMap::new();
    for (key, child) in child_keys.into_iter().zip(children) {
        groups.entry(key).or_default().push(child);
    }
    Ok(parents
        .into_iter()
        .zip(keys)
        .map(|(entity, key)| Related {
            entity,
            related: groups.remove(&key).unwrap_or_default(),
        })
        .collect())
}

pub(crate) async fn attach_one<T: Entity, R: Entity, C: Driver>(
    client: &mut C,
    scope: &Scope,
    parents: Vec<T>,
    keys: Vec<Option<String>>,
    fk: &str,
) -> OrmResult<Vec<WithOne<T, R>>> {
    let wanted = ident_parts(fk)?;
    let index = T::columns()
        .iter()
        .position(|c| ident_parts(c).is_ok_and(|parts| parts == wanted))
        .ok_or_else(|| OrmError::Validation(format!("{} has no column {fk:?}", T::table_name())))?;
    let rows = {
        let mut seen = HashSet::new();
        let params: Vec<Param<'_>> = parents
            .iter()
            .zip(&keys)
            .filter(|(_, key)| key.as_ref().is_some_and(|k| seen.insert(k)))
            .map(|(parent, _)| parent.to_params()[index])
            .collect();
        load_by_key::<R, C>(client, scope, R::primary_key(), &params).await?
    };
    let mut by_key: HashMap<Option<String>, &Row> = HashMap::new();
    for row in &rows {
        by_key.insert(row.try_get(KEY)?, row);
    }
    parents
        .into_iter()
        .zip(keys)
        .map(|(entity, key)| {
            // Parents can share a related row and `R` need not be `Clone`: decode per parent.
            let related = by_key.get(&key).map(|row| R::try_from_row(row));
            Ok(WithOne {
                entity,
                related: related.transpose()?,
            })
        })
        .collect()
}

macro_rules! include_struct {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        pub struct $name<'a, T: Entity, R: Entity, C: Driver = DefaultClient> {
            client: &'a mut C,
            scope: Scope,
            fk_column: String,
            _marker: PhantomData<fn() -> (T, R)>,
        }

        impl<'a, T: Entity, R: Entity, C: Driver> $name<'a, T, R, C> {
            pub(crate) fn new(client: &'a mut C, scope: Scope, fk_column: &str) -> Self {
                $name {
                    client,
                    scope,
                    fk_column: fk_column.into(),
                    _marker: PhantomData,
                }
            }

            fn query(&mut self) -> QueryBuilder<'_, T, C> {
                QueryBuilder::new(self.client, self.scope.clone())
            }

            fn by_id<K: ToSql + Sync + Send + 'static>(&mut self, id: K) -> QueryBuilder<'_, T, C> {
                self.query().push(Cond::Compare {
                    column: T::primary_key().into(),
                    op: "=",
                    value: Box::new(id),
                })
            }
        }
    };
}

include_struct! {
    /// Eager-loads a one-to-many relationship.
    ///
    /// The foreign key is on the child table `R` and references `T`'s primary key.
    /// Global and soft-delete filters apply to both sides. Two queries run in
    /// total, however many parents there are.
    IncludeMany
}
include_struct! {
    /// Eager-loads a many-to-one or one-to-one relationship.
    ///
    /// The foreign key is on `T` and references `R`'s primary key. `related` is
    /// `None` when the key is NULL or the related row is hidden by a filter.
    IncludeOne
}

macro_rules! include_api {
    ($client:ty, [$($async:tt)?], $wait:ident) => {
        impl<T: Entity, R: Entity> IncludeMany<'_, T, R, $client> {
            /// Load all parents with their children.
            pub $($async)? fn all(&mut self) -> OrmResult<Vec<Related<T, R>>> {
                let fk = self.fk_column.clone();
                crate::driver::$wait!(self.query().do_include_many(&fk))
            }

            /// Load one parent by primary key with its children.
            pub $($async)? fn find<K: ToSql + Sync + Send + 'static>(
                &mut self,
                id: K,
            ) -> OrmResult<Option<Related<T, R>>> {
                let fk = self.fk_column.clone();
                Ok(crate::driver::$wait!(self.by_id(id).do_include_many(&fk))?.pop())
            }
        }

        impl<T: Entity, R: Entity> IncludeOne<'_, T, R, $client> {
            /// Load all parents with the entity each one references.
            pub $($async)? fn all(&mut self) -> OrmResult<Vec<WithOne<T, R>>> {
                let fk = self.fk_column.clone();
                crate::driver::$wait!(self.query().do_include_one(&fk))
            }

            /// Load one parent by primary key with the entity it references.
            pub $($async)? fn find<K: ToSql + Sync + Send + 'static>(
                &mut self,
                id: K,
            ) -> OrmResult<Option<WithOne<T, R>>> {
                let fk = self.fk_column.clone();
                Ok(crate::driver::$wait!(self.by_id(id).do_include_one(&fk))?.pop())
            }
        }
    };
}
crate::driver::for_each_provider!(include_api);
