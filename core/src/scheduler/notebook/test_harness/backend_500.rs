//! A backend that answers HTTP 500, for the scripted model (issue 1113).

use kastellan_llm_router::{ChatMessage, ChatRequest, Router, RouterConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::scheduler::agent::AgentError;

/// How many bytes of `request` its head says it has in all (the head, the
/// blank line and `Content-Length` bytes of body), or `None` while the head
/// has not arrived whole. Pure.
fn request_len(request: &[u8]) -> Option<usize> {
    let head_end = request.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let head = String::from_utf8_lossy(&request[..head_end]).to_ascii_lowercase();
    let body = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|n| n.trim().parse::<usize>().ok())
        .unwrap_or(0);
    Some(head_end + body)
}

/// A genuine HTTP 500 out of the real router, with `body` as the response's
/// body: a listener that reads one request whole and answers it.
///
/// Real for the reason [`super::real_request_timeout`] is. The loop decides
/// on the router's own error (its status, and the body as the router kept
/// it), and a hand-built error could differ from what production makes.
pub(crate) async fn real_http_500(body: &str) -> AgentError {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let response = format!(
        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let serve = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.expect("accept");
        // Read the request to its end first: a server that answers and
        // closes while the client still writes can reset the connection.
        let mut request = Vec::new();
        let mut chunk = [0u8; 4096];
        while !request_len(&request).is_some_and(|len| request.len() >= len) {
            let n = sock.read(&mut chunk).await.expect("read the request");
            assert!(n > 0, "the client closed before its request was whole");
            request.extend_from_slice(&chunk[..n]);
        }
        sock.write_all(response.as_bytes()).await.expect("write the response");
        // A close that fails is not the fixture's to judge: the client may
        // have read the whole response and closed first (`ENOTCONN` on
        // macOS). What arrived is checked on the client's side, below.
        let _ = sock.shutdown().await;
    });
    let router = Router::new(RouterConfig { local_url: url, timeout: std::time::Duration::from_secs(10), ..Default::default() })
        .expect("router");
    let request = ChatRequest::new("m", vec![ChatMessage::user("hi")]);
    let err = router.send(&request).await.expect_err("a 500 is an error");
    serve.await.expect("the listener answered");
    let err = AgentError::Router(err);
    assert!(err.to_string().starts_with("router: backend returned HTTP 500: "), "fixture must be the router's own HTTP 500: {err}");
    err
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_whole_when_its_head_and_its_stated_body_have_arrived() {
        assert_eq!(request_len(b"POST / HTTP/1.1\r\nHost: x\r\n"), None, "the head is not whole");
        assert_eq!(request_len(b"GET / HTTP/1.1\r\n\r\n"), Some(18), "no body stated");
        let post = b"POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nhe";
        assert_eq!(request_len(post), Some(post.len() + 3), "three bytes of the body are still to come");
        let whole = b"POST / HTTP/1.1\r\ncontent-length: 2\r\n\r\nhi";
        assert_eq!(request_len(whole), Some(whole.len()), "header names in any case");
    }

    /// The router keeps the body as it came, the line break at its end too.
    #[tokio::test]
    async fn the_body_reaches_the_error_as_the_backend_sent_it() {
        let body = "{\"error\":{\"message\":\"invalid tool call\"}}\n";
        let err = real_http_500(body).await;
        assert_eq!(err.to_string(), format!("router: backend returned HTTP 500: {body}"));
    }
}
