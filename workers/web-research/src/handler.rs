//! JSON-RPC handler for `web.research`.
//!
//! Flow: parse params → run `research` (search + fetch top-N allowlisted pages +
//! rank passages) → build the result object. The search source (a direct SearxNG
//! endpoint, or the trusted search-broker UDS) + content allowlist are
//! operator-controlled and validated at construction (`from_env`); the LLM
//! supplies only the query + optional caps. Errors map onto the protocol code
//! vocabulary. No silent fallbacks.

use kastellan_protocol::{codes, server::Handler, RpcError};
use serde::Deserialize;
use serde_json::json;
use url::Url;

use kastellan_net_classify::local_endpoint::LOCAL_ENDPOINTS_ENV;
use kastellan_net_classify::web_endpoint::accept_search_endpoint;
use kastellan_worker_web_common::allowlist::HostAllowlist;
use kastellan_worker_web_common::fetch::{search_origin, FetchPolicy, SearchOrigin};
use kastellan_worker_web_common::http::{make_get, HttpGet};
use kastellan_worker_web_common::search::validate_endpoint;
use kastellan_worker_web_common::search_provider::{
    choose_search_provider, search_err_to_rpc, BrokeredSearchProvider, DirectSearchProvider,
    SearchProvider, SearchProviderChoice,
};

use crate::embed::{choose_embedder, BrokeredEmbedder, Embedder, EmbedderChoice, HttpEmbedder};
use crate::research::{
    research, ResearchError, ResearchOutcome, DEFAULT_MAX_PASSAGES, DEFAULT_MAX_SOURCES,
};

#[derive(Deserialize)]
struct ResearchParams {
    query: String,
    #[serde(default)]
    max_sources: Option<usize>,
    #[serde(default)]
    max_passages: Option<usize>,
}

fn research_err_to_rpc(e: ResearchError) -> RpcError {
    match e {
        ResearchError::EmptyQuery => RpcError::new(codes::INVALID_PARAMS, "query is empty".to_string()),
        ResearchError::Search(s) => search_err_to_rpc(s),
    }
}

/// Serialize a [`ResearchOutcome`] into the wire JSON (see the design spec).
fn outcome_to_json(query: &str, out: ResearchOutcome) -> serde_json::Value {
    let sources: Vec<serde_json::Value> = out
        .sources
        .iter()
        .map(|s| {
            json!({
                "url": s.url,
                "title": s.title,
                "snippet": s.snippet,
                "fetched": true,
                "passages": s.passages.iter()
                    .map(|p| json!({ "text": p.text, "score": p.score }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    let unfetched: Vec<serde_json::Value> = out
        .unfetched
        .iter()
        .map(|u| json!({ "url": u.url, "title": u.title, "snippet": u.snippet, "reason": u.reason }))
        .collect();
    let passage_count: usize = out.sources.iter().map(|s| s.passages.len()).sum();
    let ranking = match out.ranking {
        crate::research::RankMode::Hybrid => "hybrid",
        crate::research::RankMode::Lexical => "lexical",
    };
    let mut obj = json!({
        "query": query,
        "sources": sources,
        "unfetched": unfetched,
        "sources_fetched": out.sources.len(),
        "passage_count": passage_count,
        "ranking": ranking,
    });
    if let Some(note) = &out.embed_note {
        obj["embed_note"] = json!(note);
    }
    obj
}

/// A search that goes through the search-broker counts as public: the broker
/// holds the endpoint and the worker cannot see whether it is a declared local
/// one. So a brokered search never licenses a fetch from a local endpoint.
const BROKERED_SEARCH_ORIGIN: SearchOrigin = SearchOrigin::Public;

/// A direct search endpoint that passed [`direct_search`].
struct DirectSearch {
    url: Url,
    /// Whether the endpoint is a declared local one (see `check_hit`).
    origin: SearchOrigin,
    /// The list the provider checks the endpoint's host against at every search.
    allowlist: HostAllowlist,
}

/// Validate a direct search endpoint. `allow_raw` is the worker's host allowlist
/// as JSON (the `tool_allowlists` rows); `policy` holds the same list parsed and
/// the declared local endpoints.
///
/// There are two ways to be accepted:
///
/// - **A declared local endpoint**, plain `http` to an `ip:port` the operator put
///   in `KASTELLAN_WEB_LOCAL_ENDPOINTS`. The declaration is the grant, so no
///   allowlist row is needed, and the provider's own list is that one host. The
///   search is [`SearchOrigin::Local`].
/// - **Any other endpoint** goes through `validate_endpoint` as before: `https`,
///   or `http` to loopback, with the host on the allowlist. The search is
///   [`SearchOrigin::Public`], also for a loopback SearXNG, which is on this
///   machine but searches the public web.
///
/// Anything else is an error, so the worker never serves.
fn direct_search(
    endpoint: &str,
    allow_raw: &str,
    policy: &FetchPolicy,
) -> anyhow::Result<DirectSearch> {
    // The rule is shared with the daemon, which asks it before it registers this
    // tool, so the two cannot disagree about an endpoint.
    let url = accept_search_endpoint(endpoint, &policy.allowlist, &policy.local)
        .map_err(|e| anyhow::anyhow!(search_err_to_rpc(e.into()).message))?;
    let origin = search_origin(policy, &url);
    // HostAllowlist is not Clone, so the provider's own copy is parsed from JSON
    // (startup-only cost): the one host of a local endpoint, else the rows again.
    let allowlist = match origin {
        SearchOrigin::Local => {
            // A local endpoint always has a host: its address was matched.
            let host = url.host_str().unwrap_or_default();
            HostAllowlist::from_env_json(&serde_json::json!([host]).to_string())?
        }
        SearchOrigin::Public => HostAllowlist::from_env_json(allow_raw)?,
    };
    Ok(DirectSearch { url, origin, allowlist })
}

/// The worker handler, generic over the fetch transport so tests inject a fake.
/// The search source is held behind the [`SearchProvider`] trait object so the
/// direct-endpoint path and the broker path are interchangeable.
pub struct WebResearchHandler<T: HttpGet> {
    search: Box<dyn SearchProvider>,
    /// Where `search` runs; decides whether a hit on a local endpoint is fetched.
    search_origin: SearchOrigin,
    policy: FetchPolicy,
    transport: T,
    embedder: Option<Box<dyn Embedder>>,
}

impl WebResearchHandler<Box<dyn HttpGet>> {
    /// Build from env: search provider + content allowlist + declared local
    /// endpoints + env-selected fetch transport + optional embedder. Fails closed
    /// (the worker never serves) on a misconfigured direct endpoint, embed
    /// endpoint or local-endpoint entry.
    ///
    /// The declared local endpoints serve content pages, and a search endpoint
    /// that is one of them. The embed endpoint uses the allowlist alone.
    ///
    /// Search-provider selection mirrors web-search: the broker UDS
    /// (`KASTELLAN_SEARCH_BROKER_UDS`, injected by core at spawn) wins over a
    /// direct `KASTELLAN_WEB_RESEARCH_ENDPOINT`. In broker mode no endpoint env
    /// is required — the broker holds the only SearxNG route.
    pub fn from_env() -> anyhow::Result<Self> {
        let allow_raw =
            std::env::var("KASTELLAN_WEB_RESEARCH_ALLOWLIST").unwrap_or_else(|_| "[]".into());
        let policy =
            FetchPolicy::from_raw(&allow_raw, std::env::var(LOCAL_ENDPOINTS_ENV).ok().as_deref())?;

        // Search source: broker UDS wins; a direct endpoint is accepted as a
        // declared local endpoint or validated against the operator allowlist,
        // and fails closed (#428) if it is neither (`direct_search`).
        let search_broker_uds = std::env::var("KASTELLAN_SEARCH_BROKER_UDS").ok();
        let endpoint_raw = std::env::var("KASTELLAN_WEB_RESEARCH_ENDPOINT").ok();
        let (search, search_origin): (Box<dyn SearchProvider>, SearchOrigin) =
            match choose_search_provider(search_broker_uds.as_deref(), endpoint_raw.as_deref()) {
                SearchProviderChoice::Broker { uds } => (
                    Box::new(BrokeredSearchProvider::new(std::path::PathBuf::from(uds))),
                    BROKERED_SEARCH_ORIGIN,
                ),
                SearchProviderChoice::Endpoint { endpoint } => {
                    let found = direct_search(endpoint, &allow_raw, &policy)?;
                    let search_transport = make_get("kastellan-web-research/0")?;
                    (
                        Box::new(DirectSearchProvider::new(
                            found.url,
                            found.allowlist,
                            search_transport,
                        )),
                        found.origin,
                    )
                }
                SearchProviderChoice::None => anyhow::bail!(
                    "web-research: neither KASTELLAN_SEARCH_BROKER_UDS nor \
                     KASTELLAN_WEB_RESEARCH_ENDPOINT set"
                ),
            };

        let transport = make_get("kastellan-web-research/0")?;
        // Embedder selection: the embed broker UDS (KASTELLAN_EMBED_BROKER_UDS)
        // wins over a direct endpoint (KASTELLAN_WEB_RESEARCH_EMBED_ENDPOINT). The
        // model is shared by both paths. UNCHANGED by the search-provider rework.
        let embed_broker_uds = std::env::var("KASTELLAN_EMBED_BROKER_UDS").ok();
        let embed_endpoint_raw = std::env::var("KASTELLAN_WEB_RESEARCH_EMBED_ENDPOINT").ok();
        let model = std::env::var("KASTELLAN_WEB_RESEARCH_EMBED_MODEL")
            .unwrap_or_else(|_| "embeddinggemma".to_string());
        let embedder: Option<Box<dyn Embedder>> =
            match choose_embedder(embed_broker_uds.as_deref(), embed_endpoint_raw.as_deref()) {
                EmbedderChoice::Broker { uds } => {
                    // No allowlist check: the broker path has no worker egress.
                    Some(Box::new(BrokeredEmbedder::new(std::path::PathBuf::from(uds), model)))
                }
                EmbedderChoice::Endpoint { endpoint } => {
                    // The embed endpoint host must be on the same allowlist (fail
                    // closed if the operator forgot to allow it).
                    let embed_endpoint = validate_endpoint(endpoint, &policy.allowlist)
                        .map_err(|e| anyhow::anyhow!(search_err_to_rpc(e).message))?;
                    let embed_transport = make_get("kastellan-web-research/0")?;
                    Some(Box::new(HttpEmbedder::new(embed_transport, embed_endpoint, model)))
                }
                EmbedderChoice::None => None,
            };
        Ok(Self { search, search_origin, policy, transport, embedder })
    }
}

impl<T: HttpGet> WebResearchHandler<T> {
    #[cfg(test)]
    fn with_parts(
        search: Box<dyn SearchProvider>,
        search_origin: SearchOrigin,
        policy: FetchPolicy,
        transport: T,
    ) -> Self {
        Self { search, search_origin, policy, transport, embedder: None }
    }
}

impl<T: HttpGet> Handler for WebResearchHandler<T> {
    fn call(&mut self, method: &str, params: serde_json::Value)
        -> Result<serde_json::Value, RpcError>
    {
        if method != "web.research" {
            return Err(RpcError::new(codes::METHOD_NOT_FOUND, format!("unknown method {method}")));
        }
        let p: ResearchParams = serde_json::from_value(params)
            .map_err(|e| RpcError::new(codes::INVALID_PARAMS, format!("bad params: {e}")))?;
        let max_sources = p.max_sources.unwrap_or(DEFAULT_MAX_SOURCES);
        let max_passages = p.max_passages.unwrap_or(DEFAULT_MAX_PASSAGES);

        let out = research(
            &*self.search, self.search_origin, &self.transport, &self.policy,
            self.embedder.as_deref(), &p.query, max_sources, max_passages,
        ).map_err(research_err_to_rpc)?;

        Ok(outcome_to_json(&p.query, out))
    }
}

#[cfg(test)]
mod tests;
