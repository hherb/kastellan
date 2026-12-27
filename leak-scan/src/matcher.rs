//! Streaming credential-leak matcher. Feeds an arbitrarily-chunked byte stream
//! through a per-length Rabin-Karp rolling hash (cheap pre-filter) confirmed by
//! SHA-256 (eliminates collisions). State persists across [`RollingMatcher::feed`]
//! calls via a ring buffer of the last `maxLen` bytes, so a secret split across
//! a read boundary (`…AB | CD…`) still matches on the same logical pass.
//!
//! Memory is O(maxLen) regardless of stream size, so the whole connection can be
//! scanned with no body cap.

use std::collections::HashMap;

use sha2::{Digest, Sha256};

use crate::fingerprint::{poly, pow_base, sha256_hex, SecretFingerprint, RABIN_BASE};

/// A confirmed leak: which secret (by its SHA-256, hex) and where in the stream
/// its first byte sat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeakHit {
    pub sha256_hex: String,
    /// Absolute byte offset (0-based) of the matched window's first byte.
    pub offset: u64,
}

/// Per-distinct-length rolling state.
struct LenGroup {
    len: usize,
    /// `RABIN_BASE^(len-1)`, wrapping — the weight of the byte leaving the window.
    pow: u64,
    /// Current rolling hash over the last `len` bytes (valid once `primed`).
    cur: u64,
    primed: bool,
    /// fp64 → the SHA-256(s) of secrets of this length sharing that fp64.
    targets: HashMap<u64, Vec<[u8; 32]>>,
}

/// Streaming matcher over one direction of a tunnel.
pub struct RollingMatcher {
    groups: Vec<LenGroup>,
    /// Ring buffer of the last `cap` bytes; `cap = maxLen + 1` so the byte
    /// *leaving* the widest window is still present for the rolling subtraction.
    ring: Vec<u8>,
    cap: usize,
    /// Total bytes fed so far. The most recent byte sits at absolute index `fed-1`.
    fed: u64,
    /// Absolute index of the first byte this pattern set was fed: 0, or later
    /// after [`Self::replace_patterns`]. No window starts before it.
    first: u64,
}

impl RollingMatcher {
    /// Build a matcher for `patterns`. Patterns below the minimum length never
    /// reach here (the provisioner filters them), but any with `len == 0` are
    /// defensively dropped. An empty pattern set makes [`Self::feed`] a near no-op.
    pub fn new(patterns: Vec<SecretFingerprint>) -> Self {
        let mut by_len: HashMap<usize, HashMap<u64, Vec<[u8; 32]>>> = HashMap::new();
        for p in patterns.into_iter().filter(|p| p.len > 0) {
            by_len
                .entry(p.len)
                .or_default()
                .entry(p.fp64)
                .or_default()
                .push(p.sha256);
        }
        let max_len = by_len.keys().copied().max().unwrap_or(0);
        let groups = by_len
            .into_iter()
            .map(|(len, targets)| LenGroup {
                len,
                pow: pow_base(len),
                cur: 0,
                primed: false,
                targets,
            })
            .collect();
        let cap = max_len.saturating_add(1).max(1);
        RollingMatcher {
            groups,
            ring: vec![0u8; cap],
            cap,
            fed: 0,
            first: 0,
        }
    }

    /// Scan for `patterns` from here on, in the middle of a stream. Offsets go on
    /// counting from the start of the stream, and the bytes this matcher still
    /// holds are scanned again, so a secret that both sets contain is found even
    /// when it straddles this call. Returns a hit among those held bytes.
    pub fn replace_patterns(&mut self, patterns: Vec<SecretFingerprint>) -> Option<LeakHit> {
        // Without patterns nothing was stored (see `feed`).
        let held = if self.is_empty() {
            0
        } else {
            (self.fed - self.first).min(self.cap as u64)
        };
        let tail = match held {
            0 => Vec::new(),
            n => read_window(&self.ring, self.cap, self.fed - 1, n as usize),
        };
        let mut next = Self::new(patterns);
        next.first = self.fed - held;
        next.fed = next.first;
        let hit = next.feed(&tail);
        *self = next;
        hit
    }

    /// True when there is nothing to scan for.
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// Feed a chunk; return the first confirmed leak in it (if any). Stateful.
    pub fn feed(&mut self, chunk: &[u8]) -> Option<LeakHit> {
        if self.groups.is_empty() {
            self.fed = self.fed.wrapping_add(chunk.len() as u64);
            return None;
        }
        for &b in chunk {
            let i = self.fed; // absolute index of this byte
            self.ring[(i as usize) % self.cap] = b;
            // Update each length group now that byte `i` has been stored.
            for g in &mut self.groups {
                let l = g.len as u64;
                if i + 1 - self.first < l {
                    continue; // window not yet full
                }
                if !g.primed {
                    // First full window [i-l+1 ..= i]: compute directly.
                    g.cur = window_poly(&self.ring, self.cap, i, g.len);
                    g.primed = true;
                } else {
                    // Roll: drop the byte at i-l, shift, add the new byte b.
                    let out = self.ring[((i - l) as usize) % self.cap];
                    g.cur = g
                        .cur
                        .wrapping_sub((out as u64).wrapping_mul(g.pow))
                        .wrapping_mul(RABIN_BASE)
                        .wrapping_add(b as u64);
                }
                if let Some(shas) = g.targets.get(&g.cur) {
                    // fp64 pre-filter hit → confirm with SHA-256 of the window.
                    let window = read_window(&self.ring, self.cap, i, g.len);
                    let mut h = Sha256::new();
                    h.update(&window);
                    let digest: [u8; 32] = h.finalize().into();
                    if shas.contains(&digest) {
                        return Some(LeakHit {
                            sha256_hex: sha256_hex(&digest),
                            offset: i + 1 - l,
                        });
                    }
                }
            }
            self.fed = i + 1;
        }
        None
    }
}

/// Direct poly hash of the `len`-byte window ending at absolute index `i`.
fn window_poly(ring: &[u8], cap: usize, i: u64, len: usize) -> u64 {
    poly(&read_window(ring, cap, i, len))
}

/// Copy the `len`-byte window ending at absolute index `i` out of the ring.
fn read_window(ring: &[u8], cap: usize, i: u64, len: usize) -> Vec<u8> {
    let start = i + 1 - len as u64; // absolute index of the first window byte
    (0..len)
        .map(|k| ring[((start + k as u64) as usize) % cap])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fingerprint::fingerprint_value;

    fn fp(v: &[u8]) -> SecretFingerprint {
        fingerprint_value(v).expect("test secret long enough")
    }

    fn sha_hex(v: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(v);
        sha256_hex(&h.finalize().into())
    }

    #[test]
    fn detects_secret_in_a_single_chunk() {
        let secret = b"alpha-bravo-charlie";
        let mut m = RollingMatcher::new(vec![fp(secret)]);
        let hit = m.feed(b"GET /?x=alpha-bravo-charlie HTTP/1.1").expect("hit");
        assert_eq!(hit.sha256_hex, sha_hex(secret));
        assert_eq!(hit.offset, 8); // index where "alpha..." starts
    }

    #[test]
    fn clean_stream_no_hit() {
        let mut m = RollingMatcher::new(vec![fp(b"alpha-bravo-charlie")]);
        assert!(m.feed(b"nothing to see here, move along please").is_none());
    }

    #[test]
    fn detects_secret_split_across_two_feeds() {
        // The boundary pin: the secret straddles the read boundary.
        let secret = b"split-secret-value";
        let mut m = RollingMatcher::new(vec![fp(secret)]);
        assert!(m.feed(b"prefix split-secret").is_none());
        let hit = m.feed(b"-value suffix").expect("hit across boundary");
        assert_eq!(hit.sha256_hex, sha_hex(secret));
    }

    #[test]
    fn detects_secret_split_byte_by_byte() {
        let secret = b"drip-fed-secret-xy";
        let mut m = RollingMatcher::new(vec![fp(secret)]);
        let mut hit = None;
        for b in b"zz".iter().chain(secret).chain(b"qq") {
            if let Some(h) = m.feed(&[*b]) {
                hit = Some(h);
            }
        }
        assert_eq!(hit.expect("byte-fed hit").sha256_hex, sha_hex(secret));
    }

    #[test]
    fn two_secrets_same_length() {
        let a = b"secret-aaa-1234"; // len 15
        let b = b"secret-bbb-5678"; // len 15
        let mut m = RollingMatcher::new(vec![fp(a), fp(b)]);
        assert_eq!(m.feed(b"xx secret-bbb-5678 yy").unwrap().sha256_hex, sha_hex(b));
    }

    #[test]
    fn two_secrets_different_lengths() {
        let short = b"short-one"; // len 9
        let long = b"a-much-longer-secret-string"; // len 27
        let mut m = RollingMatcher::new(vec![fp(short), fp(long)]);
        assert_eq!(
            m.feed(b"...a-much-longer-secret-string...").unwrap().sha256_hex,
            sha_hex(long)
        );
    }

    #[test]
    fn empty_patterns_is_noop() {
        let mut m = RollingMatcher::new(vec![]);
        assert!(m.is_empty());
        assert!(m.feed(b"anything at all including secrets").is_none());
    }

    #[test]
    fn replaced_patterns_go_on_where_the_stream_is() {
        let (old, new) = (b"old-secret-value".as_slice(), b"new-and-longer-secret".as_slice());
        // From nothing: offsets still count the bytes that went by unscanned.
        let mut m = RollingMatcher::new(vec![]);
        assert!(m.feed(b"0123456789").is_none());
        assert!(m.replace_patterns(vec![fp(old)]).is_none());
        assert_eq!(m.feed(old).expect("hit").offset, 10);

        // From a set that stays: a secret cut in two by the call is found, also
        // when the ring has wrapped, and when there are two calls inside it.
        let mut m = RollingMatcher::new(vec![fp(old)]);
        assert!(m.feed(&[b'x'; 100]).is_none());
        assert!(m.feed(&old[..5]).is_none());
        assert!(m.replace_patterns(vec![fp(old), fp(new)]).is_none());
        assert!(m.feed(&old[5..9]).is_none());
        assert!(m.replace_patterns(vec![fp(new), fp(old)]).is_none());
        assert_eq!(m.feed(&old[9..]).expect("hit").offset, 100);
    }

    #[test]
    fn replaced_patterns_do_not_match_bytes_that_were_not_held() {
        // The ring starts out zeroed. A secret that begins with zero bytes must
        // not match on zeros nobody sent.
        let mut m = RollingMatcher::new(vec![]);
        assert!(m.feed(b"0123456789").is_none());
        assert!(m.replace_patterns(vec![fp(b"\0\0\0\0tail-of-it")]).is_none());
        assert!(m.feed(b"tail-of-it").is_none());
    }

    #[test]
    fn replaced_patterns_scan_the_bytes_still_held() {
        let (long, short) = (b"a-much-longer-secret-string".as_slice(), b"short-one".as_slice());
        let mut m = RollingMatcher::new(vec![fp(long)]);
        assert!(m.feed(b"..short-one..").is_none());
        assert_eq!(m.replace_patterns(vec![fp(long), fp(short)]).expect("hit").offset, 2);
    }

    #[test]
    fn fp64_collision_is_rejected_by_sha256() {
        // Forge a fingerprint with the SAME fp64 + len as a real secret but a
        // different SHA-256. The pre-filter fires; the SHA-256 confirm rejects it.
        let real = b"real-secret-value-9";
        let mut forged = fp(real);
        forged.sha256 = [0u8; 32]; // wrong digest, identical len + fp64
        let mut m = RollingMatcher::new(vec![forged]);
        assert!(
            m.feed(b"xx real-secret-value-9 yy").is_none(),
            "SHA-256 confirm must reject an fp64-only match"
        );
    }
}
