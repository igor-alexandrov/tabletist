//! PostgreSQL, MySQL and MariaDB in rootless Podman containers, each with
//! the Bookshop and a role that may only select, read through a profile,
//! in the clear to 127.0.0.1 and with verify-full against a test CA.
//! Images are never pulled: where Podman, openssl or an image is missing,
//! the test says it was skipped, or fails where the standalone tests are
//! required. Containers are disposable and named for the test.

use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::PROGRAM;
use crate::jail::*;

/// A container of the test's, removed when dropped.
struct Container {
    name: String,
    port: u16,
}

impl Drop for Container {
    fn drop(&mut self) {
        let _ = Command::new("podman")
            .args(["rm", "-f", "-t", "0", &self.name])
            .output();
    }
}

/// Why `image` cannot be run here, where it cannot.
fn missing(image: &str) -> Option<String> {
    match Command::new("podman")
        .args(["image", "exists", image])
        .status()
    {
        Ok(status) if status.success() => None,
        Ok(_) => Some(format!(
            "{image} is not in Podman's store (images are never pulled)"
        )),
        Err(error) => Some(format!("podman could not run: {error}")),
    }
}

impl Container {
    fn start(image: &str, inner: u16, env: &[&str], options: &[String], extra: &[&str]) -> Self {
        let name = format!(
            "tabletist-standalone-{}-{}",
            std::process::id(),
            image.replace([':', '/', '.'], "-")
        );
        let mut command = Command::new("podman");
        command.args(["run", "-d", "--rm", "--pull=never", "--name", &name]);
        command.args(["-p", &format!("127.0.0.1::{inner}")]);
        for pair in env {
            command.args(["-e", pair]);
        }
        command.args(options).arg(image).args(extra);
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let port = Command::new("podman")
            .args(["port", &name, &inner.to_string()])
            .output()
            .unwrap();
        let port = String::from_utf8_lossy(&port.stdout);
        let port = port
            .lines()
            .next()
            .and_then(|line| line.rsplit(':').next())
            .and_then(|port| port.trim().parse().ok())
            .expect("the container's port");
        Self { name, port }
    }

    /// Runs `program` in the container with `stdin`.
    fn exec(&self, program: &[&str], stdin: &str) -> Output {
        let mut child = Command::new("podman")
            .args(["exec", "-i", &self.name])
            .args(program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    /// Waits until `program` succeeds in the container.
    fn ready(&self, program: &[&str]) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            if self.exec(program, "").status.success() {
                return;
            }
            assert!(Instant::now() < deadline, "{} did not start", self.name);
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    fn must(&self, program: &[&str], stdin: &str) {
        let output = self.exec(program, stdin);
        assert!(output.status.success(), "{output:?}");
    }
}

/// A jail with the profile `server` serving `engine` at `port` as
/// `tabletist_ci`, its password file holding the sentinel.
fn jail_for(engine: &str, port: u16, tls: &str) -> Jail {
    let mut jail = Jail::new();
    jail.profile(
        "server",
        &format!(
            r#"version = 1
allowed_uids = [{UID}]

[connections.db]
engine = "{engine}"
host = "127.0.0.1"
port = {port}
database = "bookshop"
user = "tabletist_ci"
password_file = "/etc/tabletist/standalone/secrets/db"
{tls}
access = "read"
rows = 50
timeout_secs = 2
hidden = ["customers"]
masked = ["orders.email"]
"#
        ),
    );
    jail.put("/etc/tabletist/standalone/secrets/db", SENTINEL, 0o640);
    jail.as_root("chgrp 1000 \"$JAIL/etc/tabletist/standalone/secrets/db\"");
    jail.audit("server");
    jail
}

/// What every engine answers alike: reads, limits, hidden and masked,
/// no writes, a timeout, and a password that is never said.
fn reads_of(jail: &Jail, slow: &str) {
    let ask = |rest: &[&str]| -> Output {
        let mut all = vec!["--profile", "server"];
        all.extend_from_slice(rest);
        jail.run(PROGRAM, &all)
    };
    let counted = json(&ask(&[
        "query",
        "db",
        "SELECT count(*) AS n FROM books",
        "--format",
        "json",
    ]));
    assert_eq!(
        counted["rows"][0][0].to_string().trim_matches('"'),
        "12",
        "{counted}"
    );
    let limited = json(&ask(&[
        "query",
        "db",
        "SELECT id FROM order_items",
        "--limit",
        "1000",
        "--format",
        "json",
    ]));
    assert!(limited["rows"].as_array().unwrap().len() <= 50, "{limited}");
    let masked = json(&ask(&[
        "query",
        "db",
        "SELECT email FROM orders ORDER BY id LIMIT 1",
        "--format",
        "json",
    ]));
    assert_eq!(masked["rows"][0][0], "•••", "{masked}");
    let hidden = ask(&["query", "db", "SELECT * FROM customers", "--format", "json"]);
    assert_eq!(refused(&hidden), (Some(5), "table_hidden".into()));
    let tables = json(&ask(&["tables", "db", "--format", "json"]));
    assert!(!tables.to_string().contains("customers"), "{tables}");
    for write in [
        "DELETE FROM order_items",
        "UPDATE books SET price = 0",
        "CREATE TABLE intruder (id int)",
    ] {
        let output = ask(&["query", "db", write, "--format", "json"]);
        assert!(!output.status.success(), "{write}: {output:?}");
    }
    let counted = json(&ask(&[
        "query",
        "db",
        "SELECT count(*) AS n FROM order_items",
        "--format",
        "json",
    ]));
    assert_ne!(
        counted["rows"][0][0].to_string().trim_matches('"'),
        "0",
        "{counted}"
    );
    let started = Instant::now();
    let timeout = ask(&["query", "db", slow, "--format", "json"]);
    assert_eq!(
        refused(&timeout),
        (Some(7), "timeout".into()),
        "{timeout:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(30));
    let logged = jail.logged("server");
    // Ten asks.
    assert_eq!(logged.len(), 10);
}

/// A wrong password and a missing password file: unavailable, and the
/// sentinel is in no answer, no message and no log.
fn refusals_of(jail: &Jail) {
    let secret = "$JAIL/etc/tabletist/standalone/secrets/db";
    jail.as_root(&format!("printf '%s' 'not-{SENTINEL}' > {secret}"));
    let wrong = jail.run(
        PROGRAM,
        &args("server", &["tables", "db", "--format", "json"]),
    );
    assert_eq!(
        refused(&wrong),
        (Some(9), "connection_unavailable".into()),
        "{wrong:?}"
    );
    jail.as_root(&format!("rm {secret}"));
    let gone = jail.run(
        PROGRAM,
        &args("server", &["tables", "db", "--format", "json"]),
    );
    assert_eq!(
        refused(&gone),
        (Some(9), "connection_unavailable".into()),
        "{gone:?}"
    );
    // `logged` checks the log's bytes for the sentinel; no driver's
    // words are said or kept either.
    let logged = jail.logged("server");
    assert!(!logged.is_empty());
    let kept = format!("{logged:?}");
    for said in [
        String::from_utf8_lossy(&wrong.stderr),
        String::from_utf8_lossy(&gone.stderr),
        kept.into(),
    ] {
        for driver in [
            "authentication failed",
            "Access denied",
            "SQLSTATE",
            "28P01",
        ] {
            assert!(!said.contains(driver), "{driver}: {said}");
        }
    }
}

fn select_only(sql_admin: &Container, program: &[&str], grants: &str) {
    sql_admin.must(program, grants);
}

#[test]
fn postgres_is_read_through_a_profile_and_only_read() {
    jailed!();
    if let Some(why) = missing("docker.io/library/postgres:17") {
        skipped("postgres", &why);
        return;
    }
    let server = Container::start(
        "docker.io/library/postgres:17",
        5432,
        &["POSTGRES_PASSWORD=admin-only-in-the-container"],
        &[],
        &[],
    );
    let psql = [
        "psql",
        "-h",
        "127.0.0.1",
        "-U",
        "postgres",
        "-v",
        "ON_ERROR_STOP=1",
        "-q",
    ];
    server.ready(&[
        "psql",
        "-h",
        "127.0.0.1",
        "-U",
        "postgres",
        "-c",
        "SELECT 1",
    ]);
    server.must(&psql, "CREATE DATABASE bookshop;");
    let mut bookshop = psql.to_vec();
    bookshop.extend(["-d", "bookshop"]);
    server.must(&bookshop, tabletist_db::fixtures::BOOKSHOP_POSTGRES_SQL);
    select_only(
        &server,
        &bookshop,
        &format!(
            "CREATE ROLE tabletist_ci LOGIN PASSWORD '{SENTINEL}';
             GRANT CONNECT ON DATABASE bookshop TO tabletist_ci;
             GRANT USAGE ON SCHEMA public TO tabletist_ci;
             GRANT SELECT ON ALL TABLES IN SCHEMA public TO tabletist_ci;"
        ),
    );
    let jail = jail_for("postgres", server.port, "tls = \"disable\"");
    reads_of(&jail, &slow_sql());
    // Verify-full with the test's CA, before the server offers TLS: it
    // does not fall back to plain.
    let certs = test_ca();
    let tls = jail_for(
        "postgres",
        server.port,
        "ca_file = \"/etc/tabletist/standalone/ca.pem\"",
    );
    tls.put(
        "/etc/tabletist/standalone/ca.pem",
        std::fs::read(certs.path().join("ca.pem")).unwrap(),
        0o644,
    );
    assert_eq!(
        refused(&tls.run(
            PROGRAM,
            &args("server", &["tables", "db", "--format", "json"])
        )),
        (Some(9), "connection_unavailable".into())
    );
    for name in ["server.crt", "server.key"] {
        let copied = Command::new("podman")
            .args(["cp"])
            .arg(certs.path().join(name))
            .arg(format!("{}:/var/lib/postgresql/{name}", server.name))
            .status()
            .unwrap();
        assert!(copied.success());
    }
    server.must(
        &["sh", "-c", "chown postgres:postgres /var/lib/postgresql/server.* && chmod 600 /var/lib/postgresql/server.key"],
        "",
    );
    server.must(
        &psql,
        "ALTER SYSTEM SET ssl_cert_file = '/var/lib/postgresql/server.crt';
         ALTER SYSTEM SET ssl_key_file = '/var/lib/postgresql/server.key';
         ALTER SYSTEM SET ssl = on;
         SELECT pg_reload_conf();",
    );
    std::thread::sleep(Duration::from_secs(1));
    verify_full(&certs, "postgres", server.port);
    refusals_of(&jail);
}

/// A CA of the test's and a server certificate it signed for 127.0.0.1,
/// and another CA that signed nothing here. The folder and the key are
/// readable by the container's server user: test material only.
fn test_ca() -> tempfile::TempDir {
    let certs = tempfile::tempdir().unwrap();
    let made = Command::new("sh")
        .current_dir(certs.path())
        .args(["-c", r#"set -e
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=tabletist-test-ca -keyout ca.key -out ca.pem 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj /CN=127.0.0.1 -keyout server.key -out server.csr 2>/dev/null
printf 'subjectAltName=IP:127.0.0.1\n' > san.ext
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 1 -extfile san.ext -out server.crt 2>/dev/null
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=another-ca -keyout other.key -out other.pem 2>/dev/null
chmod 644 ca.pem server.crt server.key other.pem
chmod 755 .
"#])
        .status();
    assert!(
        made.is_ok_and(|status| status.success()),
        "openssl could not make the test CA"
    );
    certs
}

/// Verify-full to the server at `port`, whose certificate the test's CA
/// signed: answered with that CA alone; refused, at the call, with another
/// CA or a file that is no certificate, while the profile stays served.
fn verify_full(certs: &tempfile::TempDir, engine: &str, port: u16) {
    let tls = jail_for(
        engine,
        port,
        "ca_file = \"/etc/tabletist/standalone/ca.pem\"",
    );
    let ask = args(
        "server",
        &[
            "query",
            "db",
            "SELECT count(*) AS n FROM books",
            "--format",
            "json",
        ],
    );
    tls.put(
        "/etc/tabletist/standalone/ca.pem",
        std::fs::read(certs.path().join("ca.pem")).unwrap(),
        0o644,
    );
    let secured = json(&tls.run(PROGRAM, &ask));
    assert_eq!(
        secured["rows"][0][0].to_string().trim_matches('"'),
        "12",
        "{engine}: {secured}"
    );
    tls.put(
        "/etc/tabletist/standalone/ca.pem",
        std::fs::read(certs.path().join("other.pem")).unwrap(),
        0o644,
    );
    assert_eq!(
        refused(&tls.run(PROGRAM, &ask)),
        (Some(9), "connection_unavailable".into()),
        "{engine}: another CA"
    );
    tls.put(
        "/etc/tabletist/standalone/ca.pem",
        "not a certificate",
        0o644,
    );
    assert_eq!(
        refused(&tls.run(PROGRAM, &ask)),
        (Some(9), "connection_unavailable".into()),
        "{engine}: no certificate"
    );
    let connections = json(&tls.run(
        PROGRAM,
        &args("server", &["connections", "--format", "json"]),
    ));
    assert_eq!(
        connections["connections"][0]["name"], "db",
        "{engine}: the profile is still served"
    );
}

fn mysql_like(image: &str, client: &str, env: &[&str], root_password: &str) {
    if let Some(why) = missing(image) {
        skipped(image, &why);
        return;
    }
    let certs = test_ca();
    let mount = format!("{}:/certs:ro", certs.path().display());
    let server = Container::start(
        image,
        3306,
        env,
        &["-v".into(), mount],
        &[
            "--ssl-ca=/certs/ca.pem",
            "--ssl-cert=/certs/server.crt",
            "--ssl-key=/certs/server.key",
        ],
    );
    let password = format!("-p{root_password}");
    let admin = [client, "-h", "127.0.0.1", "-uroot", password.as_str()];
    let mut ping = admin.to_vec();
    ping.extend(["-e", "SELECT 1"]);
    server.ready(&ping);
    let mut bookshop = admin.to_vec();
    bookshop.extend(["-D", "bookshop"]);
    server.must(&bookshop, tabletist_db::fixtures::BOOKSHOP_MYSQL_SQL);
    select_only(
        &server,
        &admin,
        &format!(
            "CREATE USER 'tabletist_ci'@'%' IDENTIFIED BY '{SENTINEL}';
             GRANT SELECT ON bookshop.* TO 'tabletist_ci'@'%';"
        ),
    );
    let jail = jail_for("mysql", server.port, "tls = \"disable\"");
    reads_of(&jail, &slow_sql());
    verify_full(&certs, "mysql", server.port);
    refusals_of(&jail);
}

#[test]
fn mysql_is_read_through_a_profile_and_only_read() {
    jailed!();
    mysql_like(
        "docker.io/library/mysql:8.4",
        "mysql",
        &[
            "MYSQL_ROOT_PASSWORD=admin-only-in-the-container",
            "MYSQL_DATABASE=bookshop",
        ],
        "admin-only-in-the-container",
    );
}

#[test]
fn mariadb_is_read_through_a_profile_and_only_read() {
    jailed!();
    mysql_like(
        "docker.io/library/mariadb:11.4",
        "mariadb",
        &[
            "MARIADB_ROOT_PASSWORD=admin-only-in-the-container",
            "MARIADB_DATABASE=bookshop",
        ],
        "admin-only-in-the-container",
    );
}
