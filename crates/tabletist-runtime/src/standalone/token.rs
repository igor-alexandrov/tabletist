//! A publication's token (design §8): `pub_` and the first 32 hex digits of
//! SHA-256 over what it binds, so the same provisioned query has the same
//! token in every process, and any change to its SQL, its contract, its
//! columns, its revision or its connection's target is another token. A
//! pin of the old one then names no publication in force.

use sha2::{Digest, Sha256};

use super::profile::{Provisioned, Query, Target, Tls};

/// What the digest is of, so it can never be taken for another's.
const DOMAIN: &str = "tabletist-standalone-publication-v1";

/// The token of `query`, provisioned on `provisioned` in the profile
/// `profile`, whose CA file's SHA-256 is `ca_digest` where it has one.
pub fn of(
    profile: &str,
    provisioned: &Provisioned,
    ca_digest: Option<&str>,
    query: &Query,
) -> String {
    let target = match &provisioned.target {
        Target::Sqlite { path } => serde_json::json!({
            "engine": "sqlite",
            "path": path.to_string_lossy(),
        }),
        Target::Server {
            driver,
            host,
            port,
            database,
            user,
            password_file,
            tls,
        } => serde_json::json!({
            "engine": match driver {
                tabletist_db::Driver::MySql => "mysql",
                // Postgres; no other engine is provisioned.
                tabletist_db::Driver::Postgres
                | tabletist_db::Driver::Sqlite
                | tabletist_db::Driver::BigQuery
                | tabletist_db::Driver::Files
                | tabletist_db::Driver::Redis => "postgres",
            },
            "host": host,
            "port": port,
            "database": database,
            "user": user,
            "password_file": password_file.as_ref().map(|path| path.to_string_lossy()),
            "tls": match tls {
                Tls::VerifyFull { ca_file } => serde_json::json!({
                    "verify_full": ca_file.to_string_lossy(),
                }),
                Tls::Loopback => serde_json::json!("disable"),
            },
            "ca_sha256": ca_digest,
        }),
    };
    let bound = serde_json::json!({
        "profile": profile,
        "connection": provisioned.key,
        "target": target,
        "query": {
            "name": query.name,
            "revision": query.revision,
            "sql": query.sql,
            "parameters": query.parameters,
            "slots": query.slots,
            "columns": query.columns,
        },
    });
    let mut digest = Sha256::new();
    digest.update(DOMAIN.as_bytes());
    digest.update([0]);
    // serde_json writes an object's keys in order: the same value is the
    // same text.
    digest.update(bound.to_string().as_bytes());
    let hex: String = digest
        .finalize()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("pub_{hex}")
}

/// The SHA-256 of `bytes`, in hex.
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
