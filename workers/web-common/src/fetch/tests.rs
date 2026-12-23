use super::*;
use crate::http::RawResponse;
use crate::testing::{ok_resp, policy, redirect_to, FakeGet};

#[test]
fn terminal_response_is_returned() {
    let t = FakeGet::new(vec![ok_resp("hello")]);
    let out = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
        .unwrap_or_else(|_| panic!("expected ok"));
    assert_eq!(out.status, 200);
    assert_eq!(out.body, b"hello");
    assert_eq!(out.final_url, "https://example.com/");
}

#[test]
fn redirect_to_allowlisted_host_is_followed() {
    let t = FakeGet::new(vec![
        redirect_to("https://a.example.com/page"),
        ok_resp("landed"),
    ]);
    let out = drive(&t, &policy(&[".example.com"], &[]), Url::parse("https://example.com/").unwrap())
        .unwrap_or_else(|_| panic!("expected ok"));
    assert_eq!(out.body, b"landed");
    assert_eq!(out.final_url, "https://a.example.com/page");
}

#[test]
fn redirect_to_non_allowlisted_host_is_refused() {
    let t = FakeGet::new(vec![redirect_to("https://evil.test/")]);
    let err = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
        .err()
        .expect("must refuse");
    assert!(matches!(err, FetchError::HostDenied(h) if h == "evil.test"));
}

#[test]
fn redirect_to_allowlisted_host_on_another_port_is_refused() {
    // Workers 4 (audit 2026-09-02): the host matches, the port does not —
    // no policy ever granted `allowed.host:8443`.
    let t = FakeGet::new(vec![redirect_to("https://a.example.com:8443/admin")]);
    let err = drive(&t, &policy(&[".example.com"], &[]), Url::parse("https://example.com/").unwrap())
        .err()
        .expect("must refuse");
    assert!(matches!(err, FetchError::PortDenied(8443)));
    // An explicit :443 is the default port and stays allowed.
    let t = FakeGet::new(vec![redirect_to("https://a.example.com:443/ok"), ok_resp("fine")]);
    let out = drive(&t, &policy(&[".example.com"], &[]), Url::parse("https://example.com/").unwrap())
        .unwrap_or_else(|_| panic!("expected ok"));
    assert_eq!(out.body, b"fine");
}

#[test]
fn redirect_to_non_https_is_refused() {
    let t = FakeGet::new(vec![redirect_to("http://example.com/")]);
    let err = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
        .err()
        .expect("must refuse");
    assert!(matches!(err, FetchError::NonHttps(s) if s == "http"));
}

#[test]
fn redirect_loop_hits_the_cap() {
    let resps: Vec<RawResponse> =
        (0..MAX_REDIRECTS + 2).map(|_| redirect_to("https://example.com/next")).collect();
    let t = FakeGet::new(resps);
    let err = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
        .err()
        .expect("must error");
    assert!(matches!(err, FetchError::TooManyRedirects));
}

#[test]
fn redirect_without_location_errors() {
    let t = FakeGet::new(vec![RawResponse {
        status: 302,
        location: None,
        content_type: String::new(),
        body: Vec::new(),
    }]);
    let err = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
        .err()
        .expect("must error");
    assert!(matches!(err, FetchError::MissingLocation));
}

fn hop(p: &FetchPolicy, u: &str) -> Result<HopKind, HopDenied> {
    check_hop(p, &Url::parse(u).unwrap())
}

#[test]
fn a_declared_local_endpoint_is_reachable_over_http_only_on_its_port() {
    let p = policy(&["example.com"], &["127.0.0.1:18711"]);
    assert!(hop(&p, "http://127.0.0.1:18711/wiki/A").is_ok());
    assert!(matches!(hop(&p, "http://127.0.0.1:18712/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "http://127.0.0.1/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "https://127.0.0.1:18711/"), Err(HopDenied::HostDenied(_))));
    assert!(matches!(hop(&p, "http://localhost:18711/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "http://[::ffff:127.0.0.1]:18711/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "http://user:pw@127.0.0.1:18711/"), Err(HopDenied::Userinfo)));
}

#[test]
fn a_declared_ipv6_loopback_and_port_80_are_matched_as_addresses() {
    // The URL brackets IPv6 and drops a default `:80`; neither may lose the grant.
    let p = policy(&[], &["[::1]:18712", "127.0.0.1:80"]);
    assert!(hop(&p, "http://[::1]:18712/").is_ok());
    assert!(hop(&p, "http://127.0.0.1/").is_ok());
    assert!(matches!(hop(&p, "http://[::1]:18713/"), Err(HopDenied::NonHttps(_))));
}

#[test]
fn with_no_local_endpoints_the_rule_is_todays() {
    let p = policy(&["example.com"], &[]);
    assert!(hop(&p, "https://example.com/").is_ok());
    assert!(matches!(hop(&p, "http://example.com/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "http://127.0.0.1:18711/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "https://example.com:8443/"), Err(HopDenied::PortDenied(8443))));
    assert!(matches!(hop(&p, "https://other.org/"), Err(HopDenied::HostDenied(_))));
}

#[test]
fn userinfo_is_refused_first() {
    let p = policy(&["example.com"], &[]);
    // Before the scheme and the allowlist are looked at.
    assert!(matches!(hop(&p, "ftp://user@other.org/"), Err(HopDenied::Userinfo)));
    assert!(matches!(hop(&p, "https://:pw@example.com/"), Err(HopDenied::Userinfo)));
}

#[test]
fn a_hostless_non_https_url_is_a_scheme_refusal_as_before() {
    // A policy refusal must not turn into a "bad url" operational failure.
    for locals in [&[][..], &["127.0.0.1:18711"][..]] {
        let p = policy(&["example.com"], locals);
        for u in ["data:text/plain,hi", "mailto:a@example.com"] {
            assert!(matches!(hop(&p, u), Err(HopDenied::NonHttps(_))), "{u} {locals:?}");
        }
        let t = FakeGet::new(vec![redirect_to("data:text/plain,hi")]);
        let res = drive(&t, &p, Url::parse("https://example.com/").unwrap());
        assert!(matches!(res, Err(FetchError::NonHttps(s)) if s == "data"), "{locals:?}");
        assert_eq!(t.calls(), 1);
    }
}

#[test]
fn redirect_carrying_userinfo_is_refused_unsent() {
    let t = FakeGet::new(vec![redirect_to("https://user:pw@example.com/x")]);
    let p = policy(&["example.com"], &[]);
    let res = drive(&t, &p, Url::parse("https://example.com/").unwrap());
    assert!(matches!(res, Err(FetchError::Userinfo)));
    assert_eq!(t.calls(), 1);
}

#[test]
fn a_redirect_is_judged_hop_by_hop_across_the_local_boundary() {
    let p = policy(&["example.com"], &["127.0.0.1:18711"]);
    // local -> allowlisted public https: followed
    let t = FakeGet::new(vec![redirect_to("https://example.com/x"), ok_resp("pub")]);
    assert_eq!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()).ok().unwrap().body, b"pub");
    // public -> declared local: refused, and the endpoint is never requested
    let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:18711/b"), ok_resp("loc")]);
    assert!(matches!(drive(&t, &p, Url::parse("https://example.com/").unwrap()), Err(FetchError::LocalFromPublic(_))));
    assert_eq!(t.calls(), 1);
    // local -> undeclared local port: refused, and the transport is not called for it
    let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:5432/")]);
    assert!(matches!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()), Err(FetchError::NonHttps(_))));
    assert_eq!(t.calls(), 1);
    // local -> public http: refused, unsent
    let t = FakeGet::new(vec![redirect_to("http://example.com/")]);
    assert!(matches!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()), Err(FetchError::NonHttps(_))));
    assert_eq!(t.calls(), 1);
}

#[test]
fn a_public_page_cannot_redirect_to_an_undeclared_local_port_when_another_is_declared() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:5432/"), ok_resp("loc")]);
    let res = drive(&t, &p, Url::parse("https://example.org/a").unwrap());
    // A scheme refusal: the address is not declared, so it is no local hop.
    assert!(matches!(res, Err(FetchError::NonHttps(s)) if s == "http"));
    assert_eq!(t.calls(), 1, "the undeclared port is never requested");
}

#[test]
fn a_policy_from_raw_values_fails_on_a_bad_local_endpoint_and_names_the_key() {
    let e = FetchPolicy::from_raw(r#"["example.com"]"#, Some(r#"["localhost:1"]"#))
        .err()
        .expect("a bad entry must fail the start");
    let msg = e.to_string();
    assert!(msg.contains("KASTELLAN_WEB_LOCAL_ENDPOINTS"), "{msg}");
    assert!(msg.contains("localhost:1"), "{msg}");
    // A malformed allowlist still fails too.
    assert!(FetchPolicy::from_raw("example.com", None).is_err());
}

#[test]
fn a_policy_from_raw_values_holds_both_grants_and_no_local_one_when_unset() {
    let p = FetchPolicy::from_raw(r#"["example.com"]"#, Some(r#"["127.0.0.1:18711"]"#)).unwrap();
    assert!(p.allowlist.is_allowed("example.com"));
    assert!(p.local.contains("127.0.0.1".parse().unwrap(), 18711));
    let p = FetchPolicy::from_raw(r#"["example.com"]"#, None).unwrap();
    assert!(p.allowlist.is_allowed("example.com"));
    assert!(p.local.is_empty());
}

#[test]
fn check_hop_says_which_kind_of_hop_it_accepted() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    assert_eq!(check_hop(&p, &Url::parse("https://example.org/a").unwrap()).ok(), Some(HopKind::Public));
    assert_eq!(check_hop(&p, &Url::parse("http://127.0.0.1:18711/a").unwrap()).ok(), Some(HopKind::Local));
}

#[test]
fn a_public_page_cannot_redirect_to_a_local_endpoint() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:18711/admin?x=1")]);
    let e = drive(&t, &p, Url::parse("https://example.org/a").unwrap()).err().expect("must refuse");
    assert!(matches!(e, FetchError::LocalFromPublic(ref target) if target == "127.0.0.1:18711"));
    assert_eq!(t.calls(), 1, "the local endpoint is never requested");
}

#[test]
fn a_local_endpoint_may_redirect_to_itself_and_to_a_public_host() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    let t = FakeGet::new(vec![
        redirect_to("http://127.0.0.1:18711/b"),
        redirect_to("https://example.org/c"),
        ok_resp("final"),
    ]);
    let page = drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap())
        .unwrap_or_else(|_| panic!("expected ok"));
    assert_eq!(t.calls(), 3);
    assert_eq!(page.final_url, "https://example.org/c");
    assert_eq!(page.body, b"final");
}

#[test]
fn a_public_chain_that_reaches_local_only_at_the_third_hop_is_still_refused() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    let t = FakeGet::new(vec![redirect_to("https://example.org/b"), redirect_to("http://127.0.0.1:18711/x")]);
    let e = drive(&t, &p, Url::parse("https://example.org/a").unwrap()).err().expect("must refuse");
    assert!(matches!(e, FetchError::LocalFromPublic(_)));
    assert_eq!(t.calls(), 2);
}

#[test]
fn a_local_start_does_not_license_a_later_public_to_local_redirect() {
    // The rule is about the hop that issued the redirect, not the first URL.
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    let t = FakeGet::new(vec![redirect_to("https://example.org/b"), redirect_to("http://127.0.0.1:18711/x")]);
    let e = drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()).err().expect("must refuse");
    assert!(matches!(e, FetchError::LocalFromPublic(ref target) if target == "127.0.0.1:18711"));
    assert_eq!(t.calls(), 2);
}

fn hit(p: &FetchPolicy, origin: SearchOrigin, u: &str) -> Result<HopKind, HitDenied> {
    check_hit(p, origin, &Url::parse(u).unwrap())
}

#[test]
fn a_local_hit_is_allowed_only_from_a_local_search() {
    let p = policy(&[], &["[::1]:18712"]);
    assert_eq!(hit(&p, SearchOrigin::Local, "http://[::1]:18712/a").unwrap(), HopKind::Local);
    let denied = hit(&p, SearchOrigin::Public, "http://[::1]:18712/a").unwrap_err();
    assert!(
        matches!(&denied, HitDenied::LocalFromPublicSearch(ep) if ep == "[::1]:18712"),
        "{denied:?}"
    );
}

#[test]
fn a_public_hit_is_judged_by_check_hop_whatever_the_search() {
    let p = policy(&["docs.example.org"], &["[::1]:18712"]);
    for origin in [SearchOrigin::Public, SearchOrigin::Local] {
        assert_eq!(hit(&p, origin, "https://docs.example.org/a").unwrap(), HopKind::Public);
        let denied = hit(&p, origin, "https://evil.test/a").unwrap_err();
        assert!(
            matches!(&denied, HitDenied::Hop(HopDenied::HostDenied(h)) if h == "evil.test"),
            "{origin:?}: {denied:?}"
        );
    }
}

#[test]
fn another_spelling_of_the_local_endpoint_is_still_local() {
    // A public search must not get a local fetch by writing the address or the
    // scheme another way: the URL parser gives both one form.
    let p = policy(&[], &["[::1]:18712"]);
    for url in ["http://[0:0:0:0:0:0:0:1]:18712/x", "HTTP://[::1]:18712/x"] {
        let denied = hit(&p, SearchOrigin::Public, url).unwrap_err();
        assert!(
            matches!(&denied, HitDenied::LocalFromPublicSearch(ep) if ep == "[::1]:18712"),
            "{url}: {denied:?}"
        );
    }
    let denied = hit(&p, SearchOrigin::Public, "http://u:p@[::1]:18712/x").unwrap_err();
    assert!(matches!(denied, HitDenied::Hop(HopDenied::Userinfo)), "{denied:?}");
}

#[test]
fn a_search_endpoint_is_local_only_as_plain_http_to_a_declared_address() {
    let p = policy(&["searx.example.org", "[::1]", "127.0.0.1"], &["[::1]:18712"]);
    let origin = |u: &str| search_origin(&p, &Url::parse(u).unwrap());
    assert_eq!(origin("http://[::1]:18712/search"), SearchOrigin::Local);
    for public in [
        "http://[::1]:18713/search",    // another port of the same address
        "https://[::1]:18712/search",   // the declaration grants plain http only
        "http://127.0.0.1:8888/search", // a loopback SearXNG that searches the public web
        "https://searx.example.org/search",
    ] {
        assert_eq!(origin(public), SearchOrigin::Public, "{public}");
    }
}
