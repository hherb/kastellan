//! The on-disk `secret_hashes.json` provisioning shape. `core` writes it into
//! the sidecar scratch dir; the proxy re-reads it for every chunk it relays. The
//! hex string encoding for `fp64`/`sha256` avoids JSON `u64`-precision pitfalls
//! and keeps the file human-auditable.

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

/// Parse the `secret_hashes.json` string. Lenient: a malformed file, an unknown
/// version, or a malformed entry yields an empty/partial list rather than an
/// error — a missing or corrupt provisioning file must degrade to "no scanning",
/// never crash the proxy mid-connection.
pub fn parse_hashes(s: &str) -> Vec<SecretFingerprint> {
    let Ok(file) = serde_json::from_str::<HashesFile>(s) else {
        return Vec::new();
    };
    if file.version != VERSION {
        return Vec::new();
    }
    file.secrets.into_iter().filter_map(decode_one).collect()
}

fn decode_one(w: WireFp) -> Option<SecretFingerprint> {
    // Reject any entry whose length is outside the fingerprintable range. `len`
    // sizes the scanning side's ring buffer (`maxLen + 1`), so a corrupt/oversized
    // value must not drive a large allocation — degrade to skipping the entry.
    if w.len < crate::fingerprint::MIN_SECRET_LEN || w.len > crate::fingerprint::MAX_SECRET_LEN {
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

    #[test]
    fn a_non_ascii_hash_is_skipped_not_a_panic() {
        let sha256 = format!("a{}a", "é".repeat(31)); // 64 bytes, no even boundary
        assert_eq!(sha256.len(), 64);
        let s = format!(
            r#"{{"version":1,"secrets":[{{"len":9,"fp64":"0000000000000001","sha256":"{sha256}"}}]}}"#
        );
        assert!(parse_hashes(&s).is_empty());
    }

    #[test]
    fn round_trips() {
        let fps = vec![
            fingerprint_value(b"first-secret-value").unwrap(),
            fingerprint_value(b"second-secret-value-xyz").unwrap(),
        ];
        let s = serialize_hashes(&fps);
        let back = parse_hashes(&s);
        assert_eq!(back, fps);
    }

    #[test]
    fn empty_round_trips() {
        assert_eq!(parse_hashes(&serialize_hashes(&[])), Vec::new());
    }

    #[test]
    fn garbage_yields_empty() {
        assert!(parse_hashes("not json").is_empty());
        assert!(parse_hashes(r#"{"version":999,"secrets":[]}"#).is_empty());
    }

    #[test]
    fn malformed_entry_is_skipped_not_fatal() {
        let s = r#"{"version":1,"secrets":[{"len":5,"fp64":"zz","sha256":"short"}]}"#;
        assert!(parse_hashes(s).is_empty());
    }

    #[test]
    fn oversized_len_entry_is_skipped_not_allocated() {
        // A corrupt/hostile file claiming a huge len (which would size the
        // scanner's ring buffer) is dropped before it can drive an allocation.
        let sha = "ab".repeat(32);
        let s = format!(
            r#"{{"version":1,"secrets":[{{"len":9999999999,"fp64":"0000000000000001","sha256":"{sha}"}}]}}"#
        );
        assert!(parse_hashes(&s).is_empty());
    }
}
