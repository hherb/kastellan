//! A `KASTELLAN_*` setting whose value is not valid UTF-8 stops both programs
//! before they read a setting (issue 1126).
//!
//! Before the fix such a value was read as if the key were not set:
//! `KASTELLAN_EGRESS_FORCE_ROUTING` read as off, a path override fell back to
//! its default, and nothing said that a value had been there. The rule and the
//! reasons are in `kastellan_core::settings_text`; the pure parts are tested
//! there. This file starts the two real binaries, because the fault was never
//! in a function: it was that no `main` asked.
//!
//! No fixture is needed and nothing here can skip. The refusal comes before
//! Postgres, the supervisor or any worker is touched, so a scratch `HOME` with
//! nothing in it is the whole environment. (Before the fix the daemon went on
//! to report the overlay and to look for its database, and failed on the
//! database: an exit code alone does not tell the two apart, so the daemon
//! test reads what was printed.)

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kastellan_tests_common::{current_username, unique_temp_root, PathGuard};

/// How long a program may take to refuse. The check is the first thing either
/// does, so a second would be generous; the rest is for a loaded sweep.
const EXIT_BUDGET: Duration = Duration::from_secs(20);

/// A value no text encoding of ours can hold: a path with a Latin-1 o-umlaut.
/// Both sides of that byte are text found nowhere else in what the programs
/// print, which is what [`shows_value`] looks for.
const LATIN1_PATH: &[u8] = b"/opt/geh\xf6ft-1126/bin/web-fetch";

/// A key whose NAME holds a line break: a name is any bytes but `=` and NUL.
/// Printed as it is, the text after the break would be a line of its own in
/// the daemon's log.
const KEY_WITH_A_LINE_BREAK: &str = "KASTELLAN_Z\nforged: a line of its own";

/// What one run of a program left behind.
struct Ran {
    /// `None` when the program was still running at [`EXIT_BUDGET`] and was
    /// killed.
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Ran {
    fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }

    /// Both streams, for a failing assertion's message.
    fn logs(&self) -> String {
        format!("\n--- stdout ---\n{}\n--- stderr ---\n{}", self.stdout_text(), self.stderr_text())
    }
}

/// Run `program` with `args` in an environment that holds only a scratch
/// `HOME`, the user's name, a minimal `PATH`, and `extra` (raw bytes, as a
/// parent process can pass them). Never waits past [`EXIT_BUDGET`].
fn run(program: &str, args: &[&str], home: &Path, extra: &[(&str, &[u8])]) -> Ran {
    let stdout_path = home.join("out.log");
    let stderr_path = home.join("err.log");
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env_clear()
        // A scratch HOME: the operator's own overlay and cluster are not read.
        .env("HOME", home)
        .env("USER", current_username())
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::from(std::fs::File::create(&stdout_path).expect("stdout file")))
        .stderr(Stdio::from(std::fs::File::create(&stderr_path).expect("stderr file")));
    for (key, value) in extra {
        cmd.env(key, OsStr::from_bytes(value));
    }
    let mut child = cmd.spawn().unwrap_or_else(|e| panic!("spawn {program}: {e}"));

    let deadline = Instant::now() + EXIT_BUDGET;
    let code = loop {
        if let Some(status) = child.try_wait().expect("poll the child") {
            // A death by signal has no code; -1 keeps it apart from every exit.
            break Some(status.code().unwrap_or(-1));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    Ran {
        code,
        stdout: std::fs::read(&stdout_path).unwrap_or_default(),
        stderr: std::fs::read(&stderr_path).unwrap_or_default(),
    }
}

/// A scratch `HOME` that is removed when the test ends.
fn scratch_home(label: &str) -> PathGuard {
    let path = unique_temp_root(label);
    std::fs::create_dir_all(&path).expect("create the scratch HOME");
    PathGuard { path }
}

/// True iff `haystack` holds `needle` as a run of bytes.
fn holds(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// True iff `output` shows [`LATIN1_PATH`], or either side of it.
///
/// It looks for the text on each side of the byte that is not UTF-8, never
/// for that byte. A program that printed the value would not print the byte:
/// `to_string_lossy` writes U+FFFD in its place and `{:?}` writes the four
/// characters `\xF6`, so a search for the raw bytes passes on both. The text
/// around it is the same however the value is printed, and one side alone is
/// already a leak (a value cut at the byte that could not be read).
fn shows_value(output: &[u8]) -> bool {
    let parts: Vec<&[u8]> =
        LATIN1_PATH.split(|byte| !byte.is_ascii()).filter(|part| !part.is_empty()).collect();
    assert_eq!(parts.len(), 2, "one byte that is not text, with text on both sides");
    parts.iter().any(|part| holds(output, part))
}

/// The lines of `stderr` that the key's own text began: none, when the name
/// is printed with its line break taken out.
fn lines_a_key_began(stderr: &str) -> Vec<&str> {
    stderr.lines().filter(|line| line.starts_with("forged")).collect()
}

#[test]
fn the_value_check_sees_the_value_however_it_is_printed() {
    let value = OsStr::from_bytes(LATIN1_PATH);
    let lossy = value.to_string_lossy().into_owned();
    let debug = format!("{value:?}");
    assert!(!holds(lossy.as_bytes(), LATIN1_PATH), "lossy text does not hold the raw bytes");
    assert!(!holds(debug.as_bytes(), LATIN1_PATH), "nor does the escaped form");

    for (how, printed) in [
        ("as raw bytes", LATIN1_PATH),
        ("lossy", lossy.as_bytes()),
        ("escaped", debug.as_bytes()),
        ("cut at the byte that is not text", &LATIN1_PATH[..8]),
        ("from that byte on", &LATIN1_PATH[9..]),
    ] {
        assert!(shows_value(printed), "a value printed {how} must be seen");
    }
    assert!(!shows_value(b"kastellan-cli will not start: KASTELLAN_WEB_FETCH_BIN, /opt, /bin"));
}

#[test]
fn the_daemon_stops_before_it_reads_a_setting_that_is_not_text() {
    let home = scratch_home("kastellan-1126-daemon");
    let ran = run(
        env!("CARGO_BIN_EXE_kastellan"),
        &[],
        &home.path,
        &[
            // The one that matters most: read as unset, it meant "off".
            ("KASTELLAN_EGRESS_FORCE_ROUTING", b"\xff"),
            ("KASTELLAN_WEB_FETCH_BIN", LATIN1_PATH),
            (KEY_WITH_A_LINE_BREAK, b"\xff"),
            // A setting that is text, and a key that is not ours: neither is named.
            ("KASTELLAN_TIMEZONE", b"UTC"),
            ("LESSCHARSET", b"\xff"),
        ],
    );

    let code = ran.code.unwrap_or_else(|| {
        panic!("the daemon was still running after {EXIT_BUDGET:?}: it went on{}", ran.logs())
    });
    assert_eq!(code, 1, "a refusal is an ordinary failed start{}", ran.logs());

    let stderr = ran.stderr_text();
    // "kastellan will not start": the daemon's own name, which the CLI's is
    // not a match for ("kastellan-cli will not start").
    for needle in [
        "kastellan will not start",
        "KASTELLAN_EGRESS_FORCE_ROUTING, KASTELLAN_WEB_FETCH_BIN",
        // The name with a line break in it, on the same line as the others.
        "KASTELLAN_WEB_FETCH_BIN, KASTELLAN_Z forged: a line of its own",
        "UTF-8",
    ] {
        assert!(stderr.contains(needle), "{needle:?} missing from stderr{}", ran.logs());
    }
    assert!(
        lines_a_key_began(&stderr).is_empty(),
        "a key's name began a line of the daemon's stderr{}",
        ran.logs()
    );
    for unnamed in ["KASTELLAN_TIMEZONE", "LESSCHARSET"] {
        assert!(!stderr.contains(unnamed), "{unnamed} is not at fault{}", ran.logs());
    }
    // The value is never shown: a setting can be a credential.
    for stream in [&ran.stdout, &ran.stderr] {
        assert!(!shows_value(stream), "the value reached the output{}", ran.logs());
    }
    // It stopped before the first read of a setting. The overlay report is the
    // first thing the daemon does after its opening line, the database the next.
    let stdout = ran.stdout_text();
    for later in ["operator overlay", "running database probe"] {
        assert!(!stdout.contains(later), "the daemon went on to {later:?}{}", ran.logs());
    }
}

#[test]
fn the_cli_stops_on_a_setting_that_is_not_text() {
    let home = scratch_home("kastellan-1126-cli");
    // `--help` reads no setting and exits 0 (the control below): the refusal
    // is for the whole program, whatever was asked of it.
    let ran = run(
        env!("CARGO_BIN_EXE_kastellan-cli"),
        &["--help"],
        &home.path,
        &[("KASTELLAN_DATA_DIR", LATIN1_PATH), (KEY_WITH_A_LINE_BREAK, b"\xff")],
    );

    assert_eq!(ran.code, Some(2), "a refusal is the caller's to fix, like a usage error{}", ran.logs());
    let stderr = ran.stderr_text();
    for needle in [
        "kastellan-cli will not start",
        "KASTELLAN_DATA_DIR, KASTELLAN_Z forged: a line of its own",
        "UTF-8",
    ] {
        assert!(stderr.contains(needle), "{needle:?} missing from stderr{}", ran.logs());
    }
    assert_eq!(stderr.lines().count(), 1, "the refusal is one line{}", ran.logs());
    assert!(ran.stdout.is_empty(), "nothing was done, so nothing is printed{}", ran.logs());
    assert!(!shows_value(&ran.stderr), "the value reached the output{}", ran.logs());
}

#[test]
fn settings_that_are_text_and_keys_that_are_not_ours_stop_nothing() {
    let home = scratch_home("kastellan-1126-control");
    let ran = run(
        env!("CARGO_BIN_EXE_kastellan-cli"),
        &["--help"],
        &home.path,
        &[
            ("KASTELLAN_DATA_DIR", "/home/hörb/data".as_bytes()),
            ("KASTELLAN_EMPTY", b""),
            ("LESSCHARSET", b"\xff"),
        ],
    );

    assert_eq!(ran.code, Some(0), "nothing here is at fault{}", ran.logs());
    assert!(ran.stdout_text().contains("kastellan-cli"), "the help text{}", ran.logs());
}
