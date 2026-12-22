use super::*;
use tokio::io::{AsyncBufReadExt, BufReader, DuplexStream, Lines};

/// A peer and the editor's end of what it writes.
fn connect() -> (Peer, Lines<BufReader<DuplexStream>>) {
    let (agent, editor) = tokio::io::duplex(1 << 16);
    let (peer, _writer) = Peer::spawn(agent);
    (peer, BufReader::new(editor).lines())
}

async fn next(output: &mut Lines<BufReader<DuplexStream>>) -> Value {
    let line = output.next_line().await.expect("readable").expect("a line");
    serde_json::from_str(&line).expect("each line is one JSON message")
}

#[test]
fn a_method_with_an_id_is_a_request_and_without_one_a_notification() {
    let request = classify(
        json!({ "jsonrpc": "2.0", "id": 3, "method": "session/prompt", "params": { "a": 1 } }),
    );
    let expected = Incoming::Request {
        id: json!(3),
        method: "session/prompt".into(),
        params: json!({ "a": 1 }),
    };
    assert_eq!(request, Line::Incoming(expected));
    let notification = classify(json!({ "jsonrpc": "2.0", "method": "session/cancel" }));
    let expected = Incoming::Notification { method: "session/cancel".into(), params: Value::Null };
    assert_eq!(notification, Line::Incoming(expected));
}

#[test]
fn an_id_with_a_result_or_error_is_a_reply() {
    let ok = classify(json!({ "jsonrpc": "2.0", "id": 1, "result": { "x": 1 } }));
    assert_eq!(ok, Line::Reply { id: json!(1), outcome: Ok(json!({ "x": 1 })) });
    let failed = classify(
        json!({ "jsonrpc": "2.0", "id": 2, "error": { "code": -32603, "message": "no" } }),
    );
    let Line::Reply { outcome: Err(error), .. } = failed else {
        panic!("an error reply: {failed:?}")
    };
    assert_eq!(error.message, "no");
}

#[test]
fn a_message_that_is_neither_is_invalid() {
    assert_eq!(classify(json!({ "jsonrpc": "2.0", "id": 4 })), Line::Invalid { id: json!(4) });
    assert_eq!(classify(json!({ "hello": true })), Line::Invalid { id: Value::Null });
}

/// Each message is one line, so the editor can split the stream on newlines.
#[tokio::test]
async fn messages_go_out_one_per_line() {
    let (peer, mut output) = connect();
    peer.respond(json!(7), Ok(json!({ "text": "two\nlines" }))).await;
    peer.notify("session/update", json!({ "n": 1 })).await;
    assert_eq!(
        next(&mut output).await,
        json!({ "jsonrpc": "2.0", "id": 7, "result": { "text": "two\nlines" } })
    );
    assert_eq!(
        next(&mut output).await,
        json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "n": 1 } })
    );
}

/// The editor's reply wakes the request that asked, matched by id.
#[tokio::test]
async fn a_reply_answers_the_request_that_asked() {
    let (peer, mut output) = connect();
    let asking = tokio::spawn({
        let peer = peer.clone();
        async move { peer.request("session/request_permission", json!({})).await }
    });
    let sent = next(&mut output).await;
    assert_eq!(sent["method"], "session/request_permission");
    let reply =
        format!("{}\n", json!({ "jsonrpc": "2.0", "id": sent["id"], "result": { "ok": true } }));
    let (incoming, _server) = mpsc::channel(1);
    read_input(reply.as_bytes(), &peer, incoming).await;
    assert_eq!(asking.await.expect("joined"), Ok(json!({ "ok": true })));
}

/// The input ending first answers every waiting request, so a permission prompt never hangs a turn.
#[tokio::test]
async fn the_input_ending_fails_what_is_still_waiting() {
    let (peer, mut output) = connect();
    let asking = tokio::spawn({
        let peer = peer.clone();
        async move { peer.request("session/request_permission", json!({})).await }
    });
    next(&mut output).await;
    let (incoming, _server) = mpsc::channel(1);
    read_input(&b""[..], &peer, incoming).await;
    assert!(asking.await.expect("joined").is_err());
}

/// A broken line is answered and skipped; the lines after it still count.
#[tokio::test]
async fn a_line_that_is_not_json_gets_a_parse_error_and_reading_goes_on() {
    let (peer, mut output) = connect();
    let (incoming, mut server) = mpsc::channel(4);
    let input = "not json\n\n{\"jsonrpc\":\"2.0\",\"method\":\"session/cancel\",\"params\":{}}\n";
    read_input(input.as_bytes(), &peer, incoming).await;
    let error = next(&mut output).await;
    assert_eq!(error["id"], Value::Null);
    assert_eq!(error["error"]["code"], -32700);
    let cancel = server.recv().await.expect("the line after still arrives");
    assert!(matches!(cancel, Incoming::Notification { method, .. } if method == "session/cancel"));
}

#[tokio::test]
async fn a_line_without_a_newline_at_the_end_still_counts() {
    let mut input = &b"{\"a\":1}"[..];
    assert_eq!(read_line(&mut input).await.expect("read"), Some(b"{\"a\":1}".to_vec()));
    assert_eq!(read_line(&mut input).await.expect("read"), None);
}

/// A request dropped before its reply (a tool's timeout, or a cancel, drops the future) leaves
/// nothing waiting: the entry for its id goes, so a cancelled call doesn't leak one and a late
/// reply is the plain "reply to no request" rather than a wake-up of nothing.
///
/// Breaks if `request` leaves its id in the pending map when its future is dropped.
#[tokio::test]
async fn a_request_dropped_before_its_reply_leaves_nothing_waiting() {
    let (peer, mut output) = connect();
    let asking = tokio::spawn({
        let peer = peer.clone();
        async move { peer.request("fs/read_text_file", json!({})).await }
    });
    next(&mut output).await;
    assert_eq!(peer.waiting(), 1, "the request is waiting for its reply");
    asking.abort();
    assert!(asking.await.expect_err("aborted").is_cancelled());
    assert_eq!(peer.waiting(), 0, "dropping the request forgets its id");
}

/// A request that gets its reply leaves nothing waiting either, so the guard doesn't double-remove
/// or leave the answered id behind.
#[tokio::test]
async fn an_answered_request_leaves_nothing_waiting() {
    let (peer, mut output) = connect();
    let asking = tokio::spawn({
        let peer = peer.clone();
        async move { peer.request("fs/read_text_file", json!({})).await }
    });
    let sent = next(&mut output).await;
    let reply = format!("{}\n", json!({ "jsonrpc": "2.0", "id": sent["id"], "result": {} }));
    let (incoming, _server) = mpsc::channel(1);
    read_input(reply.as_bytes(), &peer, incoming).await;
    asking.await.expect("joined").expect("answered");
    assert_eq!(peer.waiting(), 0);
}
