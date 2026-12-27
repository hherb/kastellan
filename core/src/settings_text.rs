//! Every `KASTELLAN_*` setting must be text (issue 1126).
//!
//! # The fault
//!
//! The daemon and `kastellan-cli` read their settings with
//! `std::env::var(key).ok()`, in dozens of places. `std::env::var` has two ways
//! to fail: the key is not set, or its value is not valid UTF-8. `.ok()` makes
//! both `None`, so a value the operator DID set is read as if the key were
//! absent. A path with an umlaut, saved in Latin-1, is all it takes.
//!
//! "Unset" is rarely harmless, and for one key it is the dangerous reading:
//! `KASTELLAN_EGRESS_FORCE_ROUTING` with such a value read as *off*, so the
//! channel workers started with a direct route to the network and nothing said
//! that a value had been there.
//!
//! # Who can meet it
//!
//! Not a daemon our supervisor started. systemd refuses to start a unit whose
//! `EnvironmentFile=` holds such a value (and drops an optional file, the
//! operator overlay, whole); the launchd backend reads the files as text when
//! it installs, and fails (measured and read, 2026-12-26, in issue 1126). A
//! process started any other way inherits its parent's environment as bytes:
//! a daemon run by hand or by another service manager, and `kastellan-cli`
//! always.
//!
//! # The fix
//!
//! One check, made first, in both programs: [`check_environment`] lists every
//! `KASTELLAN_*` key whose value is not valid UTF-8, and the program stops
//! with a message that names them ([`refusal`]). That closes the class in one
//! place, where a fix at each read would have to be repeated at the next read
//! somebody writes.
//!
//! It stops the whole program, not only the feature that would have read the
//! key, because nothing here knows which feature that is, and a stray byte in
//! a security setting must not be the one case that goes on. The price: a key
//! nobody reads any more, or a path that is not UTF-8 in a key the daemon
//! reads as a path (`KASTELLAN_DATA_DIR`), keeps a hand-started program down
//! until the value is rewritten or the key removed. That is the rule a
//! supervised daemon already lives under, since neither supervisor passes
//! such a value on.
//!
//! The message never holds a value: a setting can be a credential, and bytes
//! that are not text cannot be printed faithfully anyway. A key's name is
//! shown with its control characters replaced by spaces, because the name
//! comes from the same environment as the value.
//!
//! # What it does not cover
//!
//! Keys without the prefix (`HOME`, `USER`, `PATH`, `RUST_LOG`) are the
//! system's, not settings, and are read as they were. The workers have their
//! own environments, which the core builds from `String`s, so a value that is
//! not text cannot reach one. The tool registry keeps its own, narrower check
//! (`registry_build::env_text`), which also covers a key without the prefix.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};

use crate::untrusted_text::neutralise_controls;

/// What every setting's name begins with. A key without it is not ours to
/// judge.
pub const SETTING_PREFIX: &str = "KASTELLAN_";

/// True iff the environment holds `value` and it is not valid UTF-8: the case
/// `std::env::var(key).ok()` cannot tell from "not set". Pure; a caller that
/// asks about one key passes `std::env::var_os(key).as_deref()`.
pub fn is_not_text(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v.to_str().is_none())
}

/// The names of the settings in `vars` whose value is not valid UTF-8, in
/// alphabetical order, each once. Pure; production passes
/// `std::env::vars_os()`.
///
/// A setting is a key that begins with [`SETTING_PREFIX`]. A key that is not
/// text itself is passed over: every key the programs read is written in the
/// source as text, so no read can ever ask for it.
pub fn not_text_settings<I>(vars: I) -> Vec<String>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    // A set: sorted, and a key the environment holds twice is one key.
    let names: BTreeSet<String> = vars
        .into_iter()
        .filter(|(_, value)| is_not_text(Some(value)))
        .filter_map(|(key, _)| key.into_string().ok())
        .filter(|key| key.starts_with(SETTING_PREFIX))
        .collect();
    names.into_iter().collect()
}

/// `Some(message)` iff `keys` is not empty: why `program` will not start, and
/// what to do about it. Pure. `program` is the name the reader started
/// (`kastellan`, `kastellan-cli`); the message names every key and no value.
///
/// A key's name comes from the environment like its value, and a name can be
/// any bytes but `=` and NUL. The message goes to a terminal and, for an
/// installed daemon, to its log file, so every control character in a name is
/// shown as a space ([`neutralise_controls`]): a name cannot start a line of
/// its own there or carry an escape sequence.
pub fn refusal(program: &str, keys: &[String]) -> Option<String> {
    if keys.is_empty() {
        return None;
    }
    let keys: Vec<String> = keys.iter().map(|key| neutralise_controls(key)).collect();
    Some(format!(
        "{program} will not start: its environment holds a value that is not valid UTF-8 under \
         {keys}. Every setting is read as text, so each of these would be read as if the key \
         were not set, and what the program did then would not be what was configured. Write \
         the value as UTF-8 (a path with an accented letter, saved in another encoding, is the \
         usual cause) or remove the key.",
        keys = keys.join(", "),
    ))
}

/// The check itself, over this process's environment: `Err(message)` when a
/// setting is not text. Call it before the first setting is read.
///
/// `std::env::vars_os` and not `vars`: the latter panics on the very values
/// this looks for.
pub fn check_environment(program: &str) -> Result<(), String> {
    match refusal(program, &not_text_settings(std::env::vars_os())) {
        Some(message) => Err(message),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    /// One environment entry from raw bytes, as the kernel hands it over.
    fn entry(key: &[u8], value: &[u8]) -> (OsString, OsString) {
        (OsString::from_vec(key.to_vec()), OsString::from_vec(value.to_vec()))
    }

    #[test]
    fn only_a_set_value_that_is_not_utf8_is_not_text() {
        assert!(is_not_text(Some(OsStr::from_bytes(b"/home/h\xf6rb/bin"))), "Latin-1 o-umlaut");
        assert!(is_not_text(Some(OsStr::from_bytes(b"\xff"))));
        assert!(!is_not_text(Some(OsStr::new("/home/hörb/bin"))), "the same path in UTF-8");
        assert!(!is_not_text(Some(OsStr::new(""))), "an empty value is text");
        assert!(!is_not_text(None), "a key that is not set is not a fault");
    }

    #[test]
    fn a_setting_whose_value_is_not_utf8_is_listed_by_name() {
        let vars = vec![
            entry(b"KASTELLAN_WEB_FETCH_BIN", b"/home/h\xf6rb/bin/web-fetch"),
            entry(b"KASTELLAN_LLM_LOCAL_URL", b"http://127.0.0.1:11434"),
            entry(b"KASTELLAN_EGRESS_FORCE_ROUTING", b"\xff"),
            entry(b"KASTELLAN_EMPTY", b""),
            entry(b"KASTELLAN_UMLAUT_IN_UTF8", "/home/hörb".as_bytes()),
        ];
        assert_eq!(
            not_text_settings(vars),
            ["KASTELLAN_EGRESS_FORCE_ROUTING", "KASTELLAN_WEB_FETCH_BIN"],
            "sorted by name, whatever order the environment has them in"
        );
    }

    #[test]
    fn a_key_without_the_prefix_is_not_a_setting() {
        let vars = vec![
            entry(b"HOME", b"/home/h\xf6rb"),
            entry(b"LESSCHARSET", b"\xff"),
            // The prefix must be where the name begins, and in capitals.
            entry(b"MY_KASTELLAN_NOTE", b"\xff"),
            entry(b"kastellan_lower", b"\xff"),
            entry(b"KASTELLAN", b"\xff"),
        ];
        assert!(not_text_settings(vars).is_empty());
    }

    #[test]
    fn a_key_that_is_not_text_itself_is_passed_over() {
        // No read in the tree can ask for this key: every key is a `&str`.
        let vars = vec![entry(b"KASTELLAN_\xff", b"\xff")];
        assert!(not_text_settings(vars).is_empty());
    }

    #[test]
    fn a_key_the_environment_holds_twice_is_listed_once() {
        // `execve` takes any array of strings, so a parent can pass a key twice.
        let vars = vec![entry(b"KASTELLAN_A", b"\xff"), entry(b"KASTELLAN_A", b"\xfe")];
        assert_eq!(not_text_settings(vars), ["KASTELLAN_A"]);
    }

    #[test]
    fn the_refusal_names_the_program_and_every_key() {
        let keys = vec!["KASTELLAN_A".to_string(), "KASTELLAN_B".to_string()];
        let message = refusal("kastellan-cli", &keys).expect("two settings are not text");
        for needle in ["kastellan-cli", "KASTELLAN_A, KASTELLAN_B", "UTF-8", "not set"] {
            assert!(message.contains(needle), "{needle:?} missing from: {message}");
        }
    }

    #[test]
    fn a_key_name_cannot_start_a_line_or_drive_a_terminal() {
        // A key is any bytes but `=` and NUL, so a parent can pass a name that
        // holds a line break, an escape sequence or a bidi override.
        let keys = vec![
            "KASTELLAN_A\nforged: a line of its own".to_string(),
            "KASTELLAN_B\u{1b}[31m\u{9b}31m\u{202e}".to_string(),
        ];
        let message = refusal("kastellan", &keys).expect("two settings are not text");
        let hostile: Vec<char> =
            message.chars().filter(|c| crate::untrusted_text::is_neutralised_control(*c)).collect();
        assert!(hostile.is_empty(), "{hostile:?} reached the message: {message:?}");
        // A space in place of each, so the name still reads as what was passed.
        assert!(
            message.contains("KASTELLAN_A forged: a line of its own, KASTELLAN_B [31m 31m "),
            "{message:?}"
        );
    }

    #[test]
    fn nothing_unreadable_is_no_refusal() {
        assert_eq!(refusal("kastellan", &[]), None);
    }
}
