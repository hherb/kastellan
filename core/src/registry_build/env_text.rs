//! A value in the daemon's environment that is not text (issue 1124, item 6).
//!
//! # The fault
//!
//! Every setting reaches a worker manifest as `Option<String>`
//! (`ResolveCtx::get_env`), and the daemon fills that from
//! `std::env::var(key).ok()`. `std::env::var` has two ways to fail: the key is
//! not set, or its value is not valid UTF-8. `.ok()` makes both `None`, so a
//! value the operator DID set was read as if the key were absent. A path with
//! an umlaut, saved in Latin-1, is all it takes.
//!
//! "Unset" is rarely harmless. A tool falls back to a default binary the
//! operator overrode, a feature the operator switched on stays off, and
//! `KASTELLAN_EGRESS_FORCE_ROUTING` reads as off, all without a word about the
//! value that was there.
//!
//! # Who can meet it
//!
//! Not a daemon our supervisor started. systemd refuses to start a unit whose
//! `EnvironmentFile=` holds such a value, and drops an optional one (the
//! operator overlay) whole (measured, systemd 255, 2026-12-26); the launchd
//! backend reads the files as text when it installs, and fails. A daemon
//! started any other way inherits its parent's environment as bytes: by hand
//! from a shell, by a script, by another service manager. Most of the daemon's
//! other settings have the same fault and no fix yet (issue 1126).
//!
//! # The fix
//!
//! The registry cannot change what a manifest was told (the type is
//! `Option<String>` everywhere). It can know **which keys the registration
//! of one tool read**, by handing that tool a `get_env` that writes each key
//! down ([`Recorder`]), and it can ask after the last read whether any of them
//! holds a value that is not text ([`is_not_text`], through the caller). If one does,
//! the tool decided what it is from a setting it could not read, and it is
//! not registered ([`refusal`]). A tool that never read the key is untouched.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::OsStr;

/// True iff the environment holds `value` and it is not valid UTF-8: the case
/// `std::env::var(key).ok()` cannot tell from "not set". Pure; the caller
/// passes `std::env::var_os(key).as_deref()`.
pub(super) fn is_not_text(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v.to_str().is_none())
}

/// A `get_env` that remembers every key it was asked for.
///
/// One per tool, for the length of that tool's registration: `resolve()` and
/// the screens after it. Interior mutability because `ResolveCtx::get_env` is
/// a `Fn`, not a `FnMut`; the recorder never leaves the loop iteration that
/// made it.
pub(super) struct Recorder<'a> {
    /// The real environment read (in tests, a fake).
    read: &'a dyn Fn(&str) -> Option<String>,
    /// Every key asked for so far. A set: a key read twice is one key, and the
    /// order a refusal lists them in should not depend on the order of reads.
    asked: RefCell<BTreeSet<String>>,
}

impl<'a> Recorder<'a> {
    pub(super) fn new(read: &'a dyn Fn(&str) -> Option<String>) -> Self {
        Self { read, asked: RefCell::new(BTreeSet::new()) }
    }

    /// Read `key` as the wrapped `get_env` would, and remember that it was
    /// read.
    pub(super) fn get(&self, key: &str) -> Option<String> {
        self.asked.borrow_mut().insert(key.to_string());
        (self.read)(key)
    }

    /// The keys that were read and whose value `is_not_text`, in alphabetical
    /// order. Consumes the recorder: a key read after this answer would be a
    /// key nobody checked, and so the compiler refuses such a read.
    pub(super) fn into_not_text(self, is_not_text: &dyn Fn(&str) -> bool) -> Vec<String> {
        self.asked.into_inner().into_iter().filter(|key| is_not_text(key)).collect()
    }
}

/// `Some(detail)` iff the registration of `tool` read a key whose value is not
/// text; the caller then skips the tool exactly as it skips a `Misconfigured`
/// one, whatever `resolve()` answered. Pure.
///
/// Whatever it answered, because the answer was made from the wrong reading:
/// a tool that reports "disabled" may have been switched on by the very key
/// that could not be read, so its own message would mislead.
pub(super) fn refusal(tool: &str, not_text_keys: &[String]) -> Option<String> {
    if not_text_keys.is_empty() {
        return None;
    }
    Some(format!(
        "the daemon's environment holds a value that is not valid UTF-8 under {keys}. Every \
         setting is read as text, so {tool} read it as if the key were not set, and what it \
         decided from that is not what was configured: the tool is not registered. Write the \
         value as UTF-8 (a path with an accented letter, saved in another encoding, is the \
         usual cause) or remove the key.",
        keys = not_text_keys.join(", "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn only_a_set_value_that_is_not_utf8_is_not_text() {
        assert!(is_not_text(Some(OsStr::from_bytes(b"/home/h\xf6rb/bin"))), "Latin-1 o-umlaut");
        assert!(is_not_text(Some(OsStr::from_bytes(b"\xff"))));
        assert!(!is_not_text(Some(OsStr::new("/home/hörb/bin"))), "the same path in UTF-8");
        assert!(!is_not_text(Some(OsStr::new(""))), "an empty value is text");
        assert!(!is_not_text(None), "a key that is not set is not a fault");
    }

    #[test]
    fn the_recorder_reads_through_and_lists_what_was_read() {
        let env = |k: &str| (k == "KASTELLAN_B").then(|| "b".to_string());
        let after_three_reads = || {
            let recorder = Recorder::new(&env);
            assert_eq!(recorder.get("KASTELLAN_B"), Some("b".to_string()), "the value is passed on");
            assert_eq!(recorder.get("KASTELLAN_A"), None);
            assert_eq!(recorder.get("KASTELLAN_B"), Some("b".to_string()), "read twice");
            recorder
        };

        // Asked which of the keys it read are not text: sorted, each once, and
        // never a key it was not asked for.
        let every_key = |_k: &str| true;
        assert_eq!(after_three_reads().into_not_text(&every_key), ["KASTELLAN_A", "KASTELLAN_B"]);
        let only_c = |k: &str| k == "KASTELLAN_C";
        assert!(after_three_reads().into_not_text(&only_c).is_empty(), "KASTELLAN_C was never read");
    }

    #[test]
    fn the_refusal_names_the_tool_and_every_key() {
        let keys = vec!["KASTELLAN_A".to_string(), "KASTELLAN_B".to_string()];
        let detail = refusal("web-fetch", &keys).expect("two keys are not text");
        for needle in ["web-fetch", "KASTELLAN_A, KASTELLAN_B", "UTF-8", "not registered"] {
            assert!(detail.contains(needle), "{needle:?} missing from: {detail}");
        }
        assert_eq!(refusal("web-fetch", &[]), None, "nothing unreadable, nothing refused");
    }
}
