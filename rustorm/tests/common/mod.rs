//! Isolated databases and servers for integration tests.
//!
//! Tests never read `DATABASE_URL`. They need `RUSTORM_TEST_SERVER`, an EF-style
//! connection string whose database name starts with `rustorm_test`; every test
//! creates its own database on that server and drops it afterwards.
//! Tests that restart or reconfigure PostgreSQL start private clusters with the
//! binaries in `RUSTORM_TEST_PG_BIN`.
#![allow(dead_code)]

use rustorm::config::DbConfig;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn server() -> DbConfig {
    let url = std::env::var("RUSTORM_TEST_SERVER")
        .expect("set RUSTORM_TEST_SERVER to a disposable server, see docs/testing/README.md");
    let config = DbConfig::from_connection_string(&url).expect("RUSTORM_TEST_SERVER");
    assert!(
        config.database.starts_with("rustorm_test"),
        "refusing to run: the test database name must start with `rustorm_test`"
    );
    config
}

/// Run SQL on a throwaway connection, independent of the code under test.
pub fn run_sql(config: &DbConfig, sql: &str) -> Result<Vec<String>, tokio_postgres::Error> {
    let config: tokio_postgres::Config = config.to_postgres_string().parse().unwrap();
    let sql = sql.to_string();
    // A separate thread, because callers may already be inside a runtime.
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let (client, connection) = config.connect(tokio_postgres::NoTls).await?;
                tokio::spawn(connection);
                let messages = client.simple_query(&sql).await?;
                Ok(messages
                    .iter()
                    .filter_map(|m| match m {
                        tokio_postgres::SimpleQueryMessage::Row(r) => {
                            Some(r.get(0).unwrap_or("NULL").to_string())
                        }
                        _ => None,
                    })
                    .collect())
            })
    })
    .join()
    .unwrap()
}

/// A database of its own for one test.
pub struct TestDb {
    pub config: DbConfig,
    admin: DbConfig,
}

impl TestDb {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let admin = server();
        let name = format!(
            "rustorm_test_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        run_sql(&admin, &format!("CREATE DATABASE {name}")).unwrap();
        let mut config = admin.clone();
        config.database = name;
        TestDb { config, admin }
    }

    pub fn sql(&self, sql: &str) -> Vec<String> {
        run_sql(&self.config, sql).unwrap()
    }

    pub fn scalar(&self, sql: &str) -> String {
        self.sql(sql).remove(0)
    }

    pub fn connections(&self) -> usize {
        let sql = "SELECT count(*) - 1 FROM pg_stat_activity WHERE datname = current_database()";
        self.scalar(sql).parse().unwrap()
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let sql = format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.config.database
        );
        let result = run_sql(&self.admin, &sql);
        if !std::thread::panicking() {
            result.unwrap();
        }
    }
}

/// Poll until `check` holds. Used instead of fixed sleeps.
pub fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub async fn eventually_async(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A private PostgreSQL cluster, stopped and deleted on drop.
pub struct Cluster {
    bin: PathBuf,
    dir: PathBuf,
    pub config: DbConfig,
}

impl Cluster {
    /// `setup` may add files to the data directory and returns extra `postgresql.conf` lines.
    pub fn start(name: &str, setup: impl FnOnce(&Path) -> String) -> Self {
        let bin = PathBuf::from(
            std::env::var("RUSTORM_TEST_PG_BIN")
                .expect("set RUSTORM_TEST_PG_BIN, see docs/testing/README.md"),
        );
        let dir = std::env::temp_dir().join(format!("rustorm_test_{name}_{}", std::process::id()));
        // An ephemeral port, released just before the server binds it.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let cluster = Cluster {
            bin,
            dir,
            config: DbConfig::new("127.0.0.1", port, "postgres", "rustorm_test", ""),
        };
        let data = cluster.dir.to_str().unwrap();
        cluster.tool(
            "initdb",
            &[
                "-D",
                data,
                "-U",
                "rustorm_test",
                "-A",
                "trust",
                "-E",
                "UTF8",
                "--no-sync",
            ],
        );
        let extra = setup(&cluster.dir);
        let conf = cluster.dir.join("postgresql.conf");
        let mut text = std::fs::read_to_string(&conf).unwrap();
        text.push_str(&format!(
            "\nport = {port}\nlisten_addresses = '127.0.0.1'\nunix_socket_directories = ''\nfsync = off\n{extra}\n"
        ));
        std::fs::write(&conf, text).unwrap();
        cluster.up();
        cluster
    }

    fn tool(&self, tool: &str, args: &[&str]) {
        // Not inherited: the server would keep the test harness' pipes open.
        let status = Command::new(self.bin.join(tool))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap_or_else(|e| panic!("{tool}: {e}"));
        assert!(status.success(), "{tool} failed");
    }

    pub fn up(&self) {
        let log = self.dir.join("server.log");
        let (data, log) = (self.dir.to_str().unwrap(), log.to_str().unwrap());
        self.tool(
            "pg_ctl",
            &["-D", data, "-l", log, "-w", "-t", "30", "start"],
        );
    }

    pub fn down(&self) {
        let data = self.dir.to_str().unwrap();
        self.tool("pg_ctl", &["-D", data, "-m", "immediate", "-w", "stop"]);
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        let _ = Command::new(self.bin.join("pg_ctl"))
            .args([
                "-D",
                self.dir.to_str().unwrap(),
                "-m",
                "immediate",
                "-w",
                "stop",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A TCP proxy in front of the test server that can misbehave on demand.
pub struct Proxy {
    pub port: u16,
    frozen_below: Arc<AtomicU32>,
    accepted: Arc<AtomicU32>,
    commit: Arc<AtomicU32>,
}

/// States of `Proxy::commit`.
const PASS: u32 = 0;
const LOSE_REQUEST: u32 = 1;
const LOSE_ANSWER: u32 = 2;
const LOST: u32 = 3;

impl Proxy {
    /// `rewrite` replaces the first occurrence of a request with bytes of the same length.
    pub fn start(target: &DbConfig, rewrite: Option<(&'static [u8], &'static [u8])>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let target = (target.host.clone(), target.port);
        let (frozen_below, accepted) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
        let rewrite = Arc::new(Mutex::new(rewrite));
        let (frozen, count) = (Arc::clone(&frozen_below), Arc::clone(&accepted));
        let commit = Arc::new(AtomicU32::new(PASS));
        let commit_state = Arc::clone(&commit);
        // The threads end with the test process.
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let client = client.unwrap();
                let server = TcpStream::connect((target.0.as_str(), target.1)).unwrap();
                let number = count.fetch_add(1, Ordering::SeqCst);
                let silenced = Arc::new(AtomicBool::new(false));
                for (from, to, request) in [
                    (
                        client.try_clone().unwrap(),
                        server.try_clone().unwrap(),
                        true,
                    ),
                    (server, client, false),
                ] {
                    let (frozen, rewrite) = (Arc::clone(&frozen), Arc::clone(&rewrite));
                    let (commit, silenced) = (Arc::clone(&commit_state), Arc::clone(&silenced));
                    std::thread::spawn(move || {
                        let (mut from, mut to) = (from, to);
                        let mut buffer = [0; 8192];
                        while let Ok(n @ 1..) = from.read(&mut buffer) {
                            while number < frozen.load(Ordering::SeqCst) {
                                std::thread::park(); // swallowed, with the connection open
                            }
                            let mut rewrite = rewrite.lock().unwrap();
                            if let Some((old, new)) = rewrite.filter(|_| request) {
                                let at = buffer[..n].windows(old.len()).position(|w| w == old);
                                if let Some(at) = at {
                                    buffer[at..at + old.len()].copy_from_slice(new);
                                    *rewrite = None;
                                }
                            }
                            drop(rewrite);
                            let state = commit.load(Ordering::SeqCst);
                            let commits = || buffer[..n].windows(6).any(|w| w == b"COMMIT");
                            if request && matches!(state, LOSE_REQUEST | LOSE_ANSWER) && commits() {
                                silenced.store(true, Ordering::SeqCst);
                                if state == LOSE_ANSWER {
                                    to.write_all(&buffer[..n]).unwrap();
                                    // The answer means that the commit is done.
                                    while silenced.load(Ordering::SeqCst) {
                                        std::thread::sleep(Duration::from_millis(1));
                                    }
                                }
                                commit.store(LOST, Ordering::SeqCst);
                                let _ = from.shutdown(std::net::Shutdown::Both);
                                break;
                            }
                            if !request && silenced.swap(false, Ordering::SeqCst) {
                                break;
                            }
                            if to.write_all(&buffer[..n]).is_err() {
                                break;
                            }
                        }
                        let _ = to.shutdown(std::net::Shutdown::Both);
                    });
                }
            }
        });
        Proxy {
            port,
            frozen_below,
            accepted,
            commit,
        }
    }

    /// `target`, but through this proxy.
    pub fn config(&self, target: &DbConfig) -> DbConfig {
        let mut config = target.clone();
        config.host = "127.0.0.1".into();
        config.port = self.port;
        config
    }

    /// Cut the connection at the next COMMIT, before or after the server carried it out.
    pub fn lose_next_commit(&self, stored: bool) {
        let state = if stored { LOSE_ANSWER } else { LOSE_REQUEST };
        self.commit.store(state, Ordering::SeqCst);
    }

    pub fn lost_a_commit(&self) -> bool {
        self.commit.load(Ordering::SeqCst) == LOST
    }

    /// Existing connections go silent without closing; new ones work.
    pub fn freeze(&self) {
        let count = self.accepted.load(Ordering::SeqCst);
        self.frozen_below.store(count, Ordering::SeqCst);
    }
}
