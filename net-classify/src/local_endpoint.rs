//! `KASTELLAN_WEB_LOCAL_ENDPOINTS`: operator-declared literal loopback
//! `ip:port` endpoints (for example an offline knowledge base) that the web
//! workers may reach over plain `http`.
//!
//! This is the one parser for that key. It is deliberately narrow: only a
//! literal loopback address with a non-zero port, never a hostname (not even
//! `localhost`), and one bad entry fails the whole key.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use url::{Host, Url};

/// The environment key that carries the declaration, on the host and in the
/// worker's env.
pub const LOCAL_ENDPOINTS_ENV: &str = "KASTELLAN_WEB_LOCAL_ENDPOINTS";

/// The declared local endpoints. Every member is a literal loopback address
/// with a non-zero port; [`LocalEndpoints::parse`] is the only way to add one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalEndpoints(Vec<SocketAddr>);

/// Why the key was refused. Each variant carries the offending entry
/// ([`LocalEndpointError::NotJsonArray`] carries the whole value).
#[derive(Debug, PartialEq, Eq)]
pub enum LocalEndpointError {
    /// The value is not a JSON array of strings.
    NotJsonArray(String),
    /// A hostname, `localhost`, or anything that is not `ip:port`.
    NotLiteral(String),
    /// A literal address outside loopback.
    NotLoopback(String),
    /// The port is missing, zero, or not a `u16`.
    BadPort(String),
}

impl fmt::Display for LocalEndpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, entry) = match self {
            Self::NotJsonArray(s) => ("value is not a JSON array of strings", s),
            Self::NotLiteral(s) => ("entry is not a literal ip:port", s),
            Self::NotLoopback(s) => ("entry is not a loopback address", s),
            Self::BadPort(s) => ("entry has a missing or invalid port", s),
        };
        write!(
            f,
            "{LOCAL_ENDPOINTS_ENV}: {what}: {entry:?}; a local endpoint is a literal \
             loopback address with a port, like 127.0.0.1:18711"
        )
    }
}

impl std::error::Error for LocalEndpointError {}

impl LocalEndpoints {
    /// `raw` is a JSON array of strings: `["127.0.0.1:18711", "[::1]:18712"]`.
    /// `None`, `""` and `"[]"` all give the empty set. One bad entry fails the
    /// whole key. A repeated entry (the same address and port) is kept once, at
    /// its first position.
    pub fn parse(raw: Option<&str>) -> Result<Self, LocalEndpointError> {
        let raw = raw.unwrap_or("").trim();
        if raw.is_empty() {
            return Ok(Self::default());
        }
        let entries: Vec<String> = serde_json::from_str(raw)
            .map_err(|_| LocalEndpointError::NotJsonArray(raw.to_string()))?;
        let mut endpoints = Vec::with_capacity(entries.len());
        for entry in &entries {
            let addr = parse_entry(entry)?;
            if !endpoints.contains(&addr) {
                endpoints.push(addr);
            }
        }
        Ok(Self(endpoints))
    }

    /// True iff nothing was declared.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// True iff exactly this address and port were declared.
    pub fn contains(&self, ip: IpAddr, port: u16) -> bool {
        self.0.iter().any(|a| a.ip() == ip && a.port() == port)
    }

    /// True iff `url` is plain `http` to a declared endpoint and carries no
    /// username or password. It is matched on the literal address the URL
    /// parsed to, never on a name, so nothing is resolved.
    pub fn grants(&self, url: &Url) -> bool {
        if url.scheme() != "http" || !url.username().is_empty() || url.password().is_some() {
            return false;
        }
        // A URL with no host, or a named one, simply does not match here.
        let ip = match url.host() {
            Some(Host::Ipv4(ip)) => IpAddr::V4(ip),
            Some(Host::Ipv6(ip)) => IpAddr::V6(ip),
            Some(Host::Domain(_)) | None => return false,
        };
        // `port_or_known_default` is 80 for an `http` URL that names no port.
        url.port_or_known_default().is_some_and(|port| self.contains(ip, port))
    }

    /// `["127.0.0.1:18711", "[::1]:18712"]`: the form `Net::Allowlist` and the
    /// proxy's `HostAllowlist::from_endpoints` take.
    pub fn net_entries(&self) -> Vec<String> {
        self.0.iter().map(SocketAddr::to_string).collect()
    }

    /// The same list as the JSON the worker's env carries.
    pub fn to_env_json(&self) -> String {
        serde_json::Value::from(self.net_entries()).to_string()
    }
}

/// One `ip:port` entry. Host and port are split by hand because
/// `SocketAddr::from_str` reports one error for a hostname and for a bad port.
fn parse_entry(entry: &str) -> Result<SocketAddr, LocalEndpointError> {
    let not_literal = || LocalEndpointError::NotLiteral(entry.to_string());
    let bad_port = || LocalEndpointError::BadPort(entry.to_string());

    // IPv6 must be bracketed: unbracketed, the last group and a port look alike.
    let (ip, port): (IpAddr, Option<&str>) = if let Some(rest) = entry.strip_prefix('[') {
        let (host, tail) = rest.split_once(']').ok_or_else(not_literal)?;
        let ip: Ipv6Addr = host.parse().map_err(|_| not_literal())?;
        let port = match tail {
            "" => None,
            _ => Some(tail.strip_prefix(':').ok_or_else(not_literal)?),
        };
        (ip.into(), port)
    } else {
        let (host, port) = match entry.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (entry, None),
        };
        let ip: Ipv4Addr = host.parse().map_err(|_| not_literal())?;
        (ip.into(), port)
    };

    let port = port.ok_or_else(bad_port)?;
    // Anything but digits (a path, a second colon) is not an `ip:port` at all.
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(not_literal());
    }
    let port = match port.parse::<u16>() {
        Ok(p) if p != 0 => p,
        _ => return Err(bad_port()),
    };
    // False for IPv4-mapped `::ffff:127.0.0.1`, which is wanted: it would be a
    // second spelling of one grant.
    if !ip.is_loopback() {
        return Err(LocalEndpointError::NotLoopback(entry.to_string()));
    }
    Ok(SocketAddr::new(ip, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_blank_and_empty_array_are_the_empty_set() {
        for raw in [None, Some(""), Some("  "), Some("[]")] {
            assert!(LocalEndpoints::parse(raw).unwrap().is_empty(), "{raw:?}");
        }
    }

    #[test]
    fn literal_loopback_v4_and_v6_with_a_port_are_accepted() {
        let l = LocalEndpoints::parse(Some(r#"["127.0.0.1:18711","[::1]:18712","127.8.9.10:9000"]"#)).unwrap();
        assert!(l.contains("127.0.0.1".parse().unwrap(), 18711));
        assert!(l.contains("::1".parse().unwrap(), 18712));
        assert!(!l.contains("127.0.0.1".parse().unwrap(), 18712), "the port is part of the grant");
        assert_eq!(l.net_entries(), ["127.0.0.1:18711", "[::1]:18712", "127.8.9.10:9000"]);
        assert_eq!(LocalEndpoints::parse(Some(&l.to_env_json())).unwrap(), l, "round-trips");
    }

    #[test]
    fn a_repeated_entry_is_kept_once_in_first_occurrence_order() {
        let l = LocalEndpoints::parse(Some(r#"["127.0.0.1:18711","127.0.0.1:18711"]"#)).unwrap();
        assert_eq!(l.net_entries(), ["127.0.0.1:18711"]);
        assert_eq!(l.to_env_json(), r#"["127.0.0.1:18711"]"#);
        // Compared as addresses: two spellings of `[::1]:18712` are one entry.
        let l = LocalEndpoints::parse(Some(
            r#"["[::1]:18712","127.0.0.1:18711","[0:0:0:0:0:0:0:1]:18712"]"#,
        ))
        .unwrap();
        assert_eq!(l.net_entries(), ["[::1]:18712", "127.0.0.1:18711"]);
        // Distinct entries keep their order, also when only the port differs.
        let l = LocalEndpoints::parse(Some(r#"["127.0.0.1:18712","127.0.0.1:18711"]"#)).unwrap();
        assert_eq!(l.net_entries(), ["127.0.0.1:18712", "127.0.0.1:18711"]);
    }

    type Check = fn(&LocalEndpointError) -> bool;

    #[test]
    fn every_other_shape_fails_the_whole_key_and_names_the_entry() {
        use LocalEndpointError::*;
        let cases: &[(&str, Check)] = &[
            (r#"["localhost:8080"]"#, |e| matches!(e, NotLiteral(s) if s == "localhost:8080")),
            (r#"["kb.lan:8080"]"#, |e| matches!(e, NotLiteral(_))),
            (r#"["http://127.0.0.1:8080"]"#, |e| matches!(e, NotLiteral(_))),
            (r#"["127.0.0.1:8080/x"]"#, |e| matches!(e, NotLiteral(_))),
            (r#"["10.0.0.3:8443"]"#, |e| matches!(e, NotLoopback(s) if s == "10.0.0.3:8443")),
            (r#"["192.168.1.5:80"]"#, |e| matches!(e, NotLoopback(_))),
            (r#"["[::ffff:127.0.0.1]:8080"]"#, |e| matches!(e, NotLoopback(_))),
            (r#"["127.0.0.1"]"#, |e| matches!(e, BadPort(_))),
            (r#"["127.0.0.1:0"]"#, |e| matches!(e, BadPort(_))),
            (r#"["127.0.0.1:70000"]"#, |e| matches!(e, BadPort(s) if s == "127.0.0.1:70000")),
            (r#"["127.0.0.1:"]"#, |e| matches!(e, BadPort(_))),
            (r#"["::1"]"#, |e| matches!(e, NotLiteral(_))),
            (r#"["[127.0.0.1]:80"]"#, |e| matches!(e, NotLiteral(_))),
            (r#"["[::1]"]"#, |e| matches!(e, BadPort(_))),
            (r#"["[::1]8080"]"#, |e| matches!(e, NotLiteral(_))),
            (r#"["127.0.0.1:18711","kb.lan:1"]"#, |e| matches!(e, NotLiteral(s) if s == "kb.lan:1")),
            (r#"127.0.0.1:18711"#, |e| matches!(e, NotJsonArray(_))),
            (r#"[18711]"#, |e| matches!(e, NotJsonArray(_))),
        ];
        for (raw, want) in cases {
            let e = LocalEndpoints::parse(Some(raw)).unwrap_err();
            assert!(want(&e), "{raw}: {e:?}");
        }
    }

    #[test]
    fn the_error_message_names_the_entry_and_the_expected_shape() {
        for (raw, entry) in [
            (r#"["kb.lan:8080"]"#, "kb.lan:8080"),
            (r#"["127.0.0.1:18711","kb.lan:1"]"#, "kb.lan:1"),
            (r#"["127.0.0.1:70000"]"#, "127.0.0.1:70000"),
        ] {
            let msg = LocalEndpoints::parse(Some(raw)).unwrap_err().to_string();
            assert!(msg.contains(&format!("{entry:?}")), "{raw}: {msg}");
            assert!(
                msg.contains("a local endpoint is a literal loopback address with a port, like 127.0.0.1:18711"),
                "{raw}: {msg}"
            );
        }
    }
}
