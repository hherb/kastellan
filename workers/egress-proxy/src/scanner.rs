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

use kastellan_leak_scan::{
    parse_hashes, read_hashes_file, HashesError, LeakHit, RollingMatcher, SecretFingerprint,
};

/// What scanning one chunk found.
#[derive(Debug, PartialEq, Eq)]
pub enum Scan {
    /// None of the provisioned secrets: the chunk may be forwarded.
    Clean,
    /// A provisioned secret. The chunk must not be forwarded.
    Leak(LeakHit),
    /// The fingerprint file is there and cannot be used, so nobody knows what to
    /// look for. The chunk must not be forwarded either (issue 1133): the file
    /// may name a secret that this very chunk holds.
    Unavailable(HashesError),
}

/// The scan state of one direction of one connection.
pub struct Scanner {
    /// `None` disables scanning entirely.
    path: Option<PathBuf>,
    /// The file as last read **and understood**, to parse it only when it changed.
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
    /// the chunk was read and before it is forwarded; forward it only on
    /// [`Scan::Clean`].
    pub fn feed(&mut self, chunk: &[u8]) -> Scan {
        match self.refresh() {
            Err(e) => Scan::Unavailable(e),
            Ok(Some(hit)) => Scan::Leak(hit),
            Ok(None) => self.matcher.feed(chunk).map_or(Scan::Clean, Scan::Leak),
        }
    }

    /// Take over what the host added to the file. `Ok(Some)` is a hit in the
    /// bytes already seen, which the matcher looks through again.
    ///
    /// Two cases must not be confused:
    /// - **The file is not there.** Nothing was provisioned, or the scratch dir is
    ///   being taken down. Nothing is added and nothing known is forgotten.
    /// - **The file is there and cannot be used** (unreadable, not its JSON, a
    ///   version or an entry this build does not know). That is an error. The core
    ///   replaces the file by a rename, so a reader never sees it half-written:
    ///   a file that cannot be used is a fault, never a moment in a write.
    fn refresh(&mut self) -> Result<Option<LeakHit>, HashesError> {
        let Some(path) = self.path.as_ref() else {
            return Ok(None);
        };
        let Some(raw) = read_hashes_file(path)? else {
            return Ok(None);
        };
        if raw == self.raw {
            return Ok(None);
        }
        // Parse before `raw` is kept: text we could not use must not count as
        // "seen", or the next chunk would pass as if the file were unchanged.
        let provisioned = parse_hashes(&raw)?;
        self.raw = raw;
        let before = self.known.len();
        for fp in provisioned {
            if !self.known.contains(&fp) {
                self.known.push(fp);
            }
        }
        if self.known.len() == before {
            return Ok(None);
        }
        Ok(self.matcher.replace_patterns(self.known.clone()))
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

    fn hit(scan: Scan) -> LeakHit {
        match scan {
            Scan::Leak(hit) => hit,
            other => panic!("expected a leak, got {other:?}"),
        }
    }

    #[test]
    fn a_file_that_appears_later_is_picked_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret_hashes.json");
        let mut s = Scanner::new(Some(&path));
        assert_eq!(s.feed(b"hello "), Scan::Clean);
        write(&path, &[FIRST]);
        assert_eq!(hit(s.feed(FIRST)).offset, 6);
    }

    #[test]
    fn a_secret_split_around_an_addition_is_still_caught() {
        // Otherwise a worker could send half, cause an addition, send the rest.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret_hashes.json");
        write(&path, &[FIRST]);
        let mut s = Scanner::new(Some(&path));
        assert_eq!(s.feed(b"some text before it: "), Scan::Clean);
        assert_eq!(s.feed(&FIRST[..9]), Scan::Clean);
        write(&path, &[FIRST, SECOND]);
        assert_eq!(hit(s.feed(&FIRST[9..])).offset, 21);
    }

    #[test]
    fn a_file_that_goes_away_or_empty_does_not_turn_the_scan_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret_hashes.json");
        for spoil in [
            (|p| std::fs::remove_file(p).unwrap()) as fn(&Path),
            |p| write(p, &[]),
        ] {
            write(&path, &[FIRST]);
            let mut s = Scanner::new(Some(&path));
            assert_eq!(s.feed(b"x"), Scan::Clean);
            spoil(&path);
            assert_eq!(hit(s.feed(FIRST)).offset, 1);
        }
    }

    #[test]
    fn a_file_that_cannot_be_used_is_said_and_never_read_as_empty() {
        // Each of these was read as "nothing provisioned" (issue 1133).
        let entry = r#"{"len":9,"fp64":"zz","sha256":"short"}"#;
        let cases: [(String, HashesError); 3] = [
            ("not json".into(), HashesError::Malformed { line: 1, column: 2 }),
            (r#"{"version":2,"secrets":[]}"#.into(), HashesError::UnknownVersion(2)),
            (
                format!(r#"{{"version":1,"secrets":[{entry}]}}"#),
                HashesError::BadEntry { index: 0 },
            ),
        ];
        for (text, why) in cases {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("secret_hashes.json");
            std::fs::write(&path, &text).unwrap();
            // From the first chunk on, also one that holds no secret.
            let mut s = Scanner::new(Some(&path));
            assert_eq!(s.feed(b"harmless"), Scan::Unavailable(why.clone()), "{text}");
            // And again: the unusable text is not remembered as "seen".
            assert_eq!(s.feed(b"harmless"), Scan::Unavailable(why), "{text}");
        }
    }

    #[test]
    fn a_file_that_goes_bad_during_a_connection_stops_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret_hashes.json");
        write(&path, &[FIRST]);
        let mut s = Scanner::new(Some(&path));
        assert_eq!(s.feed(b"x"), Scan::Clean);
        std::fs::write(&path, "{").unwrap();
        assert!(matches!(s.feed(b"y"), Scan::Unavailable(_)));
        // Mended, the scan goes on and has forgotten nothing.
        write(&path, &[FIRST]);
        // (Offset 1: the chunk `y` was refused, so it was never part of the stream.)
        assert_eq!(hit(s.feed(FIRST)).offset, 1);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_a_file_that_is_not_there() {
        let dir = tempfile::tempdir().unwrap();
        // A directory in the file's place: there, and unreadable.
        let path = dir.path().join("secret_hashes.json");
        std::fs::create_dir(&path).unwrap();
        let mut s = Scanner::new(Some(&path));
        assert!(matches!(s.feed(b"x"), Scan::Unavailable(HashesError::Unreadable(_))));
    }

    #[test]
    fn no_path_means_no_scan() {
        assert_eq!(Scanner::new(None).feed(FIRST), Scan::Clean);
    }
}
