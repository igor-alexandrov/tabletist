//! The MCP adapter over the local access service: an MCP client's session
//! is a session of the service, and each of its tool calls a call through
//! [`Service::call`], logged by the operation's name as every call is.

use std::sync::Arc;

use serde_json::{Map, Value as Json};
use tabletist_access::{Gateway, Live, Origin, Refused, Service};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::CancellationToken;

use crate::tools::{self, Invalid};

/// What a tool call answers.
#[derive(Debug)]
pub(crate) enum Reply {
    /// The answer, as JSON.
    Answer(String),
    Refused(Refused),
}

/// Serves one MCP client on `io` until either side closes it, or the
/// session or the service is stopped. It returns when every call of the
/// session has ended and is in the log.
pub async fn serve<G, T>(service: &Service<G>, io: T, origin: Origin)
where
    G: Gateway,
    T: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let session = service.open_session(origin, None);
    let live = Arc::clone(session.live());
    crate::protocol::serve(service.clone(), live, io).await;
    session.close().await;
}

/// Runs the tool `name` as one call of `live`'s, and writes it to the log.
/// `cancelled` is the client's own cancel of this call. A tool that is not
/// there, or arguments a tool does not take, are the protocol's error and
/// no entry.
pub(crate) async fn call<G: Gateway>(
    service: &Service<G>,
    live: &Live,
    name: &str,
    arguments: &Map<String, Json>,
    cancelled: &CancellationToken,
) -> Result<Reply, Invalid> {
    if !tools::all().iter().any(|tool| tool.name == name) {
        return Err(Invalid::UnknownTool);
    }
    let connection = arguments.get("connection").and_then(Json::as_str);
    let answered = service
        .call(
            live,
            name,
            connection,
            cancelled,
            String::len,
            async |gateway, stop| {
                let done = tools::call(gateway, &stop, name, arguments).await?;
                // A map of JSON values is always written.
                Ok(tabletist_access::Done {
                    answer: done
                        .answer
                        .map(|json| serde_json::to_string(&json).unwrap_or_default()),
                    note: done.note,
                })
            },
        )
        .await?;
    Ok(match answered {
        Ok(text) => Reply::Answer(text),
        Err(refused) => Reply::Refused(refused),
    })
}
