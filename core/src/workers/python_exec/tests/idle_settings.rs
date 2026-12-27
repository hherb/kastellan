//! The warm/idle settings of python-exec fall back to the conservative value
//! when they cannot be read. These tests are that the operator hears of it.

use super::super::entries::unread_idle_settings;
use super::*;

/// The issue's example. The worker stays single-use, which is safe and slow,
/// and the line says which setting, what was written and what happens instead.
#[test]
fn an_idle_window_with_a_unit_is_named_with_its_consequence() {
    let lines = unread_idle_settings(|k| (k == IDLE_SECONDS_ENV).then(|| "5m".to_string()));
    assert_eq!(lines.len(), 1, "{lines:?}");
    for needle in [IDLE_SECONDS_ENV, "\"5m\"", "whole number", "every call"] {
        assert!(lines[0].contains(needle), "{needle:?} missing from: {}", lines[0]);
    }
}

#[test]
fn an_unreadable_cap_names_the_default_that_is_used() {
    let env = |k: &str| match k {
        MAX_REQUESTS_ENV => Some("-1".to_string()),
        MAX_AGE_SECONDS_ENV => Some("1e5".to_string()),
        _ => None,
    };
    let lines = unread_idle_settings(env);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains(MAX_REQUESTS_ENV) && lines[0].contains("10000"), "{lines:?}");
    assert!(lines[1].contains(MAX_AGE_SECONDS_ENV) && lines[1].contains("86400"), "{lines:?}");
}

/// Unset, blank, `0` (off, as documented) and a padded number are all read.
#[test]
fn a_setting_that_was_read_says_nothing() {
    for value in [None, Some(""), Some("  "), Some("0"), Some(" 120 ")] {
        let lines = unread_idle_settings(|_| value.map(str::to_string));
        assert!(lines.is_empty(), "{value:?}: {lines:?}");
    }
}
