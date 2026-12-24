//! What the tests share: a gateway over SQLite files of the Bookshop
//! (the access crate's, `shop.rs`), and an agent that calls the server
//! through the SDK's client.
//!
//! `shop.rs` is the one place of the crate's tests that opens a database
//! by where it is. The crate's own sources never do (`tests/secrets.rs`
//! reads them).

// Each test binary uses its own part of this, and
// `allow-unwrap-in-tests` does not cover helpers in an integration-test
// crate.
#![allow(dead_code, clippy::unwrap_used)]

use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::Value as Json;
#[path = "../../../tabletist-access/tests/support/shop.rs"]
mod shop;

pub use shop::*;
pub use tabletist_access::Service as Server;
use tabletist_access::{Log, Origin, Transport};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};

/// A server over `shop`, with its log in the shop's directory.
pub fn server(shop: &Shop) -> (Server<Shop>, Log) {
    let log = Log::open(&shop.path("agents.sqlite3")).unwrap().log;
    (Server::new(shop.clone(), log.clone(), "0.0.0-test"), log)
}

/// An agent connected to a server.
pub struct Agent {
    pub client: RunningService<RoleClient, ClientConfig>,
    /// Every byte the server has written to the agent.
    pub received: Arc<Mutex<Vec<u8>>>,
    served: tokio::task::JoinHandle<()>,
}

/// What a tool answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Called {
    /// The result's structured content, which a refusal has.
    pub structured: Json,
    pub text: String,
    pub is_error: bool,
    /// The text as JSON, which an answer is.
    read: Json,
}

impl Called {
    /// The refusal's code, of a call that was refused.
    pub fn refused(&self) -> &str {
        assert!(self.is_error, "not refused: {}", self.text);
        assert_eq!(self.structured["message"], self.text);
        self.structured["refused"].as_str().unwrap()
    }

    /// The answer, of a call that was answered: its text, read as JSON.
    /// An answer is sent once, so it has no structured content beside it.
    pub fn answer(&self) -> &Json {
        assert!(!self.is_error, "refused: {}", self.text);
        assert_eq!(self.structured, Json::Null);
        assert!(self.read.is_object(), "{}", self.text);
        &self.read
    }
}

/// What a client says it is.
pub fn client(name: &str, title: Option<&str>) -> ClientConfig {
    let mut info = Implementation::new(name, "1.0.0");
    info.title = title.map(str::to_owned);
    ClientConfig::new(ClientCapabilities::default(), info)
}

impl Agent {
    /// Connects "Claude Code", started in `tabletist-repo`.
    pub async fn connect(server: &Server<Shop>) -> Self {
        Self::connect_as(server, client("claude-code", Some("Claude Code"))).await
    }

    pub async fn connect_as(server: &Server<Shop>, client: ClientConfig) -> Self {
        let (transport, served, received) = serve(server);
        let client = client.serve(transport).await.unwrap();
        Self {
            client,
            received,
            served,
        }
    }

    pub async fn call(&self, tool: &'static str, arguments: Json) -> Called {
        called(
            self.client
                .call_tool(request(tool, arguments))
                .await
                .unwrap(),
        )
    }

    /// Closes the agent's end, and waits for the server to have let the
    /// session go.
    pub async fn close(self) {
        let Self { client, served, .. } = self;
        let _ = client.cancel().await;
        served.await.unwrap();
    }

    /// Waits for the server to have ended the session by itself.
    pub async fn ended(self) {
        self.served.await.unwrap();
    }

    /// What the server has written so far, as text.
    pub fn received(&self) -> String {
        String::from_utf8_lossy(&self.received.lock().unwrap()).into_owned()
    }
}

/// Starts serving a new session, and gives the agent's end of it.
pub fn serve(
    server: &Server<Shop>,
) -> (
    Tap<tokio::io::DuplexStream>,
    tokio::task::JoinHandle<()>,
    Arc<Mutex<Vec<u8>>>,
) {
    serve_with_room(server, 4 * 1024 * 1024)
}

/// The same, over a transport that holds `room` bytes each way before a
/// write to it waits.
pub fn serve_with_room(
    server: &Server<Shop>,
    room: usize,
) -> (
    Tap<tokio::io::DuplexStream>,
    tokio::task::JoinHandle<()>,
    Arc<Mutex<Vec<u8>>>,
) {
    let (ours, theirs) = tokio::io::duplex(room);
    let served = tokio::spawn({
        let server = server.clone();
        async move {
            let origin = Origin {
                transport: Transport::Mcp,
                project: Some("tabletist-repo".into()),
            };
            tabletist_mcp::serve(&server, theirs, origin).await;
        }
    });
    let received = Arc::<Mutex<Vec<u8>>>::default();
    let tap = Tap {
        inner: ours,
        read: received.clone(),
    };
    (tap, served, received)
}

pub fn request(tool: &'static str, arguments: Json) -> CallToolRequestParams {
    let Json::Object(arguments) = arguments else {
        panic!("a tool's arguments are an object");
    };
    CallToolRequestParams::new(tool).with_arguments(arguments)
}

pub fn called(result: CallToolResult) -> Called {
    let text = result
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .map(|text| text.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    Called {
        structured: result.structured_content.unwrap_or(Json::Null),
        read: serde_json::from_str(&text).unwrap_or(Json::Null),
        text,
        is_error: result.is_error.unwrap_or(false),
    }
}

/// An agent that writes the protocol's lines itself, for what the SDK's
/// client would never send.
pub struct Raw {
    pub write: tokio::io::WriteHalf<Tap<tokio::io::DuplexStream>>,
    pub lines: tokio::io::Lines<BufReader<tokio::io::ReadHalf<Tap<tokio::io::DuplexStream>>>>,
    pub served: tokio::task::JoinHandle<()>,
}

impl Raw {
    /// Connects over a transport that holds `room` bytes each way, and
    /// starts a session by the protocol's handshake.
    pub async fn connect(server: &Server<Shop>, room: usize) -> Self {
        let (transport, served, _received) = serve_with_room(server, room);
        let (read, write) = tokio::io::split(transport);
        let mut raw = Self {
            write,
            lines: BufReader::new(read).lines(),
            served,
        };
        raw.send(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "raw", "version": "1" },
            },
        }))
        .await;
        assert_eq!(raw.next().await["id"], serde_json::json!(0));
        raw.send(serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await;
        raw
    }

    pub async fn send(&mut self, message: Json) {
        self.write
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    /// Sends a call of a tool, numbered `id`.
    pub async fn call(&mut self, id: u64, tool: &str, arguments: Json) {
        self.send(serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments },
        }))
        .await;
    }

    /// The next message the server sent.
    pub async fn next(&mut self) -> Json {
        let line = self.lines.next_line().await.unwrap().unwrap();
        serde_json::from_str(&line).unwrap()
    }
}

/// A transport that keeps a copy of what is read from it.
pub struct Tap<T> {
    inner: T,
    read: Arc<Mutex<Vec<u8>>>,
}

impl<T: AsyncRead + Unpin> AsyncRead for Tap<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        let polled = Pin::new(&mut self.inner).poll_read(context, buffer);
        self.read
            .lock()
            .unwrap()
            .extend_from_slice(&buffer.filled()[before..]);
        polled
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Tap<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(context, bytes)
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}
