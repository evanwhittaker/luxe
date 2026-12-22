//! ACP connection — JSON-RPC 2.0 as newline-delimited JSON, the way ACP carries it on stdio.
//!
//! One writer task owns the output, so a reply can never land in the middle of an update. The
//! reader sorts each line: a request or notification from the editor goes to the server, and a
//! reply to one of luxe's own requests (a permission prompt) wakes the task that asked.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use agent_client_protocol_schema::v1::Error as RpcError;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

/// The longest line read. An image arrives base64 inside its prompt's line, so this is generous: it
/// guards against a stream with no line break, it isn't a budget.
pub(super) const MAX_LINE_BYTES: usize = 64 * 1024 * 1024;

/// Lines queued for the writer. A stream of token updates fills it only if the editor stops
/// reading, and then waiting is right.
const OUTGOING_BUFFER: usize = 256;

/// A message from the editor that the server acts on.
#[derive(Debug, PartialEq)]
pub(super) enum Incoming {
    /// Wants a reply carrying the same `id`
    Request { id: Value, method: String, params: Value },
    /// Wants no reply
    Notification { method: String, params: Value },
}

/// What one line of input turned out to be.
#[derive(Debug, PartialEq)]
enum Line {
    Incoming(Incoming),
    /// The editor's answer to a request luxe sent
    Reply {
        id: Value,
        outcome: Result<Value, RpcError>,
    },
    /// Valid JSON that isn't a JSON-RPC message
    Invalid {
        id: Value,
    },
}

/// Replies waiting on the editor, by the id luxe gave the request.
type Pending = HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>;

/// The sending half of the connection: replies, notifications, and luxe's own requests.
#[derive(Clone)]
pub(super) struct Peer {
    lines: mpsc::Sender<String>,
    pending: Arc<Mutex<Pending>>,
    next_id: Arc<AtomicU64>,
}

impl Peer {
    /// A peer writing to `output` from its own task, which ends when every clone of the peer is
    /// gone or the editor stops reading.
    pub(super) fn spawn<W>(output: W) -> (Self, tokio::task::JoinHandle<()>)
    where
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (lines, queued) = mpsc::channel(OUTGOING_BUFFER);
        let writer = tokio::spawn(write_lines(output, queued));
        let peer = Self { lines, pending: Arc::default(), next_id: Arc::new(AtomicU64::new(1)) };
        (peer, writer)
    }

    /// Answers the request `id`.
    pub(super) async fn respond(&self, id: Value, result: Result<Value, RpcError>) {
        let message = match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
        };
        self.send(message).await;
    }

    /// Answers the request `id` with `result`, serialized.
    pub(super) async fn respond_with(&self, id: Value, result: impl Serialize) {
        self.respond(id, to_value(result)).await;
    }

    /// Sends a notification.
    pub(super) async fn notify(&self, method: &str, params: impl Serialize) {
        match to_value(params) {
            Ok(params) => {
                self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params })).await
            }
            Err(error) => tracing::error!(method, ?error, "acp: could not encode a notification"),
        }
    }

    /// Sends a request to the editor and waits for its answer.
    ///
    /// The connection closing first answers with an error, so a caller never waits on a reply that
    /// can't come.
    pub(super) async fn request(
        &self,
        method: &str,
        params: impl Serialize,
    ) -> Result<Value, RpcError> {
        let params = to_value(params)?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        self.lock_pending().insert(id, reply);
        // A turn's cancel or a tool's timeout drops this future mid-wait; the guard then forgets
        // the id instead of leaving it for a reply that no one is waiting on
        let _forget = Forget { pending: &self.pending, id };
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await;
        answer.await.unwrap_or_else(|_| Err(closed_error()))
    }

    /// How many requests are waiting for a reply, for tests of cancel safety.
    #[cfg(test)]
    fn waiting(&self) -> usize {
        self.lock_pending().len()
    }

    /// Wakes the request a reply answers. A reply to nothing luxe asked is logged and dropped.
    fn resolve(&self, id: &Value, outcome: Result<Value, RpcError>) {
        let waiting = id.as_u64().and_then(|id| self.lock_pending().remove(&id));
        match waiting {
            Some(reply) => drop(reply.send(outcome)),
            None => tracing::warn!(%id, "acp: a reply to no request luxe sent"),
        }
    }

    /// Fails every request still waiting, once nothing more can arrive.
    pub(super) fn fail_pending(&self) {
        let waiting: Vec<_> = self.lock_pending().drain().collect();
        for (_, reply) in waiting {
            drop(reply.send(Err(closed_error())));
        }
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        // A panic while holding the map left it whole: every operation is one insert or remove
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn send(&self, message: Value) {
        if self.lines.send(message.to_string()).await.is_err() {
            tracing::debug!("acp: output closed, dropping a message");
        }
    }
}

/// Reads the editor's messages until the input ends, handing requests and notifications to
/// `incoming` and replies to whoever is waiting on them.
pub(super) async fn read_input<R>(mut input: R, peer: &Peer, incoming: mpsc::Sender<Incoming>)
where
    R: AsyncBufRead + Unpin,
{
    loop {
        let line = match read_line(&mut input).await {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(error) => {
                tracing::warn!(%error, "acp: input read failed");
                break;
            }
        };
        if !handle_line(&line, peer, &incoming).await {
            break;
        }
    }
    peer.fail_pending();
}

/// Acts on one line, answering `false` once the server has stopped taking messages.
async fn handle_line(line: &[u8], peer: &Peer, incoming: &mpsc::Sender<Incoming>) -> bool {
    if line.iter().all(u8::is_ascii_whitespace) {
        return true;
    }
    match serde_json::from_slice(line) {
        Ok(value) => dispatch(classify(value), peer, incoming).await,
        Err(error) => {
            let error = RpcError::parse_error().data(Value::String(error.to_string()));
            peer.respond(Value::Null, Err(error)).await;
            true
        }
    }
}

/// Hands a sorted line to whoever acts on it, answering `false` once the server has stopped.
async fn dispatch(line: Line, peer: &Peer, incoming: &mpsc::Sender<Incoming>) -> bool {
    match line {
        Line::Incoming(message) => incoming.send(message).await.is_ok(),
        Line::Reply { id, outcome } => {
            peer.resolve(&id, outcome);
            true
        }
        Line::Invalid { id } => {
            peer.respond(id, Err(RpcError::invalid_request())).await;
            true
        }
    }
}

/// Sorts a message by the fields JSON-RPC defines it by: a method makes it a request (with an id)
/// or a notification (without), and an id with a result or error makes it a reply.
fn classify(mut value: Value) -> Line {
    let id = value.get_mut("id").map(Value::take);
    let method = value.get("method").and_then(Value::as_str).map(str::to_string);
    let params = value.get_mut("params").map(Value::take).unwrap_or(Value::Null);
    match (method, id) {
        (Some(method), Some(id)) => Line::Incoming(Incoming::Request { id, method, params }),
        (Some(method), None) => Line::Incoming(Incoming::Notification { method, params }),
        (None, Some(id)) => reply(id, value),
        (None, None) => Line::Invalid { id: Value::Null },
    }
}

/// A reply's outcome, or `Invalid` when it carries neither a result nor an error.
fn reply(id: Value, mut value: Value) -> Line {
    if let Some(error) = value.get_mut("error").map(Value::take) {
        let error = serde_json::from_value(error).unwrap_or_else(|error: serde_json::Error| {
            RpcError::internal_error().data(Value::String(format!("unreadable error: {error}")))
        });
        return Line::Reply { id, outcome: Err(error) };
    }
    match value.get_mut("result").map(Value::take) {
        Some(result) => Line::Reply { id, outcome: Ok(result) },
        None => Line::Invalid { id },
    }
}

/// The next line without its newline, `None` at the end of input. A line longer than
/// [`MAX_LINE_BYTES`] is an error: past that the stream can't be trusted to be framed at all.
async fn read_line<R: AsyncBufRead + Unpin>(input: &mut R) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let limit = MAX_LINE_BYTES as u64 + 1;
    let read = (&mut *input).take(limit).read_until(b'\n', &mut line).await?;
    if read == 0 {
        return Ok(None);
    }
    if line.len() > MAX_LINE_BYTES {
        let message = format!("a message longer than {MAX_LINE_BYTES} bytes");
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, message));
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    Ok(Some(line))
}

/// Writes each queued line and a newline, until the queue closes or the editor stops reading.
async fn write_lines<W: AsyncWrite + Unpin>(mut output: W, mut queued: mpsc::Receiver<String>) {
    while let Some(line) = queued.recv().await {
        let written = async {
            output.write_all(line.as_bytes()).await?;
            output.write_all(b"\n").await?;
            output.flush().await
        };
        if let Err(error) = written.await {
            tracing::info!(%error, "acp: the editor stopped reading");
            break;
        }
    }
}

fn to_value(value: impl Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|error| {
        RpcError::internal_error().data(Value::String(format!("could not encode: {error}")))
    })
}

/// Removes a request's id from the pending map when its future ends, however it ends.
struct Forget<'a> {
    pending: &'a Mutex<Pending>,
    id: u64,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.id);
    }
}

fn closed_error() -> RpcError {
    RpcError::internal_error().data(Value::String("the connection closed before a reply".into()))
}

#[cfg(test)]
mod tests;
