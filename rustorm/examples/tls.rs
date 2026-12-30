//! Verified TLS. `RUSTORM_EXAMPLE_CA` names the PEM file of the authority that
//! signed the server certificate; without it, the operating system's roots are used.
mod common;
use rustorm::prelude::*;

fn main() -> OrmResult<()> {
    let tls = match std::env::var_os("RUSTORM_EXAMPLE_CA") {
        Some(path) => TlsConfig::with_ca_file(path)?,
        None => TlsConfig::system_roots()?,
    };
    let config = common::config()?.tls(TlsMode::Require(tls));
    // An unknown authority, a wrong host name or an expired certificate is an error.
    match DbContext::connect_with(&config) {
        Ok(_) => println!("connected over verified TLS"),
        Err(e) if e.kind() == ErrorKind::Tls => println!("refused: {e}"),
        Err(e) => return Err(e),
    }
    Ok(())
}
