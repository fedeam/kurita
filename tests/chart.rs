//! The chart against the binary, with no helm and no cluster.
//!
//! `tests/chart/render.sh` renders the chart in each configuration it tests and keeps the
//! container's arguments in `tests/chart/args.json`; it fails when that file differs from the
//! render. Here each entry is parsed by `kurita run`'s own parser, and what it parsed must equal
//! what the chart passed. The chart's bounds, its Remediation and Incident rules and its
//! CustomResourceDefinition are pinned to the binary's constants.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};

use kurita::cli::{MAX_GITOPS_MARKERS, MAX_NAMESPACES, Namespaces, parse_run};
use kurita::{incidents, record_requests, remediation, source};
use serde_json::Value;

const ARGS: &str = include_str!("chart/args.json");
const HELPERS: &str = include_str!("../charts/kurita/templates/_helpers.tpl");
const CRD: &str = include_str!("../charts/kurita/templates/remediation-crd.yaml");
const READER: &str = include_str!("../charts/kurita/templates/remediation-reader.yaml");

/// One render: the Deployment's name and the container's arguments.
struct Render {
    deployment: String,
    args: Vec<String>,
}

/// Every entry of `args.json`, by the name `render.sh` gave its render.
fn renders() -> BTreeMap<String, Render> {
    let json: Value = serde_json::from_str(ARGS).expect("args.json is JSON");
    let entries = json.as_object().expect("args.json is an object");
    entries
        .iter()
        .map(|(name, entry)| {
            let deployment = entry["deployment"].as_str().expect("a Deployment name");
            let args = entry["args"]
                .as_array()
                .expect("an argument list")
                .iter()
                .map(|arg| arg.as_str().expect("a string argument").to_owned())
                .collect();
            let render = Render {
                deployment: deployment.to_owned(),
                args,
            };
            (name.clone(), render)
        })
        .collect()
}

/// The values that follow each `flag` in `args`, in order.
fn values<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
        .collect()
}

/// A Pod name the Deployment's ReplicaSet could give, as the kubelet sets `POD_NAME`.
fn pod_name(deployment: &str) -> OsString {
    OsString::from(format!("{deployment}-5d8f7c9b4-abcde"))
}

fn os(args: &[String]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// The group and the version of an `apiVersion`.
fn group_version(api_version: &str) -> (&str, &str) {
    api_version.split_once('/').expect("a group and a version")
}

/// The rules of a template, as (group, resource, verbs), from its `- apiGroups:`, `resources:`
/// and `verbs:` lines, one group and one resource each.
fn rules(template: &str) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    let mut group = None;
    let mut resource = None;
    for line in template.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("- apiGroups: [\"") {
            group = Some(rest.strip_suffix("\"]").expect("one group").to_owned());
        } else if let Some(rest) = line.strip_prefix("resources: [\"") {
            resource = Some(rest.strip_suffix("\"]").expect("one resource").to_owned());
        } else if let Some(rest) = line.strip_prefix("verbs: ") {
            let group = group.take().expect("a group before the verbs");
            let resource = resource.take().expect("a resource before the verbs");
            found.push((group, resource, rest.to_owned()));
        }
    }
    found
}

#[test]
fn every_rendered_argument_list_parses_as_the_chart_meant() {
    let renders = renders();
    // The matrix (16), its two namespaced extras and the one-field renders: a shorter file means
    // render.sh lost renders.
    assert!(
        renders.len() >= 40,
        "only {} renders in args.json",
        renders.len()
    );
    for (name, render) in &renders {
        let args = &render.args;
        assert_eq!(args.first().map(String::as_str), Some("run"), "{name}");
        let config = parse_run(&os(&args[1..]), Some(&pod_name(&render.deployment)))
            .unwrap_or_else(|error| panic!("{name}: {}", error.message()));

        let lease = config.leader_lease();
        let expected_lease = format!("{}/{}", lease.namespace().as_str(), lease.name().as_str());
        assert_eq!(
            values(args, "--leader-lease"),
            [expected_lease.as_str()],
            "{name}"
        );
        assert_eq!(
            lease.name().as_str(),
            format!("{}-leader", render.deployment),
            "{name}"
        );

        let listed = values(args, "--namespace");
        match config.namespaces() {
            Namespaces::All => assert!(listed.is_empty(), "{name}"),
            Namespaces::Listed(parsed) => {
                let parsed: Vec<&str> = parsed.iter().map(|ns| ns.as_str()).collect();
                assert_eq!(parsed, listed, "{name}");
            }
        }

        let days = values(args, "--remediation-days");
        assert_eq!(
            days,
            [config.remediation_days().get().to_string()],
            "{name}"
        );

        let markers: Vec<&str> = config.gitops_markers().iter().map(|m| m.as_str()).collect();
        assert_eq!(markers, values(args, "--gitops-marker"), "{name}");

        let address = values(args, "--metrics-address");
        assert_eq!(address, ["[::]:9090"], "{name}");
        assert_eq!(
            config.metrics_address(),
            kurita::cli::DEFAULT_METRICS_ADDRESS,
            "{name}"
        );
    }
}

#[test]
fn the_bounds_render_reaches_every_bound_of_the_parser() {
    let renders = renders();
    let bounds = renders
        .get("field-bounds")
        .expect("render.sh keeps the bounds render");
    let config = parse_run(&os(&bounds.args[1..]), Some(&pod_name(&bounds.deployment)))
        .unwrap_or_else(|error| panic!("{}", error.message()));
    let Namespaces::Listed(namespaces) = config.namespaces() else {
        panic!("the bounds render lists namespaces");
    };
    assert_eq!(namespaces.len(), MAX_NAMESPACES);
    assert!(namespaces.iter().all(|ns| ns.as_str().len() == 63));
    assert_eq!(config.gitops_markers().len(), MAX_GITOPS_MARKERS);
    let longest = config.gitops_markers()[0].as_str();
    let (prefix, key) = longest.split_once('/').expect("a prefixed key");
    assert_eq!((prefix.len(), key.len()), (253, 63));
    assert_eq!(config.remediation_days().get(), u16::MAX);

    // One more of each, or one day out of range, is refused by the parser as by the chart.
    let mut namespace = bounds.args[1..].to_vec();
    namespace.extend(["--namespace".to_owned(), "one-more".to_owned()]);
    let mut marker = bounds.args[1..].to_vec();
    marker.extend(["--gitops-marker".to_owned(), "one-more".to_owned()]);
    let pod = pod_name(&bounds.deployment);
    assert!(
        parse_run(&os(&namespace), Some(&pod)).is_err(),
        "33 namespaces"
    );
    assert!(parse_run(&os(&marker), Some(&pod)).is_err(), "17 markers");
    for days in ["0", "65536"] {
        let args = os(&[
            "--leader-lease".to_owned(),
            "kurita-system/kurita-leader".to_owned(),
            "--remediation-days".to_owned(),
            days.to_owned(),
        ]);
        assert!(
            parse_run(&args, Some(OsStr::new("kurita-0"))).is_err(),
            "{days} days"
        );
    }
}

/// The lines of the helpers, trimmed.
fn helper_lines() -> Vec<&'static str> {
    HELPERS.lines().map(str::trim).collect()
}

/// Whether `text` matches `pattern`, a `^(…|…)$` alternation of digits, `[a-b]` classes and
/// `{n}` or `{m,n}` counts: the only syntax the days pattern uses. Panics on anything else.
fn matches_days_pattern(pattern: &str, text: &str) -> bool {
    let body = pattern
        .strip_prefix("^(")
        .and_then(|p| p.strip_suffix(")$"))
        .expect("^(…)$");
    body.split('|').any(|branch| {
        // Each atom: the digits it takes and how many times, at least and at most.
        let mut atoms: Vec<(char, char, usize, usize)> = Vec::new();
        let mut chars = branch.chars().peekable();
        while let Some(c) = chars.next() {
            let (low, high) = match c {
                '[' => {
                    let low = chars.next().unwrap();
                    assert_eq!(chars.next(), Some('-'));
                    let high = chars.next().unwrap();
                    assert_eq!(chars.next(), Some(']'));
                    (low, high)
                }
                '0'..='9' => (c, c),
                other => panic!("not in the days pattern's syntax: {other}"),
            };
            let (mut least, mut most) = (1, 1);
            if chars.peek() == Some(&'{') {
                let count: String = chars.by_ref().skip(1).take_while(|&c| c != '}').collect();
                let (m, n) = count.split_once(',').unwrap_or((&count, &count));
                (least, most) = (m.parse().unwrap(), n.parse().unwrap());
            }
            atoms.push((low, high, least, most));
        }
        fn walk(atoms: &[(char, char, usize, usize)], text: &[char]) -> bool {
            let Some(&(low, high, least, most)) = atoms.first() else {
                return text.is_empty();
            };
            (least..=most).any(|n| {
                n <= text.len()
                    && text[..n].iter().all(|c| (low..=high).contains(c))
                    && walk(&atoms[1..], &text[n..])
            })
        }
        walk(&atoms, &text.chars().collect::<Vec<_>>())
    })
}

/// Each bound the chart checks is the whole comparison, as written in `kurita.validate`, with the
/// parser's constant in it; `tests/chart/render.sh` renders each bound and refuses one past it.
#[test]
fn the_charts_bound_checks_compare_with_the_parsers_constants() {
    let lines = helper_lines();
    // Namespaces: `$max` is set once, to the parser's bound, and the count is compared with it.
    let assigned: Vec<_> = lines.iter().filter(|l| l.contains("$max :=")).collect();
    assert_eq!(
        assigned,
        [&format!("{{{{- $max := {MAX_NAMESPACES} }}}}").as_str()]
    );
    assert!(!HELPERS.contains("$max ="), "$max is not set again");
    let uses: Vec<_> = lines.iter().filter(|l| l.contains("$max")).collect();
    assert_eq!(
        uses,
        [
            &format!("{{{{- $max := {MAX_NAMESPACES} }}}}").as_str(),
            &"{{- if gt (len $namespaces) $max }}",
            &"{{- fail (printf \"rbac.namespaces lists %d namespaces; kurita watches at most %d \
              (use rbac.scope=cluster instead)\" (len $namespaces) $max) }}",
        ]
    );
    // Markers: the count compared with the parser's bound, and nothing else compares it.
    let markers: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("(len $markers)"))
        .collect();
    assert_eq!(
        markers,
        [
            &format!("{{{{- if gt (len $markers) {MAX_GITOPS_MARKERS} }}}}").as_str(),
            &format!(
                "{{{{- fail (printf \"gitops.extraMarkers lists %d keys; kurita takes at most \
                 {MAX_GITOPS_MARKERS} extra marker keys\" (len $markers)) }}}}"
            )
            .as_str(),
        ]
    );
    // Days: the pattern takes exactly 1 to u16::MAX, and the check refuses what it does not take.
    let check: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("regexMatch") && l.ends_with("$days) }}"))
        .collect();
    assert_eq!(check.len(), 1, "one check of the days");
    let pattern = check[0]
        .strip_prefix("{{- if not (regexMatch \"")
        .and_then(|l| l.strip_suffix("\" $days) }}"))
        .expect("the days are refused when the pattern does not match");
    for n in 0..=100_000_u32 {
        let taken = matches_days_pattern(pattern, &n.to_string());
        assert_eq!(taken, (1..=u32::from(u16::MAX)).contains(&n), "{n} days");
    }
    for text in ["", "01", "007", "1000000", "-1", "7.5"] {
        assert!(!matches_days_pattern(pattern, text), "{text:?}");
    }
    let days = format!(
        "remediations.days must be a whole number of days from 1 to {}",
        u16::MAX
    );
    assert!(HELPERS.contains(&days));
}

#[test]
fn the_remediation_rules_and_crd_name_the_binarys_resource() {
    let (group, version) = group_version(remediation::API_VERSION);
    let ours: Vec<_> = rules(HELPERS)
        .into_iter()
        .filter(|(g, r, _)| g == group || r == record_requests::PLURAL)
        .collect();
    let expected = (
        group.to_owned(),
        record_requests::PLURAL.to_owned(),
        r#"["create", "list", "delete"]"#.to_owned(),
    );
    assert_eq!(ours, [expected]);
    let reader = (
        group.to_owned(),
        record_requests::PLURAL.to_owned(),
        r#"["get", "list", "watch"]"#.to_owned(),
    );
    assert_eq!(rules(READER), [reader]);

    let crd: Vec<&str> = CRD.lines().map(str::trim).collect();
    let name = format!("name: {}.{group}", record_requests::PLURAL);
    for line in [
        name.as_str(),
        &format!("group: {group}"),
        &format!("kind: {}", remediation::KIND),
        &format!("plural: {}", record_requests::PLURAL),
        &format!("- name: {version}"),
    ] {
        assert!(
            crd.contains(&line),
            "the CustomResourceDefinition has no '{line}'"
        );
    }
}

#[test]
fn the_incident_rule_names_the_sources_resource() {
    let (group, _) = group_version(incidents::API_VERSION);
    let theirs: Vec<_> = rules(HELPERS)
        .into_iter()
        .filter(|(g, r, _)| g == group || r == source::PLURAL)
        .collect();
    let expected = (
        group.to_owned(),
        source::PLURAL.to_owned(),
        r#"["list", "watch"]"#.to_owned(),
    );
    assert_eq!(theirs, [expected]);
}
