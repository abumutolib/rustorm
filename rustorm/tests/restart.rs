//! Pools recover after the server crashes and comes back.
mod common;
use common::Cluster;
use rustorm::prelude::*;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs RUSTORM_TEST_PG_BIN"]
async fn pools_survive_a_server_restart() {
    let cluster = Cluster::start("restart", |_| String::new());
    let pool = AsyncConnectionPool::builder()
        .min_connections(3)
        .max_connections(3)
        .connect_timeout(Duration::from_secs(2))
        .build(cluster.config.clone())
        .await
        .unwrap();
    let blocking = {
        let config = cluster.config.clone();
        tokio::task::spawn_blocking(move || {
            let pool = ConnectionPool::builder()
                .min_connections(2)
                .max_connections(2)
                .connect_timeout(Duration::from_secs(2))
                .build(config)
                .unwrap();
            drop(pool.get().unwrap());
            pool
        })
        .await
        .unwrap()
    };

    // One connection is in use when the server dies.
    let mut db = pool.acquire().await.unwrap();
    cluster.down();
    let e = db.raw_execute("SELECT 1", &[]).await.unwrap_err();
    assert!(e.is_connection_error() && e.is_transient(), "{e:?}");
    drop(db);
    let e = pool.acquire().await.map(|_| ()).unwrap_err();
    assert!(e.is_connection_error(), "{e:?}");
    let blocking = tokio::task::spawn_blocking(move || {
        let e = blocking.get().map(|_| ()).unwrap_err();
        assert!(e.is_connection_error(), "{e:?}");
        blocking
    })
    .await
    .unwrap();

    cluster.up();
    let mut all = Vec::new();
    for _ in 0..3 {
        let mut db = pool.acquire().await.unwrap();
        db.raw_execute("SELECT 1", &[]).await.unwrap();
        all.push(db);
    }
    assert_eq!(pool.stats().total, 3);
    tokio::task::spawn_blocking(move || {
        let mut all = [blocking.context().unwrap(), blocking.context().unwrap()];
        for db in &mut all {
            db.raw_execute("SELECT 1", &[]).unwrap();
        }
        assert_eq!(blocking.stats().total, 2);
    })
    .await
    .unwrap();
}
