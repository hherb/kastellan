//! What the mock reads out of a request's query string: the two parameters
//! whose handling a client of localmail can get wrong without an error
//! (`headers` on a message, `offset` on a text page). Pure.

use super::CANNED_ATTACHMENT_TEXT;

/// Which header shape a message-detail request-target asks for — localmail's
/// `headers` query parameter (`compact` when absent), read as the real
/// service reads it: by the exact pair, not a substring, so a client sending
/// some *other* parameter name (#500's `full_headers=true`) gets the same
/// header-less compact 200 a real localmail would give it.
///
/// `None` for a value localmail refuses: since localmail #381 an unknown mode
/// is a 400, where it used to be a silent compact 200.
pub(super) fn header_mode(path: &str) -> Option<&str> {
    let query = path.split_once('?').map_or("", |(_, q)| q);
    let mode = query.split('&').find_map(|pair| pair.strip_prefix("headers=")).unwrap_or("compact");
    ["compact", "full", "list"].contains(&mode).then_some(mode)
}

/// localmail's text-route body since slice D (`api_minor` 2): one page plus
/// its paging fields. The canned text is short, so every window holds all
/// that is left of it and is the last page (`next_offset: null`).
///
/// `offset` is **echoed** from the request, as localmail does
/// (`text_window.py`): the mail worker refuses a page whose offset is not the
/// one it asked for, so a mock that always said `0` would hide a server
/// ignoring the parameter — or fail a worker that is right.
pub(super) fn text_page_body(path: &str) -> String {
    let offset: usize = path
        .split_once('?')
        .and_then(|(_, q)| q.split('&').find_map(|kv| kv.strip_prefix("offset=")))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let total = CANNED_ATTACHMENT_TEXT.chars().count();
    let text: String = CANNED_ATTACHMENT_TEXT.chars().skip(offset).collect();
    serde_json::json!({
        "text": text,
        "offset": offset,
        "limit": 8000,
        "total": total,
        "next_offset": null
    })
    .to_string()
}
