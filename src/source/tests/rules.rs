//! The permissions: every method and path the source can send, against the rules of 0006 point
//! 11 and 0008 point 7. The fake API server checks each request it saw against the same rules.

use std::collections::BTreeSet;

use super::super::client::request;
use super::super::machine::Request;
use super::*;

/// The rules of 0006 point 11, as 0008 point 7 updates it, for kausa's resource, as (group,
/// resource, verb): `list` and `watch` on `incidents`, and never `get` or any write on them or on
/// `incidents/status`.
pub(super) const RULES: [(&str, &str, &str); 2] = [
    ("kausa.fedeam.com", "incidents", "list"),
    ("kausa.fedeam.com", "incidents", "watch"),
];

/// The rule a request line needs, as the API server's authorizer reads it: the group from the
/// path, the resource and any subresource, and the verb from the method, `watch` for a `GET` of a
/// collection with `watch=true` and `list` without. Each namespace is checked to be a valid one,
/// and the query to hold only what the source sends.
pub(super) fn rule(line: &str) -> (&'static str, &'static str, &'static str) {
    let (method, rest) = line.split_once(' ').unwrap();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let rest = path
        .strip_prefix("/apis/kausa.fedeam.com/v1alpha1/")
        .unwrap_or_else(|| panic!("another group or version: {line}"));
    let rest = match rest.strip_prefix("namespaces/") {
        Some(rest) => {
            let (namespace, rest) = rest.split_once('/').expect("a resource");
            assert!(Namespace::new(namespace).is_some(), "{line}");
            rest
        }
        None => rest,
    };
    let mut parts = rest.split('/');
    assert_eq!(parts.next(), Some("incidents"), "another resource: {line}");
    assert_eq!(parts.next(), None, "an object or a subresource: {line}");
    let pairs: Vec<&str> = query.split('&').filter(|pair| !pair.is_empty()).collect();
    let verb = match method {
        "GET" if pairs.contains(&"watch=true") => {
            let mut fixed: Vec<&str> = pairs
                .iter()
                .copied()
                .filter(|pair| !pair.starts_with("resourceVersion="))
                .collect();
            fixed.sort_unstable();
            assert_eq!(
                fixed,
                [
                    "allowWatchBookmarks=true",
                    "timeoutSeconds=290",
                    "watch=true"
                ],
                "{line}"
            );
            let versions: Vec<&str> = pairs
                .iter()
                .filter_map(|pair| pair.strip_prefix("resourceVersion="))
                .collect();
            let digits = |rv: &str| !rv.is_empty() && rv.bytes().all(|b| b.is_ascii_digit());
            assert!(matches!(versions[..], [rv] if digits(rv)), "{line}");
            "watch"
        }
        "GET" => {
            assert!(pairs.contains(&"limit=10"), "{line}");
            for pair in &pairs {
                assert!(
                    *pair == "limit=10" || pair.starts_with("continue="),
                    "{line}"
                );
            }
            "list"
        }
        _ => panic!("a verb no rule allows: {line}"),
    };
    ("kausa.fedeam.com", "incidents", verb)
}

/// A request as one line: its method, path and query.
fn line_of(built: &http::Request<Vec<u8>>) -> String {
    let uri = built.uri();
    match uri.query() {
        Some(query) => format!("{} {}?{query}", built.method(), uri.path()),
        None => format!("{} {}", built.method(), uri.path()),
    }
}

#[test]
fn every_request_the_source_can_send_is_one_the_rules_allow() {
    // Every request the machine can ask for, in both scopes: the first page, a next page (with a
    // token that would break a query not encoded), and a watch.
    let requests = [
        Request::List { token: None },
        Request::List {
            token: Some("a&watch=true/b".to_owned()),
        },
        Request::Watch {
            resource_version: "12345".to_owned(),
        },
    ];
    let mut needed = BTreeSet::new();
    let mut lines = Vec::new();
    for namespace in [None, Some(ns(SHOP))] {
        for asked in &requests {
            let built = request(namespace.as_ref(), asked).expect("a request");
            assert!(built.body().is_empty());
            let line = line_of(&built);
            needed.insert(rule(&line));
            lines.push(line);
        }
    }
    assert_eq!(needed, RULES.into_iter().collect::<BTreeSet<_>>());
    assert_eq!(
        lines,
        [
            "GET /apis/kausa.fedeam.com/v1alpha1/incidents?&limit=10",
            "GET /apis/kausa.fedeam.com/v1alpha1/incidents?&limit=10&continue=a%26watch%3Dtrue%2Fb",
            "GET /apis/kausa.fedeam.com/v1alpha1/incidents?&watch=true&timeoutSeconds=290\
             &allowWatchBookmarks=true&resourceVersion=12345",
            "GET /apis/kausa.fedeam.com/v1alpha1/namespaces/shop/incidents?&limit=10",
            "GET /apis/kausa.fedeam.com/v1alpha1/namespaces/shop/incidents?&limit=10\
             &continue=a%26watch%3Dtrue%2Fb",
            "GET /apis/kausa.fedeam.com/v1alpha1/namespaces/shop/incidents?&watch=true\
             &timeoutSeconds=290&allowWatchBookmarks=true&resourceVersion=12345",
        ]
    );
}

#[test]
fn the_rules_refuse_what_the_source_must_not_send() {
    let refused = [
        "GET /apis/kausa.fedeam.com/v1alpha1/namespaces/shop/incidents/kausa.1.2",
        "GET /apis/kausa.fedeam.com/v1alpha1/namespaces/shop/incidents/kausa.1.2/status",
        "POST /apis/kausa.fedeam.com/v1alpha1/namespaces/shop/incidents",
        "DELETE /apis/kausa.fedeam.com/v1alpha1/namespaces/shop/incidents",
        "GET /apis/kausa.fedeam.com/v1alpha1/incidents?&limit=10&resourceVersion=1",
        "GET /apis/kausa.fedeam.com/v1alpha1/incidents?&watch=true&resourceVersion=1",
        "GET /apis/kurita.fedeam.com/v1alpha1/remediations?&limit=10",
        "GET /apis/kausa.fedeam.com/v1alpha1/namespaces/Shop/incidents?&limit=10",
    ];
    for line in refused {
        assert!(
            std::panic::catch_unwind(|| rule(line)).is_err(),
            "{line} is allowed"
        );
    }
}
