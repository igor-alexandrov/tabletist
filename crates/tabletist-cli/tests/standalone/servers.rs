//! PostgreSQL, MySQL and MariaDB in rootless Podman containers, each with
//! the Bookshop and a role that may only select, read through a profile,
//! in the clear to 127.0.0.1 and with verify-full against a test CA.
//! Images are never pulled: where Podman, openssl or an image is missing,
//! the test says it was skipped, or fails where the standalone tests are
//! required. Containers are disposable and named for the test, and kept
//! until the test drops them, so one that stopped can say why.

use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::PROGRAM;
use crate::jail::*;

/// A container of the test's, removed when dropped. Held only once
/// `podman run` has made it, and named to Podman by the id that run gave,
/// so a drop never removes a container that is not this test's.
struct Container {
    name: String,
    id: String,
    port: u16,
    /// The values of its environment, which a diagnostic never says.
    secrets: Vec<String>,
}

impl Drop for Container {
    fn drop(&mut self) {
        let _ = Command::new("podman")
            // `-v`: the image's anonymous volumes (MySQL's and MariaDB's
            // /var/lib/mysql) go with it, not left in Podman's store.
            .args(["rm", "-f", "-v", "-t", "0", &self.id])
            .output();
    }
}

/// `text` with each of `secrets`, and the test role's password, replaced:
/// what a container's diagnostic may say.
fn redacted(text: &[u8], secrets: &[String]) -> String {
    let mut text = String::from_utf8_lossy(text).into_owned();
    for secret in secrets.iter().map(String::as_str).chain([SENTINEL]) {
        text = text.replace(secret, "•••");
    }
    text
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
        // No `--rm`: a server that exits keeps its state and its log for
        // `why_not`, and `drop` removes it.
        command.args(["run", "-d", "--pull=never", "--name", &name]);
        command.args(["-p", &format!("127.0.0.1::{inner}")]);
        for pair in env {
            command.args(["-e", pair]);
        }
        command.args(options).arg(image).args(extra);
        let output = command.output().unwrap();
        let secrets: Vec<String> = env
            .iter()
            .filter_map(|pair| pair.split_once('=').map(|(_, value)| value))
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect();
        // Not made: nothing of ours to remove, and a container that has
        // the name already is someone else's.
        assert!(
            output.status.success(),
            "podman run: {} {}",
            output.status,
            redacted(&output.stderr, &secrets).trim()
        );
        let mut container = Self {
            name,
            id: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            port: 0,
            secrets,
        };
        assert!(!container.id.is_empty(), "podman run gave no id");
        let said = Command::new("podman")
            .args(["port", &container.id, &inner.to_string()])
            .output()
            .unwrap();
        let port = String::from_utf8_lossy(&said.stdout)
            .lines()
            .next()
            .and_then(|line| line.rsplit(':').next())
            .and_then(|port| port.trim().parse().ok());
        match port {
            Some(port) => container.port = port,
            None => panic!(
                "{} has no port for {inner}: {}\n{}",
                container.name,
                container.redacted(&said.stderr).trim(),
                container.why_not(None)
            ),
        }
        container
    }

    fn redacted(&self, text: &[u8]) -> String {
        redacted(text, &self.secrets)
    }

    /// Whether Podman says the container is still running.
    fn running(&self) -> bool {
        Command::new("podman")
            .args(["inspect", "--format", "{{.State.Running}}", &self.id])
            .output()
            .is_ok_and(|output| output.stdout.trim_ascii() == b"true")
    }

    /// What can be told of a container that is not ready: its state, the
    /// end of its log, the last probe's words and the space left where
    /// Podman keeps its storage, each redacted.
    fn why_not(&self, probe: Option<&Output>) -> String {
        let podman = |args: &[&str]| {
            Command::new("podman")
                .args(args)
                .output()
                .map(|output| {
                    let mut said = output.stdout;
                    said.extend_from_slice(&output.stderr);
                    self.redacted(&said)
                })
                .unwrap_or_else(|error| format!("podman could not run: {error}"))
        };
        let state = podman(&[
            "inspect",
            "--format",
            "status={{.State.Status}} exit={{.State.ExitCode}} \
             oom_killed={{.State.OOMKilled}} error={{.State.Error}}",
            &self.id,
        ]);
        let log = podman(&["logs", "--tail", "60", &self.id]);
        let root = podman(&["info", "--format", "{{.Store.GraphRoot}}"]);
        let space = Command::new("df")
            .args(["-Pk", root.trim()])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();
        let probe = probe.map_or_else(
            || "none".to_owned(),
            |probe| format!("{} {}", probe.status, self.redacted(&probe.stderr).trim()),
        );
        format!(
            "state: {}\nlast probe: {probe}\nspace:\n{space}log:\n{log}",
            state.trim(),
        )
    }

    /// Runs `program` in the container with `stdin`.
    fn exec(&self, program: &[&str], stdin: &str) -> Output {
        let mut child = Command::new("podman")
            .args(["exec", "-i", &self.id])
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

    /// Waits until `program` succeeds in the container; fails at once,
    /// saying why, where the container has stopped.
    fn ready(&self, program: &[&str]) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let probe = self.exec(program, "");
            if probe.status.success() {
                return;
            }
            let stopped = !self.running();
            // MySQL's 2061: the server is up but set up no TLS, so the
            // root account's caching_sha2_password is refused for good.
            let untls = String::from_utf8_lossy(&probe.stderr).contains("ERROR 2061");
            assert!(
                !stopped && !untls && Instant::now() < deadline,
                "{} did not start ({}):\n{}",
                self.name,
                if stopped {
                    "it stopped"
                } else if untls {
                    "it is up without TLS"
                } else {
                    "not ready in 120 s"
                },
                self.why_not(Some(&probe))
            );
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
            .arg(format!("{}:/var/lib/postgresql/{name}", server.id))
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
    the_websites_example_runs(&server, &bookshop, &certs);
    refusals_of(&jail);
}

/// The website's standalone page, whose example is run here as written.
const PAGE: &str = include_str!("../../../../docs/src/content/docs/standalone-command-line.md");

/// The first fenced block of `language` in the page that holds `marker`.
fn block(language: &str, marker: &str) -> &'static str {
    PAGE.split(&format!("```{language}\n"))
        .skip(1)
        .map(|block| block.split_once("```").unwrap().0)
        .find(|block| block.contains(marker))
        .unwrap_or_else(|| panic!("no {language} block with {marker}"))
}

/// The words of a shell line, single and double quotes taken off; what
/// it writes to is left off.
fn shell_words(line: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quote = None;
    for character in line.chars() {
        match (quote, character) {
            (None, '\'' | '"') => quote = Some(character),
            (Some(open), _) if character == open => quote = None,
            (None, ' ') => words.push(String::new()),
            (None, '>') => break,
            (_, character) => words.last_mut().unwrap().push(character),
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// The website's profile, role grant and permissions, laid out as its
/// operator steps say, with the test's server, CA and uid in place of the
/// page's host, CA file and `id -u ci`: every standalone example on the
/// page runs, as written, and answers. `monthly_revenue` answers the
/// Bookshop's two December orders; the descriptions match the table's
/// shape, so they are sent.
fn the_websites_example_runs(server: &Container, bookshop: &[&str], certs: &tempfile::TempDir) {
    let grants = block("sql", "GRANT SELECT").replace("tabletist_ci", "tabletist_web");
    let grants = grants.replace("'…'", &format!("'{SENTINEL}'"));
    server.must(bookshop, &grants);
    let profile = block("toml", "# /etc/tabletist/standalone/profiles/ci.toml")
        .replace("allowed_uids = [997]", &format!("allowed_uids = [{UID}]"))
        .replace("host = \"db.internal.example\"", "host = \"127.0.0.1\"")
        .replace("port = 5432", &format!("port = {}", server.port))
        .replace("user = \"tabletist_ci\"", "user = \"tabletist_web\"");
    let mut jail = Jail::new();
    jail.profile("ci", &profile);
    jail.put(
        "/etc/tabletist/standalone/ca/bookshop-ca.pem",
        std::fs::read(certs.path().join("ca.pem")).unwrap(),
        0o644,
    );
    // root, the workload's group, 0640, as the page provisions them.
    jail.put(
        "/etc/tabletist/standalone/secrets/bookshop.password",
        SENTINEL,
        0o640,
    );
    jail.bookshop("/srv/tabletist/snapshots/shop.sqlite3");
    std::fs::set_permissions(
        jail.real("/srv/tabletist/snapshots/shop.sqlite3"),
        std::os::unix::fs::PermissionsExt::from_mode(0o640),
    )
    .unwrap();
    jail.as_root(&format!(
        "chgrp {UID} \"$JAIL/etc/tabletist/standalone/secrets/bookshop.password\" \
         \"$JAIL/srv/tabletist/snapshots/shop.sqlite3\""
    ));
    jail.audit("ci");
    let mut ran = 0;
    for line in PAGE.lines() {
        let words = shell_words(line);
        let rest = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["tabletist-cli", ..] => &words[1..],
            ["tabletist", "--standalone", ..] => &words[2..],
            _ => continue,
        };
        if rest.first().map(String::as_str) != Some("--profile") {
            continue;
        }
        let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
        let output = jail.run(PROGRAM, &rest);
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "{line}: {said}");
        assert!(!said.contains(SENTINEL), "{line}: {said}");
        ran += 1;
    }
    assert!(ran >= 11, "{ran}");
    let ask = |rest: &[&str]| json(&jail.run(PROGRAM, &args("ci", rest)));
    let revenue = ask(&[
        "run",
        "bookshop",
        "monthly_revenue",
        "--param",
        "month=2026-12-01",
        "--format",
        "json",
    ]);
    let row: Vec<String> = revenue["rows"][0]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.to_string().trim_matches('"').to_owned())
        .collect();
    assert_eq!(row, ["2", "170.92"], "{revenue}");
    assert_eq!(revenue["columns"][0]["name"], "order_count", "{revenue}");
    let books = ask(&["describe", "bookshop", "public.books", "--format", "json"]).to_string();
    assert!(
        books.contains("One row per title in the catalogue."),
        "{books}"
    );
    assert!(books.contains("List price, in EUR, with VAT"), "{books}");
    let guidance = ask(&["describe", "bookshop", "--guidance", "--format", "json"]).to_string();
    assert!(
        guidance.contains("A book is on sale while in_print is true."),
        "{guidance}"
    );
    let masked = ask(&[
        "query",
        "bookshop",
        "SELECT email FROM orders ORDER BY id LIMIT 1",
        "--format",
        "json",
    ]);
    assert_eq!(masked["rows"][0][0], "•••", "{masked}");
    let titles = ask(&[
        "run",
        "shop",
        "books_by_author",
        "--param",
        "author=Mei Arakawa",
        "--format",
        "json",
    ]);
    assert!(!titles["rows"].as_array().unwrap().is_empty(), "{titles}");
    let doctor = ask(&["doctor", "--format", "json"]);
    assert_eq!(doctor["ready"], true, "{doctor}");
    let _ = jail.logged("ci");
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
    // The test CA under /etc/mysql, which a host's AppArmor profile for
    // mysqld lets it read: rootless Podman leaves the server unconfined
    // by its own profile, so on an Ubuntu host with MySQL installed the
    // host's /usr/sbin/mysqld profile attaches to the container's mysqld
    // by its path, and refuses /certs (errno 13). OpenSSL's default
    // verify paths, which the server loads too, are pointed there for the
    // same reason: the image's own (/etc/pki on Oracle Linux) are refused
    // by that profile, and SSL_CTX_set_default_verify_paths then fails.
    const TLS: &str = "/etc/mysql/tabletist-tls";
    let certs = test_ca();
    let ssl = [
        format!("--ssl-ca={TLS}/ca.pem"),
        format!("--ssl-cert={TLS}/server.crt"),
        format!("--ssl-key={TLS}/server.key"),
    ];
    let server = Container::start(
        image,
        3306,
        env,
        &[
            "-v".into(),
            format!("{}:{TLS}:ro", certs.path().display()),
            "-e".into(),
            format!("SSL_CERT_FILE={TLS}/ca.pem"),
            "-e".into(),
            format!("SSL_CERT_DIR={TLS}"),
        ],
        &ssl.iter().map(String::as_str).collect::<Vec<_>>(),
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

/// A diagnostic never says a container's environment values or the test
/// role's password, wherever they appear in what it quotes.
#[test]
fn a_containers_diagnostic_says_no_secret() {
    let secrets = ["admin-only-in-the-container".into(), "bookshop".into()];
    let said = redacted(
        format!(
            "[Entrypoint]: root password admin-only-in-the-container\n\
             Access denied for 'tabletist_ci' ({SENTINEL}) on bookshop\n"
        )
        .as_bytes(),
        &secrets,
    );
    for secret in ["admin-only-in-the-container", "bookshop", SENTINEL] {
        assert!(!said.contains(secret), "{secret}: {said}");
    }
    assert!(said.contains("[Entrypoint]: root password •••"), "{said}");
}
