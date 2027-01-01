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
        Target::DuckDb { path } => serde_json::json!({
            "engine": "duckdb",
            "path": path.to_string_lossy(),
        }),
        Target::Server {
            engine,
            host,
            port,
            database,
            user,
            password_file,
            tls,
        } => serde_json::json!({
            "engine": engine.label(),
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
    digest.update(canonical(bound).as_bytes());
    let hex: String = digest
        .finalize()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("pub_{hex}")
}

/// `value` as compact JSON with every object's keys sorted, at every
/// depth: the text serde_json writes by default, but not hung on how its
/// map orders keys. That is a Cargo feature (`preserve_order`), unified
/// across a build, so the desktop's graph and `tabletist-cli`'s alone could
/// otherwise hash one publication two ways.
fn canonical(mut value: serde_json::Value) -> String {
    value.sort_all_objects();
    value.to_string()
}

/// The SHA-256 of `bytes`, in hex.
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    /// Keys in any order of insertion, at any depth, come out sorted, and
    /// strings are escaped as serde_json escapes them.
    #[test]
    fn canonical_text_sorts_every_objects_keys() {
        let mut inner = Map::new();
        inner.insert("z\"".into(), json!(1.5));
        inner.insert("a".into(), json!(null));
        let mut outer = Map::new();
        outer.insert("query".into(), json!([Value::Object(inner), "it\n's"]));
        outer.insert("connection".into(), json!({"b": true, "a": -2}));
        assert_eq!(
            super::canonical(Value::Object(outer)),
            r#"{"connection":{"a":-2,"b":true},"query":[{"a":null,"z\"":1.5},"it\n's"]}"#
        );
    }
}
