//! Compose search + fetch + rank into one research pass, pure over the
//! [`HttpGet`] seam so the whole flow is hermetic-testable with `FakeGet`.
//!
//! Flow: reject empty query → run the configured [`SearchProvider`] (direct
//! SearxNG endpoint, or the trusted search-broker UDS with zero worker search
//! egress) → fetch every
//! allowlisted hit (an "allowlisted" hit is one `check_hit` grants: an https:443
//! allowlisted host, or a declared local endpoint when the search itself ran on a
//! declared local endpoint) concurrently in bounded waves (`fetch_candidates`,
//! `MAX_CONCURRENT_FETCHES`) → classify + rank the fetched pages in rank order.
//! On a 2xx that yields at least one relevant passage the page becomes a source;
//! any other outcome (off-allowlist, transport/redirect failure, non-2xx status,
//! or zero relevant passages) is recorded in `unfetched` with a reason, never
//! dropped silently and never a source slot. The parallel fetch is
//! output-identical to a sequential pass: `sources`/`unfetched` contents and
//! order (including the `max_sources` break) are preserved. The trade-off is
//! *more* GETs — unlike the old lazy pass that stopped fetching at the
//! `max_sources` break, phase 1 fetches EVERY allowlisted candidate
//! (≤ `SEARCH_COUNT`), so surplus pages past the break are fetched then
//! discarded: extra GETs against origins/proxy, but never ranked/embedded (zero
//! extra embed POSTs).

use std::collections::HashMap;

use url::Url;

use kastellan_worker_web_common::extract::extract;
use kastellan_worker_web_common::fetch::{
    check_hit, drive, FetchError, FetchPolicy, HitDenied, SearchOrigin,
};
use kastellan_worker_web_common::http::HttpGet;
use kastellan_worker_web_common::parse::Hit;
use kastellan_worker_web_common::search::SearchError;
use kastellan_worker_web_common::search_provider::SearchProvider;

use crate::chunk::chunk_passages;
use crate::embed::Embedder;
use crate::rank::{bm25, cosine, rrf_fuse, ScoredPassage};

/// Default / max number of pages fetched per research call.
pub const DEFAULT_MAX_SOURCES: usize = 3;
pub const MAX_MAX_SOURCES: usize = 8;
/// Default / max passages kept per source.
pub const DEFAULT_MAX_PASSAGES: usize = 3;
pub const MAX_MAX_PASSAGES: usize = 10;
/// How many search hits to consider (before allowlist filtering).
pub const SEARCH_COUNT: usize = 10;
/// Max passages embedded in a single per-page embed POST.
///
/// A pathological page can chunk into thousands of passages; embedding them all
/// makes one embed *response* that can exceed the transport's [`MAX_BODY_BYTES`]
/// record cap, forcing the whole page to lexical. We instead embed only the
/// first `MAX_EMBED_PASSAGES` chunks (document order — web content is
/// front-loaded, and BM25-scoring chunks past the cap still surface through the
/// lexical lane, which runs over ALL passages with no network, so nothing is
/// dropped — a late chunk is only ranked lexically, not semantically). Sized so
/// a 128 × 1024-dim JSON response stays comfortably under the 5 MiB cap — a
/// bound on the passage *count*; the response-size headroom assumes an
/// embedding dimension in the usual range (the default `embeddinggemma` is
/// 768-d, well within budget). A model with an unusually large dimension would
/// need a smaller cap.
///
/// [`MAX_BODY_BYTES`]: kastellan_worker_web_common::http::MAX_BODY_BYTES
pub const MAX_EMBED_PASSAGES: usize = 128;
/// Max page fetches in flight at once during the parallel fetch phase.
///
/// Allowlisted candidates are bounded by `SEARCH_COUNT` (10), so this caps the
/// burst on the egress proxy / origin servers to a handful while collapsing the
/// common case (≤ this many candidates) into a single wave. At the 10-candidate
/// ceiling the fetch runs in ⌈10 / N⌉ waves ⇒ ~⌈10 / N⌉ × 20 s worst case — under
/// the worker budget and far below the old sequential Σ. Separate from the
/// `ProxyConnectGet` runtime worker-thread count (an unrelated internal knob).
pub const MAX_CONCURRENT_FETCHES: usize = 6;

/// A fetched source with its top-ranked passages.
#[derive(Debug)]
pub struct SourcePassages {
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub passages: Vec<ScoredPassage>,
}

/// A hit that was not turned into passages, with the reason (never dropped).
#[derive(Debug)]
pub struct UnfetchedSource {
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub reason: String,
}

/// How a research call ranked its passages.
#[derive(Debug, PartialEq)]
pub enum RankMode {
    Lexical,
    Hybrid,
}

/// The full research result.
#[derive(Debug)]
pub struct ResearchOutcome {
    pub sources: Vec<SourcePassages>,
    pub unfetched: Vec<UnfetchedSource>,
    /// `Hybrid` iff an embedder was configured AND the query embedded OK.
    pub ranking: RankMode,
    /// `Some(reason)` (first reason wins) iff a configured semantic lane, for at
    /// least one page or the whole call, either fell back to lexical (query or
    /// passage embed failed) or embedded only a capped prefix of an oversized
    /// page (see [`MAX_EMBED_PASSAGES`]) — never silent.
    pub embed_note: Option<String>,
}

/// Failure of the research pass. Only a *search* failure (or empty query) is an
/// error; per-page failures are recorded in `unfetched`.
#[derive(Debug)]
pub enum ResearchError {
    EmptyQuery,
    Search(SearchError),
}

/// `local_declared` picks the wording of the scheme and port reasons: the planner
/// is told about declared local endpoints, so with one declared a bare "https
/// only" would contradict that. With none declared the reasons do not mention them.
fn short_fetch_reason(e: &FetchError, local_declared: bool) -> String {
    match e {
        // HostDenied/NonHttps can fire on the initial hit URL (hop 0) as well as
        // on a redirect target, so the reason says "target", not "redirect".
        FetchError::PortDenied(p) if local_declared => {
            format!("fetch-failed: port {p} refused (https on 443, or a declared local endpoint)")
        }
        FetchError::PortDenied(p) => format!("fetch-failed: port {p} refused (https on 443 only)"),
        FetchError::HostDenied(h) => format!("fetch-failed: target host {h} off-allowlist"),
        FetchError::NonHttps(s) if local_declared => format!(
            "fetch-failed: target scheme {s} not https (plain http only to a declared local endpoint)"
        ),
        FetchError::NonHttps(s) => format!("fetch-failed: target scheme {s} not https"),
        FetchError::TooManyRedirects => "fetch-failed: too many redirects".to_string(),
        FetchError::MissingLocation => "fetch-failed: redirect without Location".to_string(),
        FetchError::BadUrl(m) => format!("fetch-failed: bad url: {m}"),
        FetchError::Transport(m) => format!("fetch-failed: {m}"),
        FetchError::Userinfo => "fetch-failed: url carries credentials".to_string(),
        FetchError::LocalFromPublic(_) => {
            "fetch-failed: redirect from a public host to a local endpoint refused".to_string()
        }
    }
}

/// Rank one page's passages. Lexical always; if `query_emb` is live, add the
/// semantic lane and RRF-fuse. Returns the ranked passages and an optional
/// degrade reason (the page fell back to lexical because its passage embed failed).
fn rank_page(
    embedder: Option<&dyn Embedder>,
    query_emb: Option<&[f32]>,
    query: &str,
    passages: &[String],
) -> (Vec<ScoredPassage>, Option<String>) {
    let lexical = bm25(query, passages);
    match (embedder, query_emb) {
        (Some(e), Some(qe)) => {
            // Bound the embed POST: a huge page would otherwise embed thousands of
            // chunks in one request whose response can exceed the transport record
            // cap. Embed only the first `MAX_EMBED_PASSAGES` (document order); the
            // full lexical lane above still ranks the rest. See the const's doc.
            let candidates = &passages[..passages.len().min(MAX_EMBED_PASSAGES)];
            let cap_note = (passages.len() > candidates.len()).then(|| {
                format!(
                    "embed: page has {} chunks; embedded first {} (cap)",
                    passages.len(),
                    candidates.len()
                )
            });
            match e.embed(candidates) {
                Ok(pe) if pe.len() == candidates.len() => {
                    let semantic = cosine(qe, candidates, &pe);
                    (rrf_fuse(&lexical, &semantic), cap_note)
                }
                Ok(pe) => (
                    lexical,
                    Some(format!(
                        "embed: passage vector count mismatch (got {}, want {})",
                        pe.len(),
                        candidates.len()
                    )),
                ),
                Err(err) => (lexical, Some(format!("embed: passage embedding failed: {err}"))),
            }
        }
        _ => (lexical, None),
    }
}

/// One fetched + chunked page, not yet ranked. Phase-1 output of the fetch driver.
#[derive(Debug)]
struct FetchedPage {
    final_url: String,
    passages: Vec<String>,
}

/// May this hit be fetched under `policy`? (Shared by the candidate filter and
/// the classify walk so the two can never drift — a hit fetched in phase 1 must be
/// the same set the classify phase expects.)
fn hit_allowed(policy: &FetchPolicy, origin: SearchOrigin, hit: &Hit) -> bool {
    Url::parse(&hit.url).is_ok_and(|url| check_hit(policy, origin, &url).is_ok())
}

/// The `unfetched` reason for a hit [`hit_allowed`] rejected. A local endpoint
/// named by a search that is not local says so, with the endpoint. A host off the
/// allowlist (or no usable host) is `off-allowlist`; an allowlisted host refused
/// for its scheme, port or credentials keeps that specific reason.
fn refused_hit_reason(policy: &FetchPolicy, origin: SearchOrigin, hit: &Hit) -> String {
    let Ok(url) = Url::parse(&hit.url) else {
        return "off-allowlist".to_string();
    };
    match check_hit(policy, origin, &url) {
        Err(HitDenied::LocalFromPublicSearch(endpoint)) => format!(
            "refused: local endpoint {endpoint} named by a search that is not a declared \
             local endpoint"
        ),
        Err(HitDenied::Hop(denied))
            if url.host_str().is_some_and(|h| policy.allowlist.is_allowed(h)) =>
        {
            short_fetch_reason(&denied.into(), !policy.local.is_empty())
        }
        Err(HitDenied::Hop(_)) | Ok(_) => "off-allowlist".to_string(),
    }
}

/// Phase 1: fetch one allowlisted hit and chunk it into passages. `Err(reason)` on
/// any fetch/redirect/extract failure or a non-2xx terminal status — the exact
/// reason strings the caller records in `unfetched`. Pure over the transport seam.
fn fetch_and_chunk<T: HttpGet>(
    transport: &T,
    policy: &FetchPolicy,
    url: &str,
) -> Result<FetchedPage, String> {
    let url = Url::parse(url).map_err(|e| format!("fetch-failed: bad url: {e}"))?;
    let outcome = drive(transport, policy, url)
        .map_err(|e| short_fetch_reason(&e, !policy.local.is_empty()))?;
    // `drive` returns any non-3xx terminal response, including 4xx/5xx. An error
    // page (403 bot-challenge, 404, 500) is not a usable source — record it rather
    // than extracting its error HTML into bogus passages.
    if !(200..300).contains(&outcome.status) {
        return Err(format!("fetch-failed: status {}", outcome.status));
    }
    let extracted = extract(&outcome.content_type, &outcome.body)
        .map_err(|e| format!("fetch-failed: extraction: {e}"))?;
    let passages = chunk_passages(&extracted.text);
    Ok(FetchedPage { final_url: outcome.final_url, passages })
}

/// Phase-1 driver: fetch + chunk every allowlisted candidate concurrently, in
/// bounded waves of `MAX_CONCURRENT_FETCHES`, sharing one `&transport` across
/// scoped threads. Returns a map from each candidate's hit index to its result so
/// the sequential classify phase can consult it in rank order (completion order
/// never leaks into the output).
fn fetch_candidates<T: HttpGet>(
    transport: &T,
    policy: &FetchPolicy,
    candidates: &[(usize, &Hit)],
) -> HashMap<usize, Result<FetchedPage, String>> {
    let mut results = HashMap::with_capacity(candidates.len());
    for wave in candidates.chunks(MAX_CONCURRENT_FETCHES) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = wave
                .iter()
                .map(|(idx, hit)| {
                    let idx = *idx;
                    let url = hit.url.clone();
                    scope.spawn(move || (idx, fetch_and_chunk(transport, policy, &url)))
                })
                .collect();
            for h in handles {
                let (idx, res) = h.join().expect("fetch thread panicked");
                results.insert(idx, res);
            }
        });
    }
    results
}

/// Phase 2: rank one fetched page against the query, truncate to `max_passages`,
/// and apply the empty ⇒ `no-relevant-passages` rule. `Err(reason)` when the page
/// shares no relevant passage with the query (don't consume a source slot).
/// Returns the built source and an optional per-page degrade/cap note.
fn rank_fetched_page(
    embedder: Option<&dyn Embedder>,
    query_emb: Option<&[f32]>,
    query: &str,
    hit: &Hit,
    page: &FetchedPage,
    max_passages: usize,
) -> Result<(SourcePassages, Option<String>), String> {
    let (mut ranked, note) = rank_page(embedder, query_emb, query, &page.passages);
    ranked.truncate(max_passages);
    if ranked.is_empty() {
        return Err("no-relevant-passages".to_string());
    }
    Ok((
        SourcePassages {
            url: page.final_url.clone(),
            title: hit.title.clone(),
            snippet: hit.snippet.clone(),
            passages: ranked,
        },
        note,
    ))
}

/// Run the research pass. See the module doc for the flow.
///
/// `origin` says where `search` runs: a hit that names a declared local endpoint
/// is fetched only for a [`SearchOrigin::Local`] search (see `check_hit`).
// One argument over clippy's limit of seven. They are the handler's four parts
// and the call's three parameters, plus the origin, which belongs to the search
// provider but cannot live on its trait: `web-search` shares that trait and has
// no local endpoints.
#[allow(clippy::too_many_arguments)]
pub fn research<T: HttpGet>(
    search: &dyn SearchProvider,
    origin: SearchOrigin,
    transport: &T,
    policy: &FetchPolicy,
    embedder: Option<&dyn Embedder>,
    query: &str,
    max_sources: usize,
    max_passages: usize,
) -> Result<ResearchOutcome, ResearchError> {
    if query.trim().is_empty() {
        return Err(ResearchError::EmptyQuery);
    }
    let max_sources = max_sources.clamp(1, MAX_MAX_SOURCES);
    let max_passages = max_passages.clamp(1, MAX_MAX_PASSAGES);

    // Embed the query once up front. On failure, degrade the WHOLE call to
    // lexical and drop the embedder (fail-fast: a dead endpoint is not re-hit
    // once per page). This is the dominant failure mode (endpoint down).
    let mut embed_note: Option<String> = None;
    let query_emb: Option<Vec<f32>> = match embedder {
        Some(e) => match e.embed(&[query.to_string()]) {
            Ok(mut v) if v.len() == 1 => Some(v.remove(0)),
            Ok(v) => {
                embed_note = Some(format!(
                    "embed: query vector count {} (expected 1); ranking lexical",
                    v.len()
                ));
                None
            }
            Err(err) => {
                embed_note = Some(format!("embed: query embedding failed: {err}; ranking lexical"));
                None
            }
        },
        None => None,
    };
    // Effective embedder: only present when the query embedded successfully.
    let eff_embedder = query_emb.as_ref().and(embedder);
    let ranking = if query_emb.is_some() { RankMode::Hybrid } else { RankMode::Lexical };

    // Run the configured provider (direct SearxNG endpoint or the search-broker
    // UDS); the provider owns its own transport/endpoint/allowlist, so the
    // fetch `transport` + `policy` below are used only for content pages.
    let hits = search.search(query, SEARCH_COUNT).map_err(ResearchError::Search)?;

    // Phase 1: fetch+chunk every allowlisted candidate concurrently.
    let candidates: Vec<(usize, &Hit)> = hits
        .iter()
        .enumerate()
        .filter(|(_, hit)| hit_allowed(policy, origin, hit))
        .collect();
    let fetched = fetch_candidates(transport, policy, &candidates);

    // Phase 2: classify + rank in rank order — output-identical to the sequential
    // loop, including the max_sources-successes break and unfetched ordering.
    let mut sources = Vec::new();
    let mut unfetched = Vec::new();
    for (idx, hit) in hits.iter().enumerate() {
        if sources.len() >= max_sources {
            break;
        }
        if !hit_allowed(policy, origin, hit) {
            unfetched.push(UnfetchedSource {
                url: hit.url.clone(),
                title: hit.title.clone(),
                snippet: hit.snippet.clone(),
                reason: refused_hit_reason(policy, origin, hit),
            });
            continue;
        }
        // Every allowlisted hit was fetched in phase 1.
        let fetch_result = fetched
            .get(&idx)
            .expect("allowlisted candidate must have a phase-1 result");
        let classified = match fetch_result {
            Ok(page) => rank_fetched_page(
                eff_embedder, query_emb.as_deref(), query, hit, page, max_passages,
            ),
            Err(reason) => Err(reason.clone()),
        };
        match classified {
            Ok((src, note)) => {
                if embed_note.is_none() {
                    embed_note = note; // first page-level degrade reason wins (rank order)
                }
                sources.push(src);
            }
            Err(reason) => unfetched.push(UnfetchedSource {
                url: hit.url.clone(),
                title: hit.title.clone(),
                snippet: hit.snippet.clone(),
                reason,
            }),
        }
    }
    Ok(ResearchOutcome { sources, unfetched, ranking, embed_note })
}

#[cfg(test)]
mod tests;
