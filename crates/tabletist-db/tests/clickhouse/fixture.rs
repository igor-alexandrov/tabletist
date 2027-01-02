//! The compose file's disposable server, the only one a test may change:
//! for the tests over the public interface and for the crate's own, which
//! each give their names for it (`super`).

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{Endpoint, Login, Session, TlsMode, Value, ca_file};

/// Where the tests' URLs lead when they lead to the compose file's own
/// server: this machine, with its public login. Which of its ports compose
/// published it on is the URL's to say, for two projects may run one each.
fn published(variable: &str, scheme: &str) -> Option<u16> {
    let given = std::env::var(variable).ok()?;
    let port = url::Url::parse(&given).ok()?.port()?;
    (given == format!("{scheme}://tabletist:tabletist@localhost:{port}/tabletist")).then_some(port)
}

/// The port of the compose server's plain HTTP.
pub fn fixture_port() -> Option<u16> {
    published("TABLETIST_TEST_CLICKHOUSE_URL", "http")
}

/// Held by the one test that changes the compose server: a database made
/// for one would pass for someone's to another.
static CHANGES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The compose server, proven, to make users and tables on.
pub struct Fixture {
    port: u16,
    _alone: tokio::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    /// [`Fixture::found`], which CI may not go without: with
    /// `TABLETIST_TEST_CLICKHOUSE_STRICT=1` a server that is not it fails
    /// the test, and elsewhere the test is skipped.
    pub async fn proven() -> Option<Self> {
        let found = Self::found().await;
        let strict = std::env::var("TABLETIST_TEST_CLICKHOUSE_STRICT").as_deref() == Ok("1");
        assert!(
            found.is_some() || !strict,
            "the server is not the compose file's own, or holds a database of someone's"
        );
        found
    }

    /// `None` wherever the tests' URL leads but there, or where what
    /// answers there is not the compose server: one that serves the
    /// certificate made for it on its HTTPS port, says the same
    /// `serverUUID()` on both, and has its settings, its user and no
    /// database of anyone's.
    async fn found() -> Option<Self> {
        let http = fixture_port()?;
        let https = published("TABLETIST_TEST_CLICKHOUSE_HTTPS_URL", "https")?;
        let alone = CHANGES.lock().await;
        let mut answers = Vec::new();
        for (port, tls) in [(http, TlsMode::Disable), (https, TlsMode::VerifyFull)] {
            let endpoint = Endpoint {
                // Where compose publishes it, and nowhere a name leads.
                host: "127.0.0.1".into(),
                port,
                via: None,
                tls,
                ca_file: (tls == TlsMode::VerifyFull).then(ca_file),
            };
            let login = Login {
                user: "tabletist".into(),
                password: "tabletist".into(),
                database: "tabletist".into(),
            };
            let asked = tokio::time::timeout(Duration::from_secs(10), async {
                let session = Session::connect(endpoint, login).await?;
                session
                    .select_page(
                        "SELECT toString(serverUUID()), currentUser(), currentDatabase(), \
                         toString(getSetting('http_receive_timeout')), \
                         (SELECT toString(count()) FROM system.databases WHERE lower(name) \
                          NOT IN ('tabletist', 'default', 'system', 'information_schema'))",
                        1,
                    )
                    .await
            })
            .await;
            let mut page = asked.ok()?.ok()?;
            answers.push(page.rows.pop()?);
        }
        let text = |text: &str| Value::Text(text.into());
        let is_it = answers[0] == answers[1]
            && answers[0][1..] == [text("tabletist"), text("tabletist"), text("5"), text("0")];
        is_it.then_some(Self {
            port: http,
            _alone: alone,
        })
    }

    /// Runs `sql` there, over a request of its own: a session only reads.
    /// A failure says no more than that, for what was sent and what came
    /// back hold names and passwords.
    pub async fn administer(&self, sql: &str) -> Result<(), &'static str> {
        let request = format!(
            "POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             X-ClickHouse-User: tabletist\r\nX-ClickHouse-Key: tabletist\r\n\
             Content-Length: {}\r\n\r\n{sql}",
            sql.len()
        );
        let answered = tokio::time::timeout(Duration::from_secs(10), async {
            let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", self.port)).await?;
            socket.write_all(request.as_bytes()).await?;
            let mut start = [0; 12];
            socket.read_exact(&mut start).await?;
            Ok::<_, std::io::Error>(start)
        })
        .await;
        match answered {
            Ok(Ok(start)) if &start == b"HTTP/1.1 200" => Ok(()),
            Ok(Ok(_)) => Err("the fixture refused a statement"),
            Ok(Err(_)) => Err("the fixture could not be asked"),
            Err(_) => Err("the fixture did not answer in time"),
        }
    }
}
