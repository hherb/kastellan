//! The scanner's reader: Rust source with its string literals and comments
//! blanked out, so that [`super`]'s two rules read code and not prose.
//!
//! Split from `guard.rs` when raw strings and the `'"'` char literal were
//! added (issue 718) and the file passed 500 lines. Pure functions only.

/// Pure: blank out string-literal contents and comment tails, line by line,
/// so the two rules read code rather than prose.
///
/// Rule 1 must not match a helper named inside an assertion message; rule 2
/// must not count a parenthesis inside the very message it is reading. Literal
/// state carries **across** lines, because a Rust literal continued with a
/// trailing `\` spans them — which is exactly the shape rustfmt produces for a
/// long `[SKIP]` message — and a raw string spans them with no mark at all.
///
/// Handled: `"…"` with its escapes, raw strings (`r"…"`, `r#"…"#`, `br#"…"#`),
/// the char literal `'"'` (and `'\"'`), and `//` comments. Raw strings and the
/// quote char literal were added for issue 718, whose census reads every source
/// of the workspace: ten files held one, and each read as one long string from
/// there to its end.
///
/// Block comments (`/* … */`) are not handled. One with an odd number of
/// quotes in it would be a *silent* hole rather than a loud one, which is why
/// [`ends_inside_string_literal`] exists and every scan asserts it.
pub(super) fn strip_strings_and_comments(lines: &[&str]) -> (Vec<String>, bool) {
    /// The literal the scanner is inside, if any.
    #[derive(Clone, Copy, PartialEq)]
    enum Inside {
        Code,
        /// A `"…"` string: `\` escapes the next character.
        Str,
        /// A raw string closed by `"` and this many `#`.
        Raw(usize),
    }

    let mut out = Vec::with_capacity(lines.len());
    let mut inside = Inside::Code;

    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        let mut kept = String::with_capacity(line.len());
        let mut at = 0usize;
        while at < chars.len() {
            let ch = chars[at];
            match inside {
                Inside::Str => {
                    // An escape consumes the next char — including the `"` that
                    // would otherwise look like the end of the literal, and the
                    // line-continuation at end of line.
                    if ch == '\\' {
                        at += 2;
                        continue;
                    }
                    if ch == '"' {
                        inside = Inside::Code;
                    }
                    at += 1;
                }
                Inside::Raw(hashes) => {
                    let closes = ch == '"'
                        && chars.len() > at + hashes
                        && chars[at + 1..=at + hashes].iter().all(|c| *c == '#');
                    if closes {
                        inside = Inside::Code;
                        at += hashes;
                    }
                    at += 1;
                }
                Inside::Code => {
                    if ch == '"' {
                        inside = Inside::Str;
                        at += 1;
                    } else if ch == '/' && chars.get(at + 1) == Some(&'/') {
                        break;
                    } else if let Some(len) = quote_char_literal(&chars[at..]) {
                        at += len;
                    } else if let Some(hashes) = raw_string_open(&chars, at) {
                        inside = Inside::Raw(hashes);
                        // Past the `r`, the hashes and the opening quote.
                        at += hashes + 2;
                    } else {
                        kept.push(ch);
                        at += 1;
                    }
                }
            }
        }
        out.push(kept);
    }
    (out, inside != Inside::Code)
}

/// Pure: the length of a `'"'` or `'\"'` char literal at the start of `rest`.
///
/// The one char literal that matters to the scanner: any other holds no quote,
/// so reading it as code changes nothing.
fn quote_char_literal(rest: &[char]) -> Option<usize> {
    match rest {
        ['\'', '"', '\'', ..] => Some(3),
        ['\'', '\\', '"', '\'', ..] => Some(4),
        _ => None,
    }
}

/// Pure: if a raw string opens at `chars[at]`, the number of `#` that close it.
///
/// A raw string is `r`, any number of `#`, then `"`. What comes before the
/// `r` is not looked at: `br"…"` and `cr"…"` are raw strings too, and no other
/// letter can stand there, because the 2021 edition refuses an identifier
/// directly followed by a quote. `r#type`, a raw identifier, has no quote
/// after its hash and is not one.
fn raw_string_open(chars: &[char], at: usize) -> Option<usize> {
    if chars[at] != 'r' {
        return None;
    }
    let hashes = chars[at + 1..].iter().take_while(|c| **c == '#').count();
    (chars.get(at + 1 + hashes) == Some(&'"')).then_some(hashes)
}

/// Pure: does `src` leave [`strip_strings_and_comments`] mid-literal?
///
/// Literal state carries across lines, so a construct this scanner does not
/// model — a block comment with one quote in it, a char literal such as
/// `b'"'` written some way it has not met — blanks everything after it, and
/// rule 1 then silently sees an empty file. That is the exact failure this
/// guard exists to refuse, so every scan asserts it for each real source it
/// reads and names the file that broke.
pub(crate) fn ends_inside_string_literal(src: &str) -> bool {
    let lines: Vec<&str> = src.lines().collect();
    strip_strings_and_comments(&lines).1
}
