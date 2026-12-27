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
use std::sync::atomic::{AtomicBool, Ordering};

use crate::mitm::relay::{stop_for, Direction, Stop, RELAY_BUF};
use crate::scanner::Scanner;

/// Relay `client` (the worker) ↔ `upstream` (the origin) until the origin has sent
/// all it will, or the relay ends the connection itself.
///
/// - `Ok(None)`: the origin is done, and every byte was scanned and relayed.
/// - `Ok(Some(stop))`: the relay ended it, for a secret in the file `secrets` or
///   because that file cannot be used ([`Stop`]). Both connections are then shut,
///   and the caller reports the block.
/// - `Err(what)`: the transport failed (issue 1134). The allow decision is out by
///   now, so without this the audit log showed a connection that went well: a
///   service that resets every request looked the same as one that answered. The
///   caller reports it as `tunnel_failed: …`, as the TLS path does with
///   `mitm_failed: …`.
///
/// One thread per direction, so a slow reader on one side does not stall the
/// other.
pub fn tunnel(
    client: UnixStream,
    upstream: TcpStream,
    secrets: Option<&Path>,
) -> Result<Option<Stop>, String> {
    // Without a second handle on each socket no byte can be relayed at all.
    let mut client_read =
        client.try_clone().map_err(|e| format!("clone the worker's socket: {e}"))?;
    let mut upstream_read =
        upstream.try_clone().map_err(|e| format!("clone the origin's socket: {e}"))?;
    // Set by whichever direction ends the tunnel, before it closes the sockets.
    // The other direction then fails on a socket we closed ourselves, and that
    // failure is not a finding (`ended`).
    let closing = AtomicBool::new(false);
    std::thread::scope(|s| {
        let request = s.spawn(|| {
            let end = relay(&mut client_read, &mut &upstream, secrets, Direction::Request, &closing);
            match &end {
                // Close both, so the response direction below ends as well.
                Ok(Some(_)) => close_both(&client, &upstream, &closing),
                // Half-close: the origin sees the end of the request while its
                // response is still on the way back. After a transport error too:
                // an origin that stopped reading may still be answering.
                Ok(None) | Err(_) => drop(upstream.shutdown(Shutdown::Write)),
            }
            end
        });
        let response =
            relay(&mut upstream_read, &mut &client, secrets, Direction::Response, &closing);
        // A stop, a failure, or the origin is done. Closing all of both
        // connections is what ends the request thread wherever it waits: reading
        // from a worker that keeps its socket open, or writing to an origin that
        // has half-closed and reads no more.
        close_both(&client, &upstream, &closing);
        // A panic in the request thread is not a clean tunnel: let it through.
        let request = request.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
        outcome(request, response)
    })
}

/// One outcome from the two directions'. A stop outranks a transport failure
/// (the block is the security event; the request's comes first, as it is the way
/// out). Two failures are both said: they are usually one event seen twice.
fn outcome(
    request: Result<Option<Stop>, String>,
    response: Result<Option<Stop>, String>,
) -> Result<Option<Stop>, String> {
    match (request, response) {
        (Ok(Some(stop)), _) | (_, Ok(Some(stop))) => Ok(Some(stop)),
        (Err(a), Err(b)) => Err(format!("{a}; {b}")),
        (Err(e), Ok(None)) | (Ok(None), Err(e)) => Err(e),
        (Ok(None), Ok(None)) => Ok(None),
    }
}

/// End both connections in both directions, having said so in `closing` first.
/// Errors mean "already closed".
fn close_both(client: &UnixStream, upstream: &TcpStream, closing: &AtomicBool) {
    closing.store(true, Ordering::SeqCst);
    let _ = client.shutdown(Shutdown::Both);
    let _ = upstream.shutdown(Shutdown::Both);
}

/// What a transport error means for the direction that met it. Once the other
/// direction has closed the sockets (`closing`), a failed read or write here is
/// that close seen from this side, so the direction just ends. Before that it is
/// a failure of its own, and is reported.
///
/// The flag is set *before* the sockets are shut, so an error that the shutdown
/// caused always finds it set.
fn ended(closing: &AtomicBool, failure: String) -> Result<Option<Stop>, String> {
    if closing.load(Ordering::SeqCst) {
        Ok(None)
    } else {
        Err(failure)
    }
}

/// Copy `from` → `to` until the end of the stream (`Ok(None)`), a [`Stop`]
/// (`Ok(Some)`, with the chunk in hand not written), or a transport error
/// (see [`ended`]).
fn relay(
    from: &mut (impl Read + ?Sized),
    to: &mut (impl Write + ?Sized),
    secrets: Option<&Path>,
    direction: Direction,
    closing: &AtomicBool,
) -> Result<Option<Stop>, String> {
    let dir = direction.as_str();
    let mut scanner = Scanner::new(secrets);
    let mut buf = vec![0u8; RELAY_BUF];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(None),
            Ok(n) => n,
            // A signal arrived before any byte did; nothing is lost.
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return ended(closing, format!("relay {dir} read: {e}")),
        };
        if let Some(stop) = stop_for(scanner.feed(&buf[..n]), direction) {
            return Ok(Some(stop));
        }
        if let Err(e) = to.write_all(&buf[..n]) {
            return ended(closing, format!("relay {dir} write: {e}"));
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

    /// Takes nothing: every write fails.
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn open() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn a_signal_during_a_read_does_not_end_the_relay() {
        let mut from =
            Script(vec![Ok(b"one "), Err(ErrorKind::Interrupted.into()), Ok(b"two")]);
        let mut to = Vec::new();
        assert_eq!(relay(&mut from, &mut to, None, Direction::Request, &open()), Ok(None));
        assert_eq!(to, b"one two");
    }

    #[test]
    fn a_failed_read_is_said_with_its_direction() {
        let mut from = Script(vec![Ok(b"one"), Err(ErrorKind::ConnectionReset.into())]);
        let mut to = Vec::new();
        let end = relay(&mut from, &mut to, None, Direction::Response, &open());
        assert_eq!(end, Err("relay response read: connection reset".to_string()));
        assert_eq!(to, b"one", "what came before the failure was relayed");
    }

    #[test]
    fn a_failed_write_is_said_with_its_direction() {
        let mut from = Script(vec![Ok(b"one")]);
        let end = relay(&mut from, &mut Broken, None, Direction::Request, &open());
        assert_eq!(end, Err("relay request write: broken pipe".to_string()));
    }

    #[test]
    fn a_failure_on_a_socket_we_closed_ourselves_is_not_a_finding() {
        // The other direction ended the tunnel and shut both sockets.
        let closing = AtomicBool::new(true);
        let mut from = Script(vec![Err(ErrorKind::ConnectionReset.into())]);
        assert_eq!(relay(&mut from, &mut Vec::new(), None, Direction::Request, &closing), Ok(None));
        let mut from = Script(vec![Ok(b"one")]);
        assert_eq!(relay(&mut from, &mut Broken, None, Direction::Response, &closing), Ok(None));
    }

    #[test]
    fn a_stop_outranks_a_failure_and_two_failures_are_both_said() {
        let stop = || Stop::ScanUnavailable(kastellan_leak_scan::HashesError::UnknownVersion(2));
        let fail = |s: &str| Err(s.to_string());
        assert_eq!(outcome(Ok(None), Ok(None)), Ok(None));
        assert_eq!(outcome(Ok(Some(stop())), fail("b")), Ok(Some(stop())));
        assert_eq!(outcome(fail("a"), Ok(Some(stop()))), Ok(Some(stop())));
        assert_eq!(outcome(fail("a"), Ok(None)), fail("a"));
        assert_eq!(outcome(Ok(None), fail("b")), fail("b"));
        assert_eq!(outcome(fail("a"), fail("b")), fail("a; b"));
    }
}
