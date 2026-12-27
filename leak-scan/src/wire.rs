//! The on-disk `secret_hashes.json` provisioning shape. `core` writes it into
//! the sidecar scratch dir; the proxy re-reads it for every chunk it relays. The
//! hex string encoding for `fp64`/`sha256` avoids JSON `u64`-precision pitfalls
//! and keeps the file human-auditable.
//!
//! **Reading is strict** (issue 1133). A file that is not there means "nothing
//! provisioned". A file that is there and cannot be used is an error, for both
//! readers: read as "nothing provisioned" it turned the scan off, and the audit
//! row of the connection then read the same as "scanned and clean". The rule
//! lives here, in [`read_hashes_file`] and [`parse_hashes`], so that the proxy
//! and the core cannot come to differ on it.

use serde::{Deserialize, Serialize};

use crate::fingerprint::SecretFingerprint;

/// File envelope. `version` lets a future format change be detected rather than
/// silently mis-parsed.
#[derive(Serialize, Deserialize)]
struct HashesFile {
    version: u32,
    secrets: Vec<WireFp>,
}

/// Wire form of one fingerprint: `len` plus hex-encoded `fp64` (16 hex chars)
/// and `sha256` (64 hex chars).
#[derive(Serialize, Deserialize)]
struct WireFp {
    len: usize,
    fp64: String,
    sha256: String,
}

const VERSION: u32 = 1;

/// Serialize fingerprints to the `secret_hashes.json` string.
pub fn serialize_hashes(fps: &[SecretFingerprint]) -> String {
    let secrets = fps
        .iter()
        .map(|f| WireFp {
            len: f.len,
            fp64: format!("{:016x}", f.fp64),
            sha256: hex32(&f.sha256),
        })
        .collect();
    let file = HashesFile {
        version: VERSION,
        secrets,
    };
    serde_json::to_string(&file).expect("HashesFile serialization never fails")
}

/// Why a `secret_hashes.json` cannot be used.
///
/// The text of an error says **nothing of the file's content**: it goes into
/// `audit_log` and the daemon log, and the file holds the hash and the exact
/// length of every provisioned secret. That is why a JSON error carries only
/// where it is, and never serde's own message (which can quote the value).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HashesError {
    /// The file is there and could not be read. Holds the OS's words for it
    /// (`Too many open files (os error 24)`).
    Unreadable(String),
    /// Not the JSON that [`serialize_hashes`] writes; `line` and `column` say
    /// where the reading stopped (both count from 1; an empty file is 1, 0).
    Malformed { line: usize, column: usize },
    /// A `version` this build does not know. The usual cause: core and proxy
    /// binaries of different builds.
    UnknownVersion(u32),
    /// The entry at `index` (counted from 0) has a length outside the scannable
    /// range, or a hash that is not hex of the right width.
    BadEntry { index: usize },
}

impl std::fmt::Display for HashesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HashesError::Unreadable(why) => write!(f, "the fingerprint file cannot be read: {why}"),
            HashesError::Malformed { line, column } => write!(
                f,
                "the fingerprint file is not the JSON it should be (line {line}, column {column})"
            ),
            HashesError::UnknownVersion(v) => write!(
                f,
                "the fingerprint file has version {v}, this build reads version {VERSION}"
            ),
            HashesError::BadEntry { index } => {
                write!(f, "the fingerprint file's entry {index} is malformed")
            }
        }
    }
}

impl std::error::Error for HashesError {}

/// Read the fingerprint file at `path`. `Ok(None)` is the one case that means
/// "nothing was provisioned": **the file is not there**. Every other failure to
/// read it is an error, because a file we cannot read may name secrets.
pub fn read_hashes_file(path: &std::path::Path) -> Result<Option<String>, HashesError> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(HashesError::Unreadable(e.to_string())),
    }
}

/// Parse the `secret_hashes.json` string. Strict: anything [`serialize_hashes`]
/// would not have written is an error for the whole file, one malformed entry
/// among good ones included. A reader that skipped what it could not read would
/// scan for fewer secrets than were provisioned, and nothing would say so.
///
/// It never panics and never allocates by what the file claims: an entry's
/// `len` is checked against the scannable range before anything is sized by it.
pub fn parse_hashes(s: &str) -> Result<Vec<SecretFingerprint>, HashesError> {
    let file = serde_json::from_str::<HashesFile>(s).map_err(|e| HashesError::Malformed {
        line: e.line(),
        column: e.column(),
    })?;
    if file.version != VERSION {
        return Err(HashesError::UnknownVersion(file.version));
    }
    file.secrets
        .into_iter()
        .enumerate()
        .map(|(index, w)| decode_one(w).ok_or(HashesError::BadEntry { index }))
        .collect()
}

fn decode_one(w: WireFp) -> Option<SecretFingerprint> {
    // Reject any entry whose length is outside the fingerprintable range. `len`
    // sizes the scanning side's ring buffer (`maxLen + 1`), so a corrupt/oversized
    // value must not drive a large allocation.
    if w.len < crate::fingerprint::MIN_SECRET_LEN || w.len > crate::fingerprint::MAX_SECRET_LEN {
        return None;
    }
    // `from_str_radix` takes a sign and any width; the file has exactly 16 digits.
    if w.fp64.len() != 16 || !w.fp64.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let fp64 = u64::from_str_radix(&w.fp64, 16).ok()?;
    let sha256 = dehex32(&w.sha256)?;
    Some(SecretFingerprint {
        len: w.len,
        fp64,
        sha256,
    })
}

fn hex32(bytes: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn dehex32(s: &str) -> Option<[u8; 32]> {
    // ASCII first: slicing below is by byte, and would panic inside a character.
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fingerprint::fingerprint_value;

    /// One well-formed entry, as text.
    fn good_entry() -> String {
        format!(r#"{{"len":9,"fp64":"0000000000000001","sha256":"{}"}}"#, "ab".repeat(32))
    }

    #[test]
    fn round_trips() {
        let fps = vec![
            fingerprint_value(b"first-secret-value").unwrap(),
            fingerprint_value(b"second-secret-value-xyz").unwrap(),
        ];
        assert_eq!(parse_hashes(&serialize_hashes(&fps)), Ok(fps));
    }

    #[test]
    fn empty_round_trips() {
        assert_eq!(parse_hashes(&serialize_hashes(&[])), Ok(Vec::new()));
    }

    #[test]
    fn text_that_is_not_the_files_json_is_an_error_that_says_where() {
        assert_eq!(parse_hashes("?"), Err(HashesError::Malformed { line: 1, column: 1 }));
        // `n` could begin `null`, so the reading stops one character later.
        assert_eq!(parse_hashes("not json"), Err(HashesError::Malformed { line: 1, column: 2 }));
        // What a reader sees between a truncate and a write that is not atomic.
        assert_eq!(parse_hashes(""), Err(HashesError::Malformed { line: 1, column: 0 }));
        // JSON, but not this file's shape.
        assert!(matches!(parse_hashes(r#"{"version":1}"#), Err(HashesError::Malformed { .. })));
    }

    #[test]
    fn an_unknown_version_is_an_error_that_names_it() {
        assert_eq!(
            parse_hashes(r#"{"version":999,"secrets":[]}"#),
            Err(HashesError::UnknownVersion(999))
        );
    }

    #[test]
    fn one_malformed_entry_refuses_the_whole_file() {
        // The good entry before it is not returned: a partial list would be
        // scanned as if it were the whole one.
        let s = format!(
            r#"{{"version":1,"secrets":[{},{{"len":9,"fp64":"zz","sha256":"short"}}]}}"#,
            good_entry()
        );
        assert_eq!(parse_hashes(&s), Err(HashesError::BadEntry { index: 1 }));
    }

    #[test]
    fn a_length_outside_the_scannable_range_is_refused_not_allocated() {
        // `len` sizes the scanner's ring buffer, so it is checked before use.
        let sha = "ab".repeat(32);
        for len in ["7", "16385", "9999999999"] {
            let s = format!(
                r#"{{"version":1,"secrets":[{{"len":{len},"fp64":"0000000000000001","sha256":"{sha}"}}]}}"#
            );
            assert_eq!(parse_hashes(&s), Err(HashesError::BadEntry { index: 0 }), "len {len}");
        }
    }

    #[test]
    fn a_hash_that_is_not_hex_of_the_right_width_is_refused() {
        let sha = "ab".repeat(32);
        let non_ascii = format!("a{}a", "é".repeat(31)); // 64 bytes, no even boundary
        assert_eq!(non_ascii.len(), 64);
        for (fp64, sha256) in [
            ("1", sha.as_str()),                 // too short
            ("+000000000000001", sha.as_str()),  // a sign is not a digit
            ("0000000000000001", &sha[..62]),    // too short
            ("0000000000000001", non_ascii.as_str()), // must not panic on the slice
        ] {
            let s = format!(
                r#"{{"version":1,"secrets":[{{"len":9,"fp64":"{fp64}","sha256":"{sha256}"}}]}}"#
            );
            assert_eq!(parse_hashes(&s), Err(HashesError::BadEntry { index: 0 }), "{fp64} {sha256}");
        }
    }

    #[test]
    fn an_error_never_quotes_the_file() {
        // serde's own message would: `invalid type: string "…", expected u32`.
        let s = r#"{"version":"sha256-of-a-secret","secrets":[]}"#;
        let msg = parse_hashes(s).unwrap_err().to_string();
        assert!(!msg.contains("sha256-of-a-secret"), "{msg}");
        assert!(msg.contains("line 1"), "{msg}");
    }

    #[test]
    fn only_a_file_that_is_not_there_reads_as_nothing_provisioned() {
        let dir = std::env::temp_dir().join(format!("kastellan-wire-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secret_hashes.json");

        assert_eq!(read_hashes_file(&path), Ok(None));
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(read_hashes_file(&path), Ok(Some("{}".to_string())));
        // A directory in the file's place: there, and unreadable.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(matches!(read_hashes_file(&path), Err(HashesError::Unreadable(_))));
        // Bytes that are not text.
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(matches!(read_hashes_file(&path), Err(HashesError::Unreadable(_))));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
