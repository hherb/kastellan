//! The two pure helpers the mock backend of `router_agent_mock_e2e.rs` reads
//! a request with: where the headers end, and how long the body is. Their
//! own file to keep that one under the 500-line cap.

/// The index of the blank line that ends the headers, if `buf` holds it yet.
pub(super) fn find_double_crlf(buf: &[u8]) -> Option<usize> {
    if buf.len() < 4 {
        return None;
    }
    for i in 0..(buf.len() - 3) {
        if &buf[i..i + 4] == b"\r\n\r\n" {
            return Some(i);
        }
    }
    None
}

/// The `Content-Length` header's value, if `headers` has one that parses.
pub(super) fn header_content_length(headers: &str) -> Option<usize> {
    for line in headers.lines() {
        let mut parts = line.splitn(2, ':');
        let Some(name) = parts.next() else { continue };
        let Some(value) = parts.next() else { continue };
        if name.trim().eq_ignore_ascii_case("content-length") {
            return value.trim().parse().ok();
        }
    }
    None
}
