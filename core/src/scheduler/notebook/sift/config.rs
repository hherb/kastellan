//! The sift's four operator knobs (#922, K3c), read once at boot.

use super::params::read_key;
use crate::prompt_assembly::AdvertisedTool;
use crate::worker_manifest::ToolDoc;

/// One sift's reads by default: the per-plan cap (security audit F5), so a
/// sift is one reviewed plan no bigger than any other.
pub const DEFAULT_MAX_READS: usize = crate::scheduler::inner_loop::MAX_STEPS_PER_PLAN;

/// The methods a sift may read with by default (K3a): read-only, and each
/// reads one item.
pub const DEFAULT_READ_METHODS: [&str; 3] = ["mail.get_message", "mail.get_attachment_text", "handoff.fetch"];

/// How many items one sorter call decides by default (the operator's choice,
/// 2026-12-29): see [`super::batch`] for what that buys and what it gives up.
pub const DEFAULT_BATCH: usize = 8;

/// The most the operator may set: measured up to here, and each further item
/// is one more neighbour a hostile one could try to speak for.
pub const MAX_BATCH: usize = 16;

/// How many pages of its search one sift goes through by default (the
/// operator's choice, 2026-12-31): see [`super::next_page`] for when it goes on.
pub const DEFAULT_MAX_PAGES: usize = 5;

/// The most the operator may set. Each page is one more search and one more
/// plan of up to [`SiftConfig::max_reads`] reads from one planner call.
pub const MAX_PAGES: usize = 20;

/// The four knobs, as the daemon runs with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiftConfig {
    pub max_reads: usize,
    /// The most items one sorter call decides; 1 is a call per item.
    pub batch: usize,
    /// The most pages of its search one sift goes through; 1 is the page it was given.
    pub max_pages: usize,
    pub read_methods: Vec<String>,
}

impl Default for SiftConfig {
    fn default() -> Self {
        Self { max_reads: DEFAULT_MAX_READS, batch: DEFAULT_BATCH, max_pages: DEFAULT_MAX_PAGES, read_methods: DEFAULT_READ_METHODS.map(String::from).to_vec() }
    }
}

/// A read no knob may allow: another sift (a sift inside a sift multiplies
/// the reads past every bound) or a skill (it expands into steps the read
/// template never named).
pub(crate) fn never_a_read(key: &str) -> bool {
    key == super::SIFT_TOOL || key.starts_with("sift.") || key.contains("invoke_skill")
}

/// The config from `KASTELLAN_SIFT_MAX_READS`, `KASTELLAN_SIFT_BATCH`,
/// `KASTELLAN_SIFT_MAX_PAGES` and `KASTELLAN_SIFT_READ_METHODS`
/// (each `None` when unset), checked against the advertised `(tool, method)`
/// pairs. `handoff.fetch` is a built-in, always known. Unset, the read
/// methods are the defaults that are advertised: with no mail worker, a
/// default `mail.*` read would fail at dispatch on every item (#956). Any bad
/// value is an error naming its key: the daemon refuses to start rather than
/// guess.
pub fn sift_config(
    max_reads: Option<&str>,
    batch: Option<&str>,
    max_pages: Option<&str>,
    methods: Option<&str>,
    advertised: &[(String, String)],
) -> Result<SiftConfig, String> {
    let max_reads = match max_reads {
        None => DEFAULT_MAX_READS,
        Some(v) => match v.trim().parse::<usize>() {
            Ok(n) if n > 0 => n,
            _ => return Err(format!("KASTELLAN_SIFT_MAX_READS={v:?} is not a whole number of reads above 0")),
        },
    };
    let batch = one_to("KASTELLAN_SIFT_BATCH", "items", batch, DEFAULT_BATCH, MAX_BATCH)?;
    let max_pages = one_to("KASTELLAN_SIFT_MAX_PAGES", "pages", max_pages, DEFAULT_MAX_PAGES, MAX_PAGES)?;
    let known = |m: &str| m == "handoff.fetch" || advertised.iter().any(|(t, am)| read_key(t, am) == m);
    let read_methods = match methods {
        None => DEFAULT_READ_METHODS.into_iter().filter(|m| known(m)).map(String::from).collect(),
        Some(v) => {
            let listed: Vec<String> = v.split(',').map(str::trim).filter(|m| !m.is_empty()).map(String::from).collect();
            if listed.is_empty() {
                return Err(format!("KASTELLAN_SIFT_READ_METHODS={v:?} names no method"));
            }
            for m in &listed {
                if never_a_read(m) {
                    return Err(format!("KASTELLAN_SIFT_READ_METHODS: `{m}` can never be a sift's read (a sift or a skill)"));
                }
                if !known(m) {
                    return Err(format!(
                        "KASTELLAN_SIFT_READ_METHODS: `{m}` is not an advertised method (misspelled, or \
                         its tool is not registered: look for `worker disabled; skipping` or `worker \
                         misconfigured; skipping` earlier in this log)"
                    ));
                }
            }
            listed
        }
    };
    Ok(SiftConfig { max_reads, batch, max_pages, read_methods })
}

/// Knob `key` as a whole number of `what` from 1 to `max`; unset, `default`.
fn one_to(key: &str, what: &str, value: Option<&str>, default: usize, max: usize) -> Result<usize, String> {
    let Some(v) = value else { return Ok(default) };
    match v.trim().parse::<usize>() {
        Ok(n) if (1..=max).contains(&n) => Ok(n),
        _ => Err(format!("{key}={v:?} is not a whole number of {what} from 1 to {max}")),
    }
}

/// The sift's entry in the planner's `<tools>` block (#956): its `allowed`
/// line names the methods a `read` may use as the daemon runs with them, so
/// the prompt need not hard-code the default list.
pub fn advertised_tool(cfg: &SiftConfig) -> AdvertisedTool {
    let doc = ToolDoc {
        name: super::SIFT_TOOL,
        method: super::SIFT_METHOD,
        summary: "go through a list item by item and keep the items that match (see `sift` above)",
        params: &[],
    };
    AdvertisedTool::with_permitted(doc, "a read may use only", &cfg.read_methods)
}

#[cfg(test)]
mod tests;
