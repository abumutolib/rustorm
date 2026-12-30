//! The database side of the service.
use crate::schema::{Document, Receipt};
use rustorm::prelude::*;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

#[derive(Debug, PartialEq)]
pub enum Replacement {
    Done(Document),
    /// The same operation was carried out before; this is its result.
    Repeated(Document),
    /// Another operation has replaced the document.
    AlreadyReplaced,
    /// The operation id belongs to the replacement of a different document.
    WrongOperation,
    NotFound,
}

pub fn document(id: Uuid, body: String, lifetime: Duration) -> Document {
    let now = OffsetDateTime::now_utc();
    // PostgreSQL stores microseconds; cutting here keeps the answer equal to the stored row.
    let now = now
        .replace_nanosecond(now.nanosecond() / 1000 * 1000)
        .expect("smaller than before");
    Document {
        id,
        body,
        created_at: now,
        expires_at: now + lifetime,
        replaced_by: None,
        version: 0,
    }
}

pub async fn find(pool: &AsyncConnectionPool, id: Uuid) -> OrmResult<Option<Document>> {
    let mut db = pool.acquire().await?;
    let now = OffsetDateTime::now_utc();
    db.set::<Document>()
        .query()
        .filter(Document::ID.eq(id).and(Document::EXPIRES_AT.gt(now)))
        .first()
        .await
}

pub async fn insert(pool: &AsyncConnectionPool, document: &Document) -> OrmResult<()> {
    let mut db = pool.acquire().await?;
    db.set::<Document>().add(document).await?;
    Ok(())
}

/// Replace a document exactly once, however often the operation is requested.
pub async fn replace(
    pool: &AsyncConnectionPool,
    old_id: Uuid,
    operation_id: Uuid,
    body: &str,
    lifetime: Duration,
) -> OrmResult<Replacement> {
    let mut attempts = RetryPolicy::new(3).attempts();
    let mut commit_was_lost = false;
    loop {
        match try_replace(pool, old_id, operation_id, body, lifetime).await {
            // The connection broke during COMMIT: the change may or may not exist. Going
            // through the operation again is safe only because of how it starts: it waits for
            // the row lock, so for the end of the lost transaction, and then finds the receipt
            // if that one was committed. Without a receipt this would be a blind retry.
            Err(e) if e.kind() == ErrorKind::UnknownCommitOutcome && !commit_was_lost => {
                tracing::warn!(%operation_id, "commit outcome unknown, looking for the receipt");
                commit_was_lost = true;
            }
            // Deadlock or serialization failure: nothing was stored.
            Err(e) => attempts.retry(e).await?,
            done => return done,
        }
    }
}

async fn try_replace(
    pool: &AsyncConnectionPool,
    old_id: Uuid,
    operation_id: Uuid,
    body: &str,
    lifetime: Duration,
) -> OrmResult<Replacement> {
    let mut db = pool.acquire().await?;
    let mut tx = db.begin_transaction().await?;
    // Everyone who wants to replace this document queues here. Leaving early drops `tx`,
    // which rolls back and releases the lock.
    let Some(mut old) = tx
        .set::<Document>()
        .query()
        .where_eq("id", old_id)
        .for_update()
        .first()
        .await?
    else {
        return Ok(Replacement::NotFound);
    };
    if let Some(receipt) = tx.set::<Receipt>().find(operation_id).await? {
        if receipt.old_id != old_id {
            return Ok(Replacement::WrongOperation);
        }
        let new = tx.set::<Document>().find(receipt.new_id).await?;
        return new
            .map(Replacement::Repeated)
            .ok_or_else(|| OrmError::NotFound("the replacement document".into()));
    }
    if old.replaced_by.is_some() {
        return Ok(Replacement::AlreadyReplaced);
    }
    let new = document(Uuid::new_v4(), body.into(), lifetime);
    tx.set::<Document>().add(&new).await?;
    old.replaced_by = Some(new.id);
    tx.set::<Document>().update(&old).await?;
    let receipt = Receipt {
        operation_id,
        old_id,
        new_id: new.id,
        carried_out_at: new.created_at, // the database fills it
    };
    tx.set::<Receipt>().add(&receipt).await?;
    tx.commit().await?;
    Ok(Replacement::Done(new))
}
