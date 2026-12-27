//! The relay for a connection the proxy does **not** TLS-terminate: plain `http`
//! to a declared local endpoint, any other non-TLS bytes a worker sends, and
//! every connection of a worker whose TLS we leave alone (`disable_mitm`).
//!
//! It scans for the provisioned secrets as the TLS path does
//! (`mitm::relay::scan_relay`): both directions, and *before* a chunk is
//! forwarded, so the chunk that completes a secret is never relayed. Without
//! this a compromised worker could skip the scan by not speaking TLS (issue
//! 1124, item 2). What it cannot see is the same as there, too: an encoded or
//! encrypted secret. On a TLS connection left alone the scan reads ciphertext
//! and finds nothing; it runs anyway, because the only way to tell the two apart
//! here is the first byte, and the worker chooses that byte.
//!
//! **Why not `scan_relay` itself.** That one ends when *both* sides have closed.
//! This one ends when the origin has sent all it will, whether or not the worker
//! lets go of its socket. The proxy serves one connection at a time, so a relay
//! that waited for the worker would block every later connection behind one left
//! open. (An origin that stays open and silent still holds it: issue 242.)

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::mitm::relay::{Direction, LeakReport, RELAY_BUF};
use crate::scanner::Scanner;

/// Relay `client` (the worker) ↔ `upstream` (the origin) until the origin has sent
/// all it will, or one of the secrets in the file `secrets` is seen. `Some` is a
/// leak: both connections are then already shut, and the caller reports the block.
/// Transport errors end the relay without a word, as they always have here: the
/// allow decision is out and the worker sees its connection close.
///
/// One thread per direction, so a slow reader on one side does not stall the
/// other.
pub fn tunnel(
    client: UnixStream,
    upstream: TcpStream,
    secrets: Option<&Path>,
) -> Option<LeakReport> {
    let (Ok(mut client_read), Ok(mut upstream_read)) = (client.try_clone(), upstream.try_clone())
    else {
        return None;
    };
    std::thread::scope(|s| {
        let request = s.spawn(|| {
            let leak = relay(&mut client_read, &mut &upstream, secrets, Direction::Request);
            match leak {
                // Close both, so the response direction below ends as well.
                Some(_) => close_both(&client, &upstream),
                // Half-close: the origin sees the end of the request while its
                // response is still on the way back.
                None => drop(upstream.shutdown(Shutdown::Write)),
            }
            leak
        });
        let response = relay(&mut upstream_read, &mut &client, secrets, Direction::Response);
        // A leak, or the origin is done. Closing all of both connections is what
        // ends the request thread wherever it waits: reading from a worker that
        // keeps its socket open, or writing to an origin that has half-closed and
        // reads no more.
        close_both(&client, &upstream);
        // A panic in the request thread is not a clean tunnel: let it through.
        let request = request.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
        request.or(response)
    })
}

/// End both connections in both directions. Errors mean "already closed".
fn close_both(client: &UnixStream, upstream: &TcpStream) {
    let _ = client.shutdown(Shutdown::Both);
    let _ = upstream.shutdown(Shutdown::Both);
}

/// Copy `from` → `to` until the end of the stream, a transport error, or a leak
/// (`Some`, with the completing chunk not written).
fn relay(
    from: &mut (impl Read + ?Sized),
    to: &mut (impl Write + ?Sized),
    secrets: Option<&Path>,
    direction: Direction,
) -> Option<LeakReport> {
    let mut scanner = Scanner::new(secrets);
    let mut buf = vec![0u8; RELAY_BUF];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return None,
            Ok(n) => n,
            // A signal arrived before any byte did; nothing is lost.
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        if let Some(hit) = scanner.feed(&buf[..n]) {
            return Some(LeakReport { sha256_hex: hit.sha256_hex, offset: hit.offset, direction });
        }
        if to.write_all(&buf[..n]).is_err() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Yields its script one entry per `read`.
    struct Script(Vec<std::io::Result<&'static [u8]>>);
    impl Read for Script {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let bytes = self.0.remove(0)?;
            buf[..bytes.len()].copy_from_slice(bytes);
            Ok(bytes.len())
        }
    }

    #[test]
    fn a_signal_during_a_read_does_not_end_the_relay() {
        let mut from =
            Script(vec![Ok(b"one "), Err(ErrorKind::Interrupted.into()), Ok(b"two")]);
        let mut to = Vec::new();
        assert!(relay(&mut from, &mut to, None, Direction::Request).is_none());
        assert_eq!(to, b"one two");
    }
}
