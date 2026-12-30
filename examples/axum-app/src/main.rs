use axum_app::{config, http, schema};
use rustorm::prelude::*;
use std::time::Duration;

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut terminate = signal(SignalKind::terminate()).expect("signal handler");
        tokio::select! {
            _ = terminate.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

async fn migrate(dry_run: bool) -> OrmResult<()> {
    let mut db = AsyncDbContext::connect_with(&config::database()?).await?;
    let list = schema::migrations();
    for operation in db.migrator().dry_run(&list).await? {
        println!("{operation}");
    }
    if !dry_run {
        println!("applied {:?}", db.migrator().run(&list).await?);
    }
    Ok(())
}

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let pool = config::pool(config::database()?).await?;
    let address = std::env::var("APP_LISTEN").unwrap_or_else(|_| "127.0.0.1:3000".into());
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(address = %listener.local_addr()?, "listening");
    axum::serve(listener, http::router(pool.clone()))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    // All requests are finished; now the connections say goodbye to the server.
    if !pool.close(Duration::from_secs(5)).await {
        tracing::warn!("some connections did not close in time");
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => serve().await,
        ["migrate"] => Ok(migrate(false).await?),
        ["migrate", "--dry-run"] => Ok(migrate(true).await?),
        _ => Err("usage: axum-app [migrate [--dry-run]]".into()),
    }
}
