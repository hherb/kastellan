//! One direction of a connection, scanned for the secrets the host provisioned
//! **so far**. Both relays use it (`mitm::relay` for the TLS we terminate,
//! `tunnel` for everything else), and so does the CONNECT line.
//!
//! The host adds a call's secrets to `secret_hashes.json` right before it hands
//! the call to the worker, and a connection can be older than that: a compromised
//! worker need only open one while it starts. So the file is read again for every
//! chunk, not once per connection. The order makes that complete: the fingerprint
//! is in the file before the worker has the value, so any chunk that holds a byte
//! of it was read after.

use std::path::{Path, PathBuf};

use kastellan_leak_scan::{parse_hashes, LeakHit, RollingMatcher, SecretFingerprint};

/// The scan state of one direction of one connection.
pub struct Scanner {
    /// `None` disables scanning entirely.
    path: Option<PathBuf>,
    /// The file as last read, to parse it only when it changed.
    raw: String,
    known: Vec<SecretFingerprint>,
    matcher: RollingMatcher,
}

impl Scanner {
    pub fn new(path: Option<&Path>) -> Self {
        Scanner {
            path: path.map(Path::to_path_buf),
            raw: String::new(),
            known: Vec::new(),
            matcher: RollingMatcher::new(Vec::new()),
        }
    }

    /// Scan the next chunk, for every secret provisioned by now. Call it after
    /// the chunk was read and before it is forwarded.
    pub fn feed(&mut self, chunk: &[u8]) -> Option<LeakHit> {
        self.refresh().or_else(|| self.matcher.feed(chunk))
    }

    /// Take over what the host added to the file. Never forgets: a file that is
    /// missing, unreadable or corrupt adds nothing and removes nothing. A hit is
    /// one in the bytes already seen, which the matcher looks through again.
    fn refresh(&mut self) -> Option<LeakHit> {
        let raw = std::fs::read_to_string(self.path.as_ref()?).ok()?;
        if raw == self.raw {
            return None;
        }
        let before = self.known.len();
        for fp in parse_hashes(&raw) {
            if !self.known.contains(&fp) {
                self.known.push(fp);
            }
        }
        self.raw = raw;
        if self.known.len() == before {
            return None;
        }
        self.matcher.replace_patterns(self.known.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kastellan_leak_scan::{fingerprint_value, serialize_hashes};

    const FIRST: &[u8] = b"first-secret-value";
    const SECOND: &[u8] = b"second-and-longer-secret-value";

    fn write(path: &Path, secrets: &[&[u8]]) {
        let fps: Vec<_> = secrets.iter().map(|s| fingerprint_value(s).unwrap()).collect();
        std::fs::write(path, serialize_hashes(&fps)).unwrap();
    }

    #[test]
    fn a_file_that_appears_later_is_picked_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret_hashes.json");
        let mut s = Scanner::new(Some(&path));
        assert!(s.feed(b"hello ").is_none());
        write(&path, &[FIRST]);
        assert_eq!(s.feed(FIRST).expect("hit").offset, 6);
    }

    #[test]
    fn a_secret_split_around_an_addition_is_still_caught() {
        // Otherwise a worker could send half, cause an addition, send the rest.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret_hashes.json");
        write(&path, &[FIRST]);
        let mut s = Scanner::new(Some(&path));
        assert!(s.feed(b"some text before it: ").is_none());
        assert!(s.feed(&FIRST[..9]).is_none());
        write(&path, &[FIRST, SECOND]);
        assert_eq!(s.feed(&FIRST[9..]).expect("hit").offset, 21);
    }

    #[test]
    fn a_file_that_goes_bad_does_not_turn_the_scan_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret_hashes.json");
        for spoil in [
            (|p| std::fs::remove_file(p).unwrap()) as fn(&Path),
            |p| std::fs::write(p, "not json").unwrap(),
            |p| write(p, &[]),
        ] {
            write(&path, &[FIRST]);
            let mut s = Scanner::new(Some(&path));
            assert!(s.feed(b"x").is_none());
            spoil(&path);
            assert!(s.feed(FIRST).is_some());
        }
    }

    #[test]
    fn no_path_means_no_scan() {
        assert!(Scanner::new(None).feed(FIRST).is_none());
    }
}
