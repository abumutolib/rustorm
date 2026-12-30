//! Secrets and row data must not reach logs, errors or their formatting.
mod common;
use common::TestDb;
use rustorm::prelude::*;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Entity)]
#[table("people")]
struct Person {
    #[primary_key]
    email: String,
}

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);
impl Write for Buffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(data)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Records exactly what interceptors are given.
#[derive(Default)]
struct Recorder(Mutex<String>);
impl QueryInterceptor for Recorder {
    fn on_error(&self, _sql: &str, error: &str) {
        self.0.lock().unwrap().push_str(error);
    }
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn nothing_sensitive_is_logged() {
    let test = TestDb::new();
    let c = &test.config;
    let role = format!("{}_role", c.database);
    test.sql(&format!(
        "CREATE ROLE {role} SUPERUSER LOGIN PASSWORD 'hunter2-password'"
    ));
    let c = DbConfig::new(&c.host, c.port, &c.database, &role, "hunter2-password");
    let output = Buffer::default();
    let writer = output.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let recorder = Arc::new(Recorder::default());
    tracing::subscriber::with_default(subscriber, || {
        let pool = ConnectionPool::builder()
            .interceptor(Arc::new(TracingInterceptor {
                slow_threshold: Duration::from_millis(50),
            }))
            .interceptor(recorder.clone())
            .build(c.clone())
            .unwrap();
        let mut db = pool.context().unwrap();
        db.ensure_created(&[Person::table_def()]).unwrap();
        let person = Person {
            email: "secret@example.com".into(),
        };
        db.set::<Person>().add(&person).unwrap();
        let e = db.set::<Person>().add(&person).unwrap_err();
        let shown = format!("{e} {e:?}");
        assert!(
            shown.contains("23505") && shown.contains("people_pkey"),
            "{shown}"
        );
        assert!(!shown.contains("secret@"), "{shown}");
        // The detail is still there for code that asks for it.
        assert!(e.db_error().unwrap().detail().unwrap().contains("secret@"));

        let e = db
            .raw_execute("SELECT 'secret@example.com'::int", &[])
            .unwrap_err();
        assert!(!format!("{e} {e:?}").contains("secret@"));
        db.raw_execute("SELECT pg_sleep(0.1), 'secret@example.com'", &[])
            .unwrap();
        let tx = db.begin_transaction().unwrap();
        tx.commit().unwrap();

        let bad = DbConfig::new("127.0.0.1", 1, "d", "u", "hunter2-password");
        let pool = ConnectionPool::builder().build(bad).unwrap();
        let e = pool.get().map(|_| ()).unwrap_err();
        assert!(!format!("{e} {e:?}").contains("hunter2"));
    });
    test.sql(&format!("DROP OWNED BY {role}"));
    test.sql(&format!("DROP ROLE {role}"));
    let log = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
    // `log` records of the driver are not routed here; these are Rustorm's own events.
    for expected in [
        "operation=\"INSERT\" table=\"people\"",
        "slow query",
        "query failed",
        "connection acquired",
        "connection attempt failed",
        "transaction finished",
        "committed=true",
    ] {
        assert!(log.contains(expected), "missing {expected:?} in\n{log}");
    }
    for secret in ["secret@", "hunter2", "password", "SELECT"] {
        assert!(!log.contains(secret), "{secret:?} leaked into\n{log}");
        assert!(!recorder.0.lock().unwrap().contains(secret));
    }
}
