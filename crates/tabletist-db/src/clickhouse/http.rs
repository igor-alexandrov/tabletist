//! ClickHouse's HTTP interface on the transport the other engines have: a
//! tokio `TcpStream`, wrapped by tokio-rustls with `tls::client_config`,
//! and HTTP/1.1 spoken by ureq-proto, which ureq uses inside.
//!
//! The stream goes to the server, or to an SSH tunnel's local port; TLS
//! checks the server's own name either way. Connections are kept alive,
//! two at most: one runs a statement while the other can cancel it.

use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use ureq_proto::BodyMode;
use ureq_proto::client::state::RecvBody;
use ureq_proto::client::{
    Await100Result, Call, RecvBodyResult, RecvResponseResult, SendRequestResult,
};
use ureq_proto::http::{HeaderMap, Request};

use super::read::server_error;
use crate::{Error, Result, TlsMode, tls};

/// For opening a connection only. Nothing times a read, on purpose: a
/// statement's time is the server's `max_execution_time` and the person's
/// cancel (`KILL QUERY`), which the engine sets in its next phase.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// The most taken as a response's head, with any `1xx` before it, and held
/// as one line of a chunked body's framing (a chunk's size, a trailer):
/// past it, the answer is no HTTP, and reading on would hold all it sends.
const MAX_FRAMING: usize = 64 * 1024;

/// Connections kept for the next request: one runs, one cancels.
const KEPT: usize = 2;

/// Where the server is and how to reach it.
#[derive(Debug, Clone, PartialEq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    /// An SSH tunnel's local port, which stands for `host:port`.
    pub via: Option<u16>,
    pub tls: TlsMode,
    pub ca_file: Option<PathBuf>,
}

/// Who to be on the server. No `Debug`: it holds the password.
#[derive(Clone)]
pub struct Login {
    pub user: String,
    pub password: String,
    /// Empty for the user's default database.
    pub database: String,
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

type Stream = Box<dyn Io>;
type Kept = Arc<Mutex<Vec<Stream>>>;

/// The server's HTTP interface, and the connections kept to it.
pub(crate) struct Http {
    endpoint: Endpoint,
    pub(super) login: Login,
    /// `None` for plain HTTP: `disable`, or a `prefer` the server did not
    /// take up.
    tls: Option<TlsConnector>,
    kept: Kept,
    /// The `serverUUID()` of the server the session was checked on, once it
    /// was.
    pub server: OnceLock<String>,
}

/// A 200 answer: its headers, and its body to read.
pub(crate) struct Answer {
    pub headers: HeaderMap,
    pub body: Body,
}

/// The most read of an answer that is the server's error.
const MAX_ERROR: u64 = 64 * 1024;

/// Why a statement has no answer.
#[derive(Debug)]
pub(crate) struct Failure {
    pub error: Error,
    /// Whether the statement is known to have ended, or never to have been
    /// sent.
    pub ended: bool,
}

/// An error of the connection's, which says nothing of a statement sent on
/// it, or one from before there was any to send it on.
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            ended: !error.is_connection_lost(),
            error,
        }
    }
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        failure.error
    }
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    }
}

/// The longest field of a form that a server takes unless it was told
/// otherwise (`http_max_field_value_size`).
const MAX_FIELD: usize = 128 * 1024;

/// The most values of one statement, and the most bytes of them all: the
/// body is made whole in memory. Ours, and well inside the server's own.
pub(super) const MAX_PARAMS: usize = 2_000;
const MAX_VALUES: usize = 4 * 1024 * 1024;

pub(super) const TOO_LONG: &str = "the filters are longer than one statement takes: at most \
                                   2,000 values, of 128 KiB each and 4 MiB together";

/// A statement and its values as a `multipart/form-data` body.
struct Form {
    content_type: String,
    body: Vec<u8>,
}

impl Form {
    fn of(sql: &str, params: &[Option<&str>]) -> Result<Self> {
        // Before any of it is written again.
        let all: usize = params.iter().flatten().map(|value| value.len()).sum();
        if params.len() > MAX_PARAMS || all > MAX_VALUES || sql.len() > MAX_FIELD {
            return Err(Error::query(TOO_LONG));
        }
        let mut fields = vec![("query".to_owned(), sql.to_owned())];
        for (at, value) in params.iter().enumerate() {
            let value = value.map_or_else(|| "\\N".to_owned(), escaped);
            fields.push((format!("param_p{}", at + 1), value));
        }
        if fields.iter().any(|(_, value)| value.len() > MAX_FIELD) {
            return Err(Error::query(TOO_LONG));
        }
        // What ends a field may stand in none of them.
        let boundary = loop {
            let boundary = super::query_id();
            if !fields.iter().any(|(_, value)| value.contains(&boundary)) {
                break boundary;
            }
        };
        let mut body = Vec::new();
        for (name, value) in fields {
            let head =
                format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n");
            body.extend_from_slice(head.as_bytes());
            body.extend_from_slice(value.as_bytes());
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        Ok(Self {
            content_type: format!("multipart/form-data; boundary={boundary}"),
            body,
        })
    }
}

/// `value` as the server reads a parameter: a field of `TabSeparated`. It
/// would take a tab or a line's end for the field's, and `\N` for NULL.
fn escaped(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\0' => escaped.push_str("\\0"),
            character => escaped.push(character),
        }
    }
    escaped
}

impl Http {
    /// Opens the first connection. Under `prefer` it decides TLS for the
    /// session: a server that answers the handshake with anything but TLS
    /// is spoken to in plain HTTP.
    pub async fn connect(endpoint: Endpoint, login: Login) -> Result<Self> {
        let tls = match endpoint.tls {
            TlsMode::Disable => None,
            mode @ (TlsMode::Prefer
            | TlsMode::Require
            | TlsMode::VerifyCa
            | TlsMode::VerifyFull) => {
                let config = tls::client_config(mode, endpoint.ca_file.as_deref())?;
                Some(TlsConnector::from(Arc::new(config)))
            }
        };
        let mut http = Self {
            endpoint,
            login,
            tls,
            kept: Arc::default(),
            server: OnceLock::new(),
        };
        let stream = match http.open().await {
            Err(Opening::NoTls(_)) if http.endpoint.tls == TlsMode::Prefer => {
                http.tls = None;
                http.open().await.map_err(Opening::into_error)?
            }
            other => other.map_err(Opening::into_error)?,
        };
        http.keep(stream);
        Ok(http)
    }

    /// Opens a connection beside the one there is, for the next requests to
    /// go over the two by turns.
    pub async fn open_another(&self) -> Result<()> {
        self.keep(self.open().await.map_err(Opening::into_error)?);
        Ok(())
    }

    #[cfg(test)]
    pub fn forget_kept(&self) {
        self.kept.lock().unwrap().clear();
    }

    pub fn is_encrypted(&self) -> bool {
        self.tls.is_some()
    }

    /// Sends `sql` with `settings` in the URL. Any status but 200 is the
    /// server's error, read here; one cut short is a `ConnectionLost`. One
    /// longer than [`MAX_ERROR`] is the server's error still, by what was
    /// read of it, and says that its answer did not end.
    ///
    /// It is sent once, on a kept connection or a new one. The server closes
    /// a connection idle past its `keep_alive_timeout`: `take` drops those it
    /// sees closed, but one can close as we write. That is a
    /// `ConnectionLost`, as any later failure is, and it does not say
    /// whether the statement ran: sending it again could run it twice.
    pub async fn post(
        &self,
        sql: &str,
        settings: &[(&str, &str)],
    ) -> std::result::Result<Answer, Failure> {
        self.post_with(sql, &[], settings).await
    }

    /// [`Self::post`] of a statement with the values its `{p1:String}`,
    /// `{p2:String}` and on stand for. They go in the body with it, as a
    /// form's fields: an address is what proxies and servers log. `None` is
    /// a null, which only a `Nullable` slot takes.
    pub async fn post_with(
        &self,
        sql: &str,
        params: &[Option<&str>],
        settings: &[(&str, &str)],
    ) -> std::result::Result<Answer, Failure> {
        let form = match params {
            [] => None,
            _ => Some(Form::of(sql, params)?),
        };
        let (body, content_type) = match &form {
            Some(form) => (form.body.as_slice(), Some(form.content_type.as_str())),
            None => (sql.as_bytes(), None),
        };
        let stream = match self.take() {
            Some(kept) => kept,
            None => self.open().await.map_err(Opening::into_error)?,
        };
        let (status, headers, mut body) =
            self.exchange(stream, body, content_type, settings).await?;
        if status == 200 {
            return Ok(Answer { headers, body });
        }
        let code = headers
            .get("x-clickhouse-exception-code")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut message = Vec::new();
        // A byte past the cap says that there is more.
        (&mut body)
            .take(MAX_ERROR + 1)
            .read_to_end(&mut message)
            .await
            .map_err(lost)?;
        let ended = message.len() as u64 <= MAX_ERROR;
        message.truncate(MAX_ERROR as usize);
        Err(Failure {
            error: server_error(code.as_deref(), &String::from_utf8_lossy(&message)),
            ended,
        })
    }

    async fn exchange(
        &self,
        mut stream: Stream,
        sent_body: &[u8],
        content_type: Option<&str>,
        settings: &[(&str, &str)],
    ) -> Result<(u16, HeaderMap, Body)> {
        let mut request = Request::post(self.uri(settings))
            .header("X-ClickHouse-User", &self.login.user)
            .header("X-ClickHouse-Key", &self.login.password)
            .header("Content-Length", sent_body.len());
        if let Some(content_type) = content_type {
            request = request.header("Content-Type", content_type);
        }
        if !self.login.database.is_empty() {
            request = request.header("X-ClickHouse-Database", &self.login.database);
        }
        let request = request.body(()).map_err(protocol)?;

        let mut out = vec![0; 16 * 1024];
        let mut call = Call::new(request).map_err(protocol)?.proceed();
        while !call.can_proceed() {
            let n = call.write(&mut out).map_err(protocol)?;
            stream.write_all(&out[..n]).await.map_err(lost)?;
        }
        let mut call = match call.proceed().map_err(protocol)? {
            Some(SendRequestResult::SendBody(call)) => call,
            Some(SendRequestResult::Await100(call)) => match call.proceed().map_err(protocol)? {
                Await100Result::SendBody(call) => call,
                Await100Result::RecvResponse(_) => return Err(unexpected()),
            },
            Some(SendRequestResult::RecvResponse(_)) | None => {
                return Err(unexpected());
            }
        };
        let mut sent = 0;
        loop {
            let (used, n) = call.write(&sent_body[sent..], &mut out).map_err(protocol)?;
            sent += used;
            stream.write_all(&out[..n]).await.map_err(lost)?;
            if sent == sent_body.len() && call.can_proceed() {
                break;
            }
        }
        stream.flush().await.map_err(lost)?;
        let mut call = call.proceed().ok_or_else(unexpected)?;

        let mut input = Input::default();
        let mut head = 0;
        let response = loop {
            let (used, response) = call
                .try_response(input.pending(), false)
                .map_err(protocol)?;
            input.consume(used);
            head += used;
            // What is left after a head is not of it: the body, or the
            // answer after a `1xx`.
            let unended = if used == 0 { input.pending().len() } else { 0 };
            if head + unended > MAX_FRAMING {
                return Err(Error::ConnectionLost(
                    "the server's answer has too long a head".into(),
                ));
            }
            if let Some(response) = response {
                break response;
            }
            if used > 0 {
                continue;
            }
            if input.fill(&mut stream).await.map_err(lost)? == 0 {
                return Err(Error::ConnectionLost(
                    "the server closed the connection before it finished its answer".into(),
                ));
            }
        };
        let (parts, ()) = response.into_parts();
        let body = match call.proceed() {
            Some(RecvResponseResult::RecvBody(call)) => Body {
                stream: Some(stream),
                call: Some(call),
                input,
                kept: Arc::clone(&self.kept),
            },
            Some(RecvResponseResult::Cleanup(cleanup)) => {
                if !cleanup.must_close_connection() && input.pending().is_empty() {
                    self.keep(stream);
                }
                Body::empty(Arc::clone(&self.kept))
            }
            Some(RecvResponseResult::Redirect(_)) | None => {
                return Err(unexpected());
            }
        };
        Ok((parts.status.as_u16(), parts.headers, body))
    }

    /// The request's URI: the server as TLS names it, `settings` as its
    /// query. The connection itself may go to a tunnel instead.
    fn uri(&self, settings: &[(&str, &str)]) -> String {
        let scheme = if self.tls.is_some() { "https" } else { "http" };
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(settings)
            .finish();
        format!(
            "{scheme}://{}:{}/?{query}",
            authority_host(&self.endpoint.host),
            self.endpoint.port
        )
    }

    /// A new connection, with TLS where the session has it.
    async fn open(&self) -> std::result::Result<Stream, Opening> {
        let (host, port) = match self.endpoint.via {
            Some(via) => ("127.0.0.1", via),
            None => (self.endpoint.host.as_str(), self.endpoint.port),
        };
        let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| Opening::Failed(Error::Timeout))?
            .map_err(|error| Opening::Failed(Error::Connect(error.to_string())))?;
        let _ = tcp.set_nodelay(true);
        let Some(tls) = &self.tls else {
            return Ok(Box::new(tcp));
        };
        let name = ServerName::try_from(self.endpoint.host.clone())
            .map_err(|error| Opening::Failed(Error::Tls(error.to_string())))?;
        match tokio::time::timeout(CONNECT_TIMEOUT, tls.connect(name, tcp)).await {
            Err(_) => Err(Opening::Failed(Error::Timeout)),
            Ok(Ok(stream)) => Ok(Box::new(stream)),
            Ok(Err(error)) if speaks_no_tls(&error) => Err(Opening::NoTls(error)),
            Ok(Err(error)) => Err(Opening::Failed(Error::Tls(error.to_string()))),
        }
    }

    /// A kept connection still open, if there is one: the one unused the
    /// longest, so that two are used by turns.
    fn take(&self) -> Option<Stream> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        while !kept.is_empty() {
            let mut stream = kept.remove(0);
            if is_idle(&mut stream) {
                return Some(stream);
            }
        }
        None
    }

    fn keep(&self, stream: Stream) {
        keep(&self.kept, stream);
    }
}

fn keep(kept: &Kept, stream: Stream) {
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.len() < KEPT {
        kept.push(stream);
    }
}

/// Whether a kept connection is open with nothing to read, as one waiting
/// for our next request is. Asked before writing to it, so a connection
/// the server closed while it sat idle is dropped, not sent a statement:
/// a read polled once, without waiting, is pending on an open one, and
/// ready on one closed, failed, or holding bytes nobody asked for.
fn is_idle(stream: &mut Stream) -> bool {
    let mut cx = Context::from_waker(std::task::Waker::noop());
    let mut byte = [0; 1];
    let mut read = ReadBuf::new(&mut byte);
    Pin::new(stream).poll_read(&mut cx, &mut read).is_pending()
}

/// Why a connection did not open.
enum Opening {
    /// The server answered the TLS handshake with something else.
    NoTls(io::Error),
    Failed(Error),
}

impl Opening {
    fn into_error(self) -> Error {
        match self {
            Self::NoTls(error) => Error::Tls(format!("the server does not speak TLS: {error}")),
            Self::Failed(error) => error,
        }
    }
}

/// Whether a failed handshake means the server does not speak TLS on the
/// port: it answered with bytes that are no TLS record, or closed. As
/// with libpq's `prefer`, a TLS server that hangs up mid-handshake is
/// taken for one without TLS too, so the session goes on in plain HTTP.
fn speaks_no_tls(error: &io::Error) -> bool {
    if let Some(rustls::Error::InvalidMessage(_)) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        return true;
    }
    error.kind() == io::ErrorKind::UnexpectedEof
}

/// An IPv6 address in brackets, as a URI writes it.
fn authority_host(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    }
}

fn protocol(error: impl std::fmt::Display) -> Error {
    Error::ConnectionLost(format!("HTTP: {error}"))
}

fn lost(error: io::Error) -> Error {
    Error::ConnectionLost(error.to_string())
}

fn unexpected() -> Error {
    Error::ConnectionLost("the server answered out of turn".into())
}

/// Bytes read from the connection and not yet handed to ureq-proto.
#[derive(Default)]
struct Input {
    buffer: Vec<u8>,
    start: usize,
}

impl Input {
    fn pending(&self) -> &[u8] {
        &self.buffer[self.start..]
    }

    fn consume(&mut self, used: usize) {
        self.start += used;
        if self.start == self.buffer.len() {
            self.buffer.clear();
            self.start = 0;
        }
    }

    async fn fill(&mut self, stream: &mut Stream) -> io::Result<usize> {
        std::future::poll_fn(|cx| self.poll_fill(stream, cx)).await
    }

    fn poll_fill(&mut self, stream: &mut Stream, cx: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let mut chunk = [0; 16 * 1024];
        let mut read = ReadBuf::new(&mut chunk);
        ready!(Pin::new(stream).poll_read(cx, &mut read))?;
        // What was consumed goes, or a body that always leaves a few bytes
        // for the next read would be held whole.
        self.buffer.drain(..self.start);
        self.start = 0;
        self.buffer.extend_from_slice(read.filled());
        Poll::Ready(Ok(read.filled().len()))
    }
}

/// An answer's body. Read to its end, its connection is kept for the next
/// request; dropped before, the connection closes, which stops what the
/// server was sending.
pub(crate) struct Body {
    stream: Option<Stream>,
    call: Option<Call<RecvBody>>,
    input: Input,
    kept: Kept,
}

impl Body {
    fn empty(kept: Kept) -> Self {
        Self {
            stream: None,
            call: None,
            input: Input::default(),
            kept,
        }
    }

    /// The body is over: its connection goes back, unless it must close.
    fn finish(&mut self) {
        let (Some(call), Some(stream)) = (self.call.take(), self.stream.take()) else {
            return;
        };
        if let Some(RecvBodyResult::Cleanup(cleanup)) = call.proceed()
            && !cleanup.must_close_connection()
            && self.input.pending().is_empty()
        {
            keep(&self.kept, stream);
        }
    }
}

impl AsyncRead for Body {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        loop {
            let (Some(call), Some(stream)) = (this.call.as_mut(), this.stream.as_mut()) else {
                return Poll::Ready(Ok(()));
            };
            let close_delimited = matches!(call.body_mode(), BodyMode::CloseDelimited);
            if call.can_proceed() && !close_delimited {
                this.finish();
                return Poll::Ready(Ok(()));
            }
            if buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            if !this.input.pending().is_empty() {
                let (used, made) = call
                    .read(this.input.pending(), buf.initialize_unfilled())
                    .map_err(io::Error::other)?;
                this.input.consume(used);
                if made > 0 {
                    buf.advance(made);
                    return Poll::Ready(Ok(()));
                }
                if used > 0 {
                    continue;
                }
                // Only a chunk's framing waits for more: for its line's end.
                if this.input.pending().len() > MAX_FRAMING {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "the server's answer has a chunk without an end to its framing",
                    )));
                }
            }
            if ready!(this.input.poll_fill(stream, cx))? == 0 {
                if close_delimited {
                    this.call = None;
                    this.stream = None;
                    return Poll::Ready(Ok(()));
                }
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the server closed the connection mid-answer",
                )));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn a_record_that_is_not_tls_or_a_close_means_no_tls() {
        let corrupt = io::Error::new(
            io::ErrorKind::InvalidData,
            rustls::Error::InvalidMessage(rustls::InvalidMessage::InvalidContentType),
        );
        assert!(speaks_no_tls(&corrupt));
        assert!(speaks_no_tls(&io::Error::from(
            io::ErrorKind::UnexpectedEof
        )));
        let untrusted = io::Error::new(
            io::ErrorKind::InvalidData,
            rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer),
        );
        assert!(!speaks_no_tls(&untrusted));
    }

    /// A server that answers each connection's first request with `ok`,
    /// keep-alive, and then closes it, as ClickHouse does with a connection
    /// idle past its `keep_alive_timeout`.
    async fn closing_server() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    // The whole request before the answer: closing with
                    // bytes unread would send a reset, which on Windows can
                    // discard the answer.
                    if read_request(&mut socket).await {
                        let _ = socket.write_all(OK).await;
                    }
                });
            }
        });
        port
    }

    /// Reads one request, head and body (`go`), whole. False at the end of
    /// the connection.
    async fn read_request(socket: &mut TcpStream) -> bool {
        let mut request = Vec::new();
        let mut chunk = [0; 1024];
        while !request.ends_with(b"\r\n\r\ngo") {
            match socket.read(&mut chunk).await {
                Ok(0) | Err(_) => return false,
                Ok(n) => request.extend_from_slice(&chunk[..n]),
            }
        }
        true
    }

    const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";

    /// A server that answers each connection's first request and then
    /// closes its side, but still reads and counts what comes after.
    async fn half_closing_server(requests: Arc<AtomicUsize>) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let requests = Arc::clone(&requests);
                tokio::spawn(async move {
                    if !read_request(&mut socket).await {
                        return;
                    }
                    requests.fetch_add(1, Ordering::SeqCst);
                    let _ = socket.write_all(OK).await;
                    let _ = socket.shutdown().await;
                    while read_request(&mut socket).await {
                        requests.fetch_add(1, Ordering::SeqCst);
                    }
                });
            }
        });
        port
    }

    /// A server that answers each connection's first request, and is
    /// silent on the second for a while, as a long query is, until the
    /// connection is cut.
    async fn silent_server(requests: Arc<AtomicUsize>) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let requests = Arc::clone(&requests);
                tokio::spawn(async move {
                    if !read_request(&mut socket).await {
                        return;
                    }
                    requests.fetch_add(1, Ordering::SeqCst);
                    let _ = socket.write_all(OK).await;
                    if !read_request(&mut socket).await {
                        return;
                    }
                    requests.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                });
            }
        });
        port
    }

    /// A server that answers each request with `begun` and then `more`
    /// without end, until the connection is cut.
    async fn endless_server(
        requests: Arc<AtomicUsize>,
        begun: &'static [u8],
        more: &'static [u8],
    ) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let requests = Arc::clone(&requests);
                tokio::spawn(async move {
                    if !read_request(&mut socket).await {
                        return;
                    }
                    requests.fetch_add(1, Ordering::SeqCst);
                    let _ = socket.write_all(begun).await;
                    let more = more.repeat(1024 / more.len());
                    while socket.write_all(&more).await.is_ok() {}
                });
            }
        });
        port
    }

    async fn connect(port: u16) -> Http {
        let endpoint = Endpoint {
            host: "127.0.0.1".into(),
            port,
            via: None,
            tls: TlsMode::Disable,
            ca_file: None,
        };
        let login = Login {
            user: "u".into(),
            password: "p".into(),
            database: String::new(),
        };
        Http::connect(endpoint, login).await.unwrap()
    }

    async fn post_ok(http: &Http) {
        let mut answer = http.post("go", &[]).await.unwrap();
        let mut body = String::new();
        answer.body.read_to_string(&mut body).await.unwrap();
        assert_eq!(body, "ok");
    }

    #[tokio::test]
    async fn a_kept_connection_the_server_closed_is_replaced() {
        let http = connect(closing_server().await).await;
        for _ in 0..3 {
            post_ok(&http).await;
            // Let the server's close arrive before the next request.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn a_kept_connection_the_server_closed_is_not_written_to() {
        let requests = Arc::new(AtomicUsize::new(0));
        let http = connect(half_closing_server(Arc::clone(&requests)).await).await;
        for _ in 0..3 {
            post_ok(&http).await;
            // Time for the server's FIN to arrive before the next request.
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        assert_eq!(requests.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_connection_cut_after_a_long_silence_is_not_sent_again() {
        let requests = Arc::new(AtomicUsize::new(0));
        let http = connect(silent_server(Arc::clone(&requests)).await).await;
        post_ok(&http).await;
        let cut = http.post("go", &[]).await.map_err(Error::from);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(requests.load(Ordering::SeqCst), 2);
        assert!(matches!(cut, Err(Error::ConnectionLost(_))));
    }

    #[tokio::test]
    async fn a_head_with_no_end_is_a_lost_connection() {
        const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";
        for (begun, more) in [
            (&b"HTTP/1.1 200 OK\r\nX-Pad: "[..], &b"a"[..]),
            (CONTINUE, CONTINUE),
        ] {
            let requests = Arc::new(AtomicUsize::new(0));
            let http = connect(endless_server(Arc::clone(&requests), begun, more).await).await;
            let endless = tokio::time::timeout(Duration::from_secs(10), http.post("go", &[]))
                .await
                .expect("the head was read without a bound");
            assert!(matches!(
                endless.map_err(Error::from),
                Err(Error::ConnectionLost(_))
            ));
            tokio::time::sleep(Duration::from_millis(50)).await;
            // Bytes of an answer came, so the statement may have run: not
            // sent again.
            assert_eq!(requests.load(Ordering::SeqCst), 1);
        }
    }

    #[tokio::test]
    async fn a_chunks_framing_with_no_end_is_an_error() {
        // The size of a chunk, and a trailer after the last one.
        for begun in [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"[..],
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\nX-Pad: ",
        ] {
            let http = connect(endless_server(Arc::default(), begun, b"a").await).await;
            let mut answer = http.post("go", &[]).await.unwrap();
            let mut body = Vec::new();
            let read = answer.body.read_to_end(&mut body);
            let error = tokio::time::timeout(Duration::from_secs(10), read)
                .await
                .expect("the framing was read without a bound")
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            drop(answer);
            assert_eq!(kept(&http), 0);
        }
    }

    /// An idle connection that takes a request and answers it with each of
    /// `reads` in a read of its own, then stays open and silent.
    struct Fed {
        reads: std::collections::VecDeque<Vec<u8>>,
        asked: bool,
    }

    impl AsyncRead for Fed {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            if !self.asked {
                return Poll::Pending;
            }
            let Some(read) = self.reads.pop_front() else {
                return Poll::Pending;
            };
            buf.put_slice(&read);
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncWrite for Fed {
        fn poll_write(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            self.asked = true;
            Poll::Ready(Ok(bytes.len()))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    /// An `Http` whose one kept connection answers with `reads`.
    async fn fed(reads: Vec<Vec<u8>>) -> Http {
        let http = connect(closing_server().await).await;
        *http.kept.lock().unwrap() = vec![Box::new(Fed {
            reads: reads.into(),
            asked: false,
        })];
        http
    }

    #[tokio::test]
    async fn a_head_past_the_cap_is_refused_though_its_end_came() {
        let start = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nX-Pad: ";
        let end = "\r\n\r\n";
        for (length, taken) in [(64 * 1024, true), (64 * 1024 + 1, false)] {
            let pad = "a".repeat(length - start.len() - end.len());
            // The body comes in the read that ends the head: not counted.
            let sent = format!("{start}{pad}{end}ok").into_bytes();
            let http = fed(sent.chunks(16 * 1024 - 1).map(<[u8]>::to_vec).collect()).await;
            if taken {
                post_ok(&http).await;
            } else {
                let refused = http.post("go", &[]).await.map(|_| ()).map_err(Error::from);
                assert!(
                    matches!(refused, Err(Error::ConnectionLost(_))),
                    "{refused:?}"
                );
                assert_eq!(kept(&http), 0);
            }
        }
    }

    #[tokio::test]
    async fn an_answer_in_the_same_read_as_a_continue_is_not_waited_for() {
        let http = fed(vec![[b"HTTP/1.1 100 Continue\r\n\r\n", OK].concat()]).await;
        tokio::time::timeout(Duration::from_secs(5), post_ok(&http))
            .await
            .expect("waited for bytes that had come");
    }

    #[tokio::test]
    async fn what_was_read_of_a_long_body_is_not_held() {
        // Each read ends inside a chunk's framing, so some of it is always
        // left for the next.
        let data = "x".repeat(1000);
        let mut reads = vec![b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r".to_vec()];
        reads.resize(1001, format!("\n3e8\r\n{data}\r").into_bytes());
        reads.push(b"\n0\r\n\r\n".to_vec());
        let http = fed(reads).await;
        let mut answer = http.post("go", &[]).await.unwrap();
        let mut body = Vec::new();
        answer.body.read_to_end(&mut body).await.unwrap();
        assert_eq!(body.len(), 1_000_000);
        let held = answer.body.input.buffer.capacity();
        assert!(held <= 64 * 1024, "{held}");
        assert_eq!(kept(&http), 1);
    }

    #[tokio::test]
    async fn a_connection_with_bytes_after_an_empty_answer_is_not_kept() {
        for head in [
            "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 204 No Content\r\n\r\n",
        ] {
            for (stray, pooled) in [("", 1), ("HTTP/1.1 200 OK\r\n", 0)] {
                let http = fed(vec![format!("{head}{stray}").into_bytes()]).await;
                if let Ok(mut answer) = http.post("go", &[]).await {
                    answer.body.read_to_end(&mut Vec::new()).await.unwrap();
                }
                assert_eq!(kept(&http), pooled, "{head:?} then {stray:?}");
            }
        }
    }

    /// What a [`cutting_server`] saw.
    #[derive(Default)]
    struct Seen {
        connections: AtomicUsize,
        requests: AtomicUsize,
    }

    impl Seen {
        /// Connections accepted, and requests read whole.
        fn counts(&self) -> (usize, usize) {
            (
                self.connections.load(Ordering::SeqCst),
                self.requests.load(Ordering::SeqCst),
            )
        }
    }

    /// A server that answers its first connection's first request, reads
    /// the second whole, sends `answer` to it and closes at once. Every
    /// later connection is answered for as long as it asks.
    async fn cutting_server(answer: &'static [u8]) -> (u16, Arc<Seen>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Seen::default());
        let counted = Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let first = counted.connections.fetch_add(1, Ordering::SeqCst) == 0;
                let counted = Arc::clone(&counted);
                tokio::spawn(async move {
                    let mut answered = 0;
                    while read_request(&mut socket).await {
                        counted.requests.fetch_add(1, Ordering::SeqCst);
                        if first && answered == 1 {
                            let _ = socket.write_all(answer).await;
                            return;
                        }
                        if socket.write_all(OK).await.is_err() {
                            return;
                        }
                        answered += 1;
                    }
                });
            }
        });
        (port, seen)
    }

    fn kept(http: &Http) -> usize {
        http.kept.lock().unwrap().len()
    }

    /// An idle connection that takes a request a byte at a time, and fails
    /// for good once what it took ends with `until`.
    struct Cut {
        until: &'static [u8],
        taken: Arc<Mutex<Vec<u8>>>,
    }

    impl Cut {
        fn check(&self) -> io::Result<()> {
            if self.taken.lock().unwrap().ends_with(self.until) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        }
    }

    impl AsyncRead for Cut {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            _: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Pending
        }
    }

    impl AsyncWrite for Cut {
        fn poll_write(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            self.check()?;
            let taken = bytes.len().min(1);
            self.taken
                .lock()
                .unwrap()
                .extend_from_slice(&bytes[..taken]);
            Poll::Ready(Ok(taken))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(self.check())
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_request_taken_whole_before_the_connection_closed_is_not_sent_again() {
        let (port, seen) = cutting_server(b"").await;
        let http = connect(port).await;
        post_ok(&http).await;
        assert_eq!((seen.counts(), kept(&http)), ((1, 1), 1));

        // The kept connection takes the request, which may run, and closes.
        let cut = http.post("go", &[]).await.map(|_| ()).map_err(Error::from);
        assert_eq!(seen.counts(), (1, 2), "sent again: {cut:?}");
        assert!(matches!(cut, Err(Error::ConnectionLost(_))), "{cut:?}");
        assert_eq!(kept(&http), 0);
    }

    #[tokio::test]
    async fn a_request_cut_while_written_is_not_sent_again() {
        // Inside the head, inside the statement, and at the flush after all
        // of it.
        for until in [&b"POST /"[..], b"\r\n\r\ng", b"\r\n\r\ngo"] {
            let (port, seen) = cutting_server(b"").await;
            let http = connect(port).await;
            let taken = Arc::default();
            *http.kept.lock().unwrap() = vec![Box::new(Cut {
                until,
                taken: Arc::clone(&taken),
            })];

            let cut = http.post("go", &[]).await.map(|_| ()).map_err(Error::from);
            let until = String::from_utf8_lossy(until);
            assert!(
                matches!(cut, Err(Error::ConnectionLost(_))),
                "cut at {until:?}: {cut:?}"
            );
            // The injected connection had the request, and no other did.
            assert!(taken.lock().unwrap().ends_with(until.as_bytes()));
            assert_eq!(seen.counts().1, 0, "cut at {until:?}");
            assert_eq!(kept(&http), 0, "cut at {until:?}");
        }
    }

    #[tokio::test]
    async fn an_answer_cut_short_is_a_lost_connection_not_sent_again() {
        // Inside the head.
        let (port, seen) = cutting_server(b"HTTP/1.1 200 OK\r\nContent-Le").await;
        let http = connect(port).await;
        post_ok(&http).await;
        let cut = http.post("go", &[]).await.map(|_| ()).map_err(Error::from);
        assert!(matches!(cut, Err(Error::ConnectionLost(_))), "{cut:?}");
        assert_eq!((seen.counts(), kept(&http)), ((1, 2), 0));

        // Inside the body, after a whole head.
        let (port, seen) =
            cutting_server(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhalf").await;
        let http = connect(port).await;
        post_ok(&http).await;
        let mut answer = http.post("go", &[]).await.unwrap();
        let mut body = Vec::new();
        let error = answer.body.read_to_end(&mut body).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(body, b"half");
        drop(answer);
        assert_eq!((seen.counts(), kept(&http)), ((1, 2), 0));
    }

    #[tokio::test]
    async fn after_a_lost_connection_the_next_request_opens_its_own() {
        let (port, seen) = cutting_server(b"").await;
        let http = connect(port).await;
        post_ok(&http).await;
        let cut = http.post("go", &[]).await.map(|_| ()).map_err(Error::from);
        assert!(matches!(cut, Err(Error::ConnectionLost(_))), "{cut:?}");
        assert_eq!((seen.counts(), kept(&http)), ((1, 2), 0));

        // A new request, sent once on a new connection, which is kept.
        post_ok(&http).await;
        assert_eq!((seen.counts(), kept(&http)), ((2, 3), 1));
        post_ok(&http).await;
        assert_eq!((seen.counts(), kept(&http)), ((2, 4), 1));
    }

    #[test]
    fn an_ipv6_host_is_bracketed() {
        assert_eq!(authority_host("::1"), "[::1]");
        assert_eq!(authority_host("db.example.com"), "db.example.com");
    }

    /// A statement whose error is cut at the cap may not be over: the rest
    /// of its answer was never seen to end.
    #[tokio::test]
    async fn an_error_read_to_the_cap_does_not_say_that_it_ended() {
        let cap = MAX_ERROR as usize;
        for (length, sent, ended) in [
            (cap, cap, true),
            (cap + 1, cap + 1, false),
            // The server stops past the cap, short of what it declared.
            (4 * cap, cap + 1, false),
        ] {
            let head = format!(
                "HTTP/1.1 500 Error\r\nX-ClickHouse-Exception-Code: 62\r\n\
                 Content-Length: {length}\r\n\r\n"
            );
            let answer = [head.as_bytes(), &vec![b'x'; sent]].concat();
            let (port, _) = cutting_server(answer.leak()).await;
            let http = connect(port).await;
            post_ok(&http).await;
            let Err(failure) = http.post("go", &[]).await else {
                panic!("{length}: answered");
            };
            assert_eq!(failure.ended, ended, "{length}");
            let Error::Query { code, message, .. } = failure.error else {
                panic!("{length}: not the server's error");
            };
            assert_eq!((code.as_deref(), message.len()), (Some("62"), cap));
        }
    }

    #[test]
    fn a_value_is_a_field_of_its_own_and_ends_no_other() {
        let value = "a\tb\nc\r\0\\N \u{1} 'x' ю\r\n--tabletist";
        let form = Form::of(
            "SELECT {p1:String}",
            &[Some(value), Some(""), None, Some("\\N")],
        )
        .unwrap();
        let boundary = form.content_type.split_once("boundary=").unwrap().1;
        let field = |name: &str, value: &str| {
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
        };
        let expected = [
            field("query", "SELECT {p1:String}"),
            field(
                "param_p1",
                "a\\tb\\nc\\r\\0\\\\N \u{1} 'x' ю\\r\\n--tabletist",
            ),
            field("param_p2", ""),
            // A null, and the text that looks like one.
            field("param_p3", "\\N"),
            field("param_p4", "\\\\N"),
            format!("--{boundary}--\r\n"),
        ]
        .concat();
        assert_eq!(String::from_utf8(form.body).unwrap(), expected);

        // By what is sent: a line's end is two bytes there.
        let long = |length| Form::of("SELECT 1", &[Some("\n".repeat(length).as_str())]);
        assert!(long(MAX_FIELD / 2).is_ok());
        assert_eq!(long(MAX_FIELD / 2 + 1).err(), Some(Error::query(TOO_LONG)));
        let many =
            |count, length| Form::of("SELECT 1", &vec![Some("x".repeat(length).as_str()); count]);
        assert!(many(MAX_PARAMS, 1).is_ok());
        assert!(many(MAX_PARAMS + 1, 1).is_err());
        assert!(many(MAX_VALUES / MAX_FIELD, MAX_FIELD).is_ok());
        assert!(many(MAX_VALUES / MAX_FIELD + 1, MAX_FIELD).is_err());
    }

    /// What a proxy or a server may log is the address.
    #[tokio::test]
    async fn a_value_is_in_the_body_alone() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"--\r\n") {
                let mut chunk = [0; 1024];
                let n = socket.read(&mut chunk).await.unwrap();
                assert_ne!(n, 0, "the request was cut");
                request.extend_from_slice(&chunk[..n]);
            }
            socket.write_all(OK).await.unwrap();
            String::from_utf8(request).unwrap()
        });
        let http = connect(port).await;
        http.post_with("SELECT {p1:String}", &[Some("PRIVATE")], &[("limit", "0")])
            .await
            .unwrap();
        let request = asked.await.unwrap();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /?limit=0 HTTP/1.1"), "{head}");
        assert!(!head.contains("PRIVATE") && !head.contains("SELECT"));
        assert!(body.contains("PRIVATE"));
    }
}
