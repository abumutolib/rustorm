//! Certificate verification against a server that only accepts TLS.
mod common;
use common::Cluster;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustorm::prelude::*;

struct Authority {
    pem: String,
    issuer: Issuer<'static, KeyPair>,
}

impl Authority {
    fn new(name: &str) -> Self {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.distinguished_name.push(DnType::CommonName, name);
        let key = KeyPair::generate().unwrap();
        let pem = params.self_signed(&key).unwrap().pem();
        Authority {
            pem,
            issuer: Issuer::new(params, key),
        }
    }

    fn issue(&self, name: &str, expired: bool) -> (String, String) {
        let mut params = CertificateParams::new(vec![name.to_string()]).unwrap();
        params.distinguished_name.push(DnType::CommonName, name);
        if expired {
            params.not_before = rcgen::date_time_ymd(2001, 1, 1);
            params.not_after = rcgen::date_time_ymd(2002, 1, 1);
        }
        let key = KeyPair::generate().unwrap();
        (
            params.signed_by(&key, &self.issuer).unwrap().pem(),
            key.serialize_pem(),
        )
    }
}

fn server(name: &str, ca: &Authority, cert: (String, String), auth: &str) -> Cluster {
    Cluster::start(name, |dir| {
        std::fs::write(dir.join("server.crt"), &cert.0).unwrap();
        std::fs::write(dir.join("server.key"), &cert.1).unwrap();
        std::fs::write(dir.join("ca.crt"), &ca.pem).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let key = dir.join("server.key");
            std::fs::set_permissions(key, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        std::fs::write(
            dir.join("pg_hba.conf"),
            format!("hostssl all all 127.0.0.1/32 {auth}\n"),
        )
        .unwrap();
        "ssl = on\nssl_cert_file = 'server.crt'\nssl_key_file = 'server.key'\nssl_ca_file = 'ca.crt'".into()
    })
}

/// Connect with both providers and require the same result kind.
fn connect(config: &DbConfig) -> Result<(), ErrorKind> {
    let encrypted = "SELECT 1 / ssl::int FROM pg_stat_ssl WHERE pid = pg_backend_pid()";
    let blocking = DbContext::connect_with(config)
        .and_then(|mut db| db.raw_execute(encrypted, &[]))
        .map(|_| ());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let native = runtime.block_on(async {
        let mut db = AsyncDbContext::connect_with(config).await?;
        db.raw_execute(encrypted, &[]).await.map(|_| ())
    });
    let (blocking, native) = (blocking.map_err(|e| e.kind()), native.map_err(|e| e.kind()));
    assert_eq!(blocking, native, "providers disagree");
    native
}

fn with(config: &DbConfig, tls: TlsConfig) -> DbConfig {
    config.clone().tls(TlsMode::Require(tls))
}

#[test]
#[ignore = "needs RUSTORM_TEST_PG_BIN"]
fn valid_unknown_and_missing_tls() {
    let ca = Authority::new("ca");
    let good = server("tls_good", &ca, ca.issue("127.0.0.1", false), "trust");
    let trusted = TlsConfig::with_ca_pem(ca.pem.as_bytes()).unwrap();
    assert_eq!(connect(&with(&good.config, trusted)), Ok(()));

    let other = Authority::new("other");
    let wrong = TlsConfig::with_ca_pem(other.pem.as_bytes()).unwrap();
    assert_eq!(connect(&with(&good.config, wrong)), Err(ErrorKind::Tls));
    // The public roots do not contain a private authority.
    assert_eq!(
        connect(&with(&good.config, TlsConfig::system_roots().unwrap())),
        Err(ErrorKind::Tls)
    );
    // The server insists on TLS and the client was told not to use it.
    assert_eq!(connect(&good.config), Err(ErrorKind::Authentication));

    let path = std::env::temp_dir().join(format!("rustorm_test_ca_{}.pem", std::process::id()));
    std::fs::write(&path, &ca.pem).unwrap();
    let c = &good.config;
    let from_string = DbConfig::from_connection_string(&format!(
        "Host={};Port={};Database={};Username={};SslMode=VerifyFull;RootCertificate='{}'",
        c.host,
        c.port,
        c.database,
        c.username,
        path.display()
    ))
    .unwrap();
    assert_eq!(connect(&from_string), Ok(()));
    std::fs::remove_file(path).unwrap();
}

#[test]
#[ignore = "needs RUSTORM_TEST_PG_BIN"]
fn wrong_host_and_expired_certificates_are_refused() {
    let ca = Authority::new("ca");
    let trusted = || TlsConfig::with_ca_pem(ca.pem.as_bytes()).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| {
            let cert = ca.issue("db.example.com", false);
            let mismatch = server("tls_host", &ca, cert, "trust");
            assert_eq!(
                connect(&with(&mismatch.config, trusted())),
                Err(ErrorKind::Tls)
            );
        });
        s.spawn(|| {
            let expired = server("tls_expired", &ca, ca.issue("127.0.0.1", true), "trust");
            assert_eq!(
                connect(&with(&expired.config, trusted())),
                Err(ErrorKind::Tls)
            );
        });
    });
}

#[test]
#[ignore = "needs RUSTORM_TEST_PG_BIN"]
fn client_certificates_authenticate() {
    let ca = Authority::new("ca");
    let cluster = server("tls_client", &ca, ca.issue("127.0.0.1", false), "cert");
    let trusted = || TlsConfig::with_ca_pem(ca.pem.as_bytes()).unwrap();
    let identity = |(cert, key): (String, String)| {
        trusted()
            .client_identity(cert.as_bytes(), key.as_bytes())
            .unwrap()
    };
    // The certificate's common name must be the database user.
    let good = identity(ca.issue("rustorm_test", false));
    assert_eq!(connect(&with(&cluster.config, good)), Ok(()));
    assert!(connect(&with(&cluster.config, trusted())).is_err());
    assert!(connect(&with(&cluster.config, identity(ca.issue("someone", false)))).is_err());
}

#[test]
#[ignore = "needs RUSTORM_TEST_SERVER"]
fn a_plaintext_server_is_not_accepted_when_tls_is_required() {
    let config = common::server();
    let tls = TlsConfig::with_ca_pem(Authority::new("ca").pem.as_bytes()).unwrap();
    assert_eq!(connect(&with(&config, tls)), Err(ErrorKind::Tls));
}

#[test]
fn key_material_is_validated_and_not_printed() {
    let ca = Authority::new("ca");
    let (cert, key) = ca.issue("x", false);
    let tls = TlsConfig::with_ca_pem(ca.pem.as_bytes()).unwrap();
    assert!(tls
        .clone()
        .client_identity(cert.as_bytes(), b"garbage")
        .is_err());
    assert!(TlsConfig::with_ca_pem(b"garbage").is_err());
    let tls = tls
        .client_identity(cert.as_bytes(), key.as_bytes())
        .unwrap();
    let text = format!("{tls:?}");
    assert!(
        text.contains("client_identity: true") && !text.contains("PRIVATE"),
        "{text}"
    );
}
