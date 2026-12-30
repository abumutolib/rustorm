//! Verification against the certificates the operating system trusts.
//!
//! Changing that store is only acceptable in a disposable container, so plain `cargo test`
//! does not run this file; `scripts/test-linux.sh tls` does, before and after it installs the
//! authority of the server `RUSTORM_TEST_TLS_SERVER`.
use rustorm::prelude::*;

fn kinds(url: &str) -> [Result<String, ErrorKind>; 2] {
    let ssl = "SELECT version FROM pg_stat_ssl WHERE pid = pg_backend_pid() AND ssl";
    let blocking = DbContext::connect(url).map_err(|e| e.kind()).map(|mut db| {
        let row = db.client().query_one(ssl, &[]).unwrap();
        row.get(0)
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let native = runtime.block_on(async {
        let mut db = AsyncDbContext::connect(url).await.map_err(|e| e.kind())?;
        let row = db.client().raw().query_one(ssl, &[]).await.unwrap();
        Ok(row.get(0))
    });
    [blocking, native]
}

#[test]
fn the_system_store_decides() {
    let var = |name| std::env::var(name).unwrap_or_else(|_| panic!("set {name}, see above"));
    let url = var("RUSTORM_TEST_TLS_SERVER");
    let trusted = var("RUSTORM_TEST_TLS_TRUSTED") == "yes";
    for result in kinds(&url) {
        if trusted {
            assert_eq!(result.unwrap(), "TLSv1.3");
        } else {
            assert_eq!(result, Err(ErrorKind::Tls));
        }
    }
    // The right authority does not make up for the wrong name.
    for result in kinds(&url.replace("Host=postgres-tls", "Host=other-name")) {
        assert_eq!(result, Err(ErrorKind::Tls));
    }
    // The server refuses plaintext, and nothing falls back to it.
    for result in kinds(&url.replace("SslMode=VerifyFull", "SslMode=Disable")) {
        assert_eq!(result, Err(ErrorKind::Authentication));
    }
}
