//! Every usage error with its exact text, every flag at its bounds, the defaults, hostile
//! arguments, and the help against the list of flags.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;

use super::*;

const LEASE: [&str; 2] = ["--leader-lease", "kurita/kurita-leader"];
const POD: &str = "kurita-7d9f8b6c5-x2x4z";

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// The arguments with `--leader-lease` first.
fn with_lease(rest: &[&str]) -> Vec<OsString> {
    let mut all = args(&LEASE);
    all.extend(args(rest));
    all
}

fn parse(list: &[OsString]) -> Result<RunConfig, UsageError> {
    parse_run(list, Some(OsStr::new(POD)))
}

fn fails(list: &[OsString]) -> String {
    match parse(list) {
        Ok(config) => panic!("accepted {list:?}: {config:?}"),
        Err(error) => error.message().to_owned(),
    }
}

fn names(prefix: &str, n: usize) -> Vec<String> {
    (0..n).map(|i| format!("{prefix}{i}")).collect()
}

fn repeated(flag: &str, values: &[String]) -> Vec<OsString> {
    let mut all = args(&LEASE);
    for value in values {
        all.push(flag.into());
        all.push(value.into());
    }
    all
}

#[test]
fn the_defaults() {
    let config = parse(&args(&LEASE)).expect("valid");
    assert_eq!(config.leader_lease().namespace().as_str(), "kurita");
    assert_eq!(config.leader_lease().name().as_str(), "kurita-leader");
    assert_eq!(config.identity().as_str(), POD);
    assert_eq!(config.namespaces(), &Namespaces::All);
    assert_eq!(config.remediation_days().get(), 7);
    assert_eq!(DEFAULT_REMEDIATION_DAYS, 7);
    assert!(config.gitops_markers().is_empty());
    assert_eq!(config.metrics_address().to_string(), "[::]:9090");
    assert_eq!(config.metrics_address(), DEFAULT_METRICS_ADDRESS);
}

#[test]
fn every_flag_is_read_in_any_order() {
    let config = parse(&args(&[
        "--metrics-address",
        "192.0.2.10:8080",
        "--namespace",
        "team-a",
        "--gitops-marker",
        "example.com/managed-by",
        "--remediation-days",
        "30",
        "--leader-lease",
        "ops/kurita",
        "--namespace",
        "team-b",
        "--gitops-marker",
        "owner",
    ]))
    .expect("valid");
    assert_eq!(config.leader_lease().namespace().as_str(), "ops");
    assert_eq!(config.leader_lease().name().as_str(), "kurita");
    let Namespaces::Listed(listed) = config.namespaces() else {
        panic!("{:?}", config.namespaces());
    };
    let listed: Vec<&str> = listed.iter().map(Namespace::as_str).collect();
    assert_eq!(listed, ["team-a", "team-b"]);
    assert_eq!(config.remediation_days().get(), 30);
    let markers: Vec<&str> = config
        .gitops_markers()
        .iter()
        .map(MarkerKey::as_str)
        .collect();
    assert_eq!(markers, ["example.com/managed-by", "owner"]);
    assert_eq!(config.metrics_address().to_string(), "192.0.2.10:8080");
}

#[test]
fn the_leader_lease_is_required_with_pod_name() {
    assert_eq!(
        fails(&[]),
        "kurita run needs --leader-lease <NAMESPACE>/<NAME>, the Lease that elects the replica \
         that acts"
    );
    assert_eq!(
        fails(&args(&["--namespace", "team-a"])),
        "kurita run needs --leader-lease <NAMESPACE>/<NAME>, the Lease that elects the replica \
         that acts"
    );
    let no_pod = "kurita run needs POD_NAME, the name this replica holds the Lease with (the \
                  chart sets it from the Pod's name)";
    for pod in [None, Some(OsStr::new(""))] {
        let error = parse_run(&args(&LEASE), pod).expect_err("no POD_NAME");
        assert_eq!(error.message(), no_pod);
    }
    // A mistake in a flag comes first: POD_NAME is checked last.
    let error = parse_run(&args(&["--namespace", "A"]), None).expect_err("a bad namespace");
    assert!(error.message().starts_with("--namespace takes"), "{error}");
}

#[test]
fn pod_name_is_a_pod_name() {
    for good in ["a", "kurita-0", "kurita.example", &"a".repeat(253)] {
        let config = parse_run(&args(&LEASE), Some(OsStr::new(good))).expect(good);
        assert_eq!(config.identity().as_str(), good);
    }
    let bad = |pod: &OsStr| {
        parse_run(&args(&LEASE), Some(pod))
            .expect_err("a bad POD_NAME")
            .message()
            .to_owned()
    };
    let prefix = "POD_NAME is not a Pod name (a DNS-1123 subdomain of at most 253 characters): ";
    assert_eq!(bad(OsStr::new("Kurita")), format!("{prefix}'Kurita'"));
    assert_eq!(bad(OsStr::new("kurita_0")), format!("{prefix}'kurita_0'"));
    assert_eq!(bad(OsStr::new("-kurita")), format!("{prefix}'-kurita'"));
    let long = "a".repeat(254);
    assert_eq!(
        bad(OsStr::new(&long)),
        format!("{prefix}'{}...'", "a".repeat(MAX_SHOWN_CHARS))
    );
    let invalid = OsString::from_vec(b"kurita-\xff".to_vec());
    assert_eq!(bad(&invalid), format!("{prefix}'kurita-\\u{{fffd}}'"));
}

#[test]
fn the_leader_lease_value() {
    let lease = |value: &str| fails(&args(&["--leader-lease", value]));
    for value in ["kurita", "/name", "kurita/", "a/b/c", "kurita//name"] {
        assert_eq!(
            lease(value),
            format!("--leader-lease takes <NAMESPACE>/<NAME>, not '{value}'")
        );
    }
    assert_eq!(
        lease("Kurita/leader"),
        "--leader-lease: 'Kurita' is not a namespace name"
    );
    assert_eq!(
        lease("kurita.example/leader"),
        "--leader-lease: 'kurita.example' is not a namespace name"
    );
    assert_eq!(
        lease(&format!("{}/leader", "a".repeat(64))),
        format!(
            "--leader-lease: '{}' is not a namespace name",
            "a".repeat(64)
        )
    );
    assert_eq!(
        lease(&format!("{}/leader", "a".repeat(100))),
        format!(
            "--leader-lease: '{}...' is not a namespace name",
            "a".repeat(MAX_SHOWN_CHARS)
        )
    );
    assert_eq!(
        lease("kurita/Leader"),
        "--leader-lease: 'Leader' is not a Lease name"
    );
    // The bounds: a namespace of 63 characters, a name of 253 (a subdomain, dots allowed).
    let namespace = "a".repeat(63);
    let name = [
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61),
    ]
    .join(".");
    assert_eq!(name.len(), 253);
    let config = parse(&args(&["--leader-lease", &format!("{namespace}/{name}")])).expect("valid");
    assert_eq!(config.leader_lease().namespace().as_str(), namespace);
    assert_eq!(config.leader_lease().name().as_str(), name);
    let too_long = format!("{name}d");
    assert!(
        lease(&format!("{namespace}/{too_long}")).ends_with("' is not a Lease name"),
        "254 characters"
    );
    assert_eq!(
        fails(&with_lease(&["--leader-lease", "kurita/other"])),
        "--leader-lease is given twice"
    );
}

#[test]
fn a_flag_without_a_value() {
    for flag in FLAGS {
        assert_eq!(fails(&args(&[flag])), format!("{flag} needs a value"));
        assert_eq!(fails(&with_lease(&[flag])), format!("{flag} needs a value"));
        assert_eq!(
            fails(&with_lease(&[flag, ""])),
            format!("{flag} needs a value")
        );
    }
}

#[test]
fn namespaces_up_to_the_bound() {
    assert_eq!(MAX_NAMESPACES, 32);
    let config = parse(&repeated("--namespace", &names("team-", MAX_NAMESPACES))).expect("32");
    let Namespaces::Listed(listed) = config.namespaces() else {
        panic!("{:?}", config.namespaces());
    };
    assert_eq!(listed.len(), MAX_NAMESPACES);
    assert_eq!(
        fails(&repeated(
            "--namespace",
            &names("team-", MAX_NAMESPACES + 1)
        )),
        "--namespace is given more than 32 times; kurita works in at most 32 namespaces (leave \
         --namespace out for every namespace)"
    );
    // The bound is checked as the flags come, so a list of any length stops at the 33rd.
    let many = repeated("--namespace", &names("team-", 10_000));
    assert!(fails(&many).starts_with("--namespace is given more than 32 times"));
    assert_eq!(
        fails(&with_lease(&[
            "--namespace",
            "team-a",
            "--namespace",
            "team-a"
        ])),
        "--namespace 'team-a' is given twice"
    );
    // The longest valid namespace, given twice, is shown whole.
    let longest = "n".repeat(63);
    assert_eq!(
        fails(&with_lease(&[
            "--namespace",
            &longest,
            "--namespace",
            &longest
        ])),
        format!("--namespace '{longest}' is given twice")
    );
}

#[test]
fn a_namespace_is_a_dns_label() {
    let text = |value: &str| {
        format!(
            "--namespace takes a namespace name (lowercase letters, digits and '-', starting and \
             ending with a letter or digit, at most 63 characters), not '{value}'"
        )
    };
    for bad in ["Team", "team.a", "-team", "team-", "team_a"] {
        assert_eq!(fails(&with_lease(&["--namespace", bad])), text(bad));
    }
    let longest = "a".repeat(63);
    assert!(parse(&with_lease(&["--namespace", &longest])).is_ok());
    assert_eq!(
        fails(&with_lease(&["--namespace", &"a".repeat(64)])),
        text(&"a".repeat(64))
    );
    assert_eq!(
        fails(&with_lease(&["--namespace", &"a".repeat(65)])),
        text(&format!("{}...", "a".repeat(MAX_SHOWN_CHARS)))
    );
}

#[test]
fn remediation_days_from_1_to_65535() {
    for (value, days) in [("1", 1), ("7", 7), ("65535", 65_535), ("007", 7)] {
        let config = parse(&with_lease(&["--remediation-days", value])).expect(value);
        assert_eq!(config.remediation_days().get(), days);
    }
    for bad in [
        "0",
        "65536",
        "-1",
        "+7",
        " 7",
        "7d",
        "1e3",
        "seven",
        "99999999999999999999",
    ] {
        assert_eq!(
            fails(&with_lease(&["--remediation-days", bad])),
            format!("--remediation-days takes a whole number of days from 1 to 65535, not '{bad}'")
        );
    }
    assert_eq!(
        fails(&with_lease(&[
            "--remediation-days",
            "7",
            "--remediation-days",
            "8"
        ])),
        "--remediation-days is given twice"
    );
}

#[test]
fn gitops_markers_up_to_the_bound() {
    assert_eq!(MAX_GITOPS_MARKERS, 16);
    let keys: Vec<String> = names("example.com/marker-", MAX_GITOPS_MARKERS);
    let config = parse(&repeated("--gitops-marker", &keys)).expect("16");
    assert_eq!(config.gitops_markers().len(), MAX_GITOPS_MARKERS);
    let keys: Vec<String> = names("example.com/marker-", MAX_GITOPS_MARKERS + 1);
    assert_eq!(
        fails(&repeated("--gitops-marker", &keys)),
        "--gitops-marker is given more than 16 times; kurita takes at most 16 extra marker keys"
    );
    assert_eq!(
        fails(&with_lease(&[
            "--gitops-marker",
            "owner",
            "--gitops-marker",
            "owner"
        ])),
        "--gitops-marker 'owner' is given twice"
    );
    let key = longest_marker_key();
    assert_eq!(
        fails(&with_lease(&[
            "--gitops-marker",
            &key,
            "--gitops-marker",
            &key
        ])),
        format!(
            "--gitops-marker '{}...' is given twice",
            &key[..MAX_SHOWN_CHARS]
        )
    );
    let text = |value: &str| {
        format!(
            "--gitops-marker takes a label or annotation key such as example.com/managed-by, not \
             '{value}'"
        )
    };
    for bad in [
        "Example.com/owner",
        "example.com/",
        "/owner",
        "a/b/c",
        "-owner",
        "own er",
    ] {
        assert_eq!(fails(&with_lease(&["--gitops-marker", bad])), text(bad));
    }
    let name = "a".repeat(63);
    assert!(parse(&with_lease(&["--gitops-marker", &name])).is_ok());
    assert_eq!(
        fails(&with_lease(&["--gitops-marker", &format!("{name}a")])),
        text(&format!("{name}a"))
    );
    assert_eq!(
        fails(&with_lease(&["--gitops-marker", &format!("{name}ab")])),
        text(&format!("{name}a..."))
    );
}

#[test]
fn the_metrics_address_is_an_address_and_a_port() {
    for (value, shown) in [
        ("[::]:9090", "[::]:9090"),
        ("0.0.0.0:9090", "0.0.0.0:9090"),
        ("[2001:db8::1]:1", "[2001:db8::1]:1"),
        ("192.0.2.1:65535", "192.0.2.1:65535"),
    ] {
        let config = parse(&with_lease(&["--metrics-address", value])).expect(value);
        assert_eq!(config.metrics_address().to_string(), shown);
    }
    // No host name, so no DNS lookup; no address without a port, no port without an address.
    for bad in [
        "localhost:9090",
        "example.com:9090",
        "9090",
        ":9090",
        "[::]",
        "[::]:65536",
    ] {
        assert_eq!(
            fails(&with_lease(&["--metrics-address", bad])),
            format!("--metrics-address takes an address and a port such as [::]:9090, not '{bad}'")
        );
    }
    assert_eq!(
        fails(&with_lease(&[
            "--metrics-address",
            "[::]:9090",
            "--metrics-address",
            "[::]:9091"
        ])),
        "--metrics-address is given twice"
    );
}

#[test]
fn unknown_flags_positionals_and_equals() {
    assert_eq!(
        fails(&with_lease(&["--dry-run"])),
        "unknown option '--dry-run'"
    );
    assert_eq!(fails(&with_lease(&["-n"])), "unknown option '-n'");
    assert_eq!(fails(&with_lease(&["--"])), "unknown option '--'");
    assert_eq!(fails(&with_lease(&["--help"])), "unknown option '--help'");
    assert_eq!(
        fails(&with_lease(&["team-a"])),
        "unexpected argument 'team-a'"
    );
    assert_eq!(fails(&args(&["run"])), "unexpected argument 'run'");
    // `--flag=value` is refused, as kausa refuses it, with the form that works.
    for flag in FLAGS {
        assert_eq!(
            fails(&args(&[&format!("{flag}=x")])),
            format!(
                "{flag} takes its value as the next argument ('{flag} <VALUE>'), not after '='"
            )
        );
    }
    assert_eq!(
        fails(&args(&["--dry-run=yes"])),
        "unknown option '--dry-run=yes'"
    );
}

/// The longest valid marker key: a prefix of 253 characters, `/` and a name of 63.
fn longest_marker_key() -> String {
    let label = |c: &str, n: usize| c.repeat(n);
    let prefix = [
        label("a", 63),
        label("b", 63),
        label("c", 63),
        label("d", 61),
    ]
    .join(".");
    assert_eq!(prefix.len(), 253);
    format!("{prefix}/{}", "e".repeat(63))
}

/// What a hostile argument can make of an error: one line of bounded length.
fn assert_one_bounded_line(message: &str) {
    assert!(
        message.chars().all(|c| c.is_ascii_graphic() || c == ' '),
        "{message:?}"
    );
    // The longest fixed text, plus the shown argument: 64 characters of at most 10 bytes each
    // (`\u{10ffff}`), and `...`.
    assert!(
        message.len() <= 200 + MAX_SHOWN_CHARS * 10 + 3,
        "{}",
        message.len()
    );
}

#[test]
fn hostile_arguments_give_one_bounded_line() {
    let hostile: Vec<OsString> = vec![
        OsString::from_vec(vec![0xff; 10_000]),
        OsString::from_vec(b"--namespace\xff".to_vec()),
        OsString::from("x".repeat(10_000)),
        OsString::from("\n".repeat(10_000)),
        OsString::from("a\nerror: forged\r\u{1b}[2J\u{0}\u{7f}\u{85}\u{2028}\u{2029}b"),
        OsString::from("\u{10ffff}\u{1}".repeat(5_000)),
    ];
    for arg in &hostile {
        // As an option, as a positional, and as the value of each flag.
        let mut cases = vec![
            vec![arg.clone()],
            with_lease(&[]).into_iter().chain([arg.clone()]).collect(),
        ];
        for flag in FLAGS {
            cases.push(vec![OsString::from(flag), arg.clone()]);
            let mut after = with_lease(&[]);
            after.extend([OsString::from(flag), arg.clone()]);
            cases.push(after);
        }
        for case in &cases {
            let message = fails(case);
            assert_one_bounded_line(&message);
        }
        let error = parse_run(&args(&LEASE), Some(arg)).expect_err("a hostile POD_NAME");
        assert_one_bounded_line(error.message());
    }
    // A valid value given twice is shown through the same cut: the longest valid namespace
    // (63 characters) fits, and the longest valid marker key (317) is cut. Neither has anything
    // to escape, so the message is at most the longest fixed text and MAX_SHOWN_CHARS + 3.
    let longest_namespace = "n".repeat(63);
    let longest_key = longest_marker_key();
    assert!(MarkerKey::new(&longest_key).is_some());
    assert!(MarkerKey::new(&format!("{longest_key}e")).is_none());
    for (flag, value) in [
        ("--namespace", longest_namespace.as_str()),
        ("--gitops-marker", longest_key.as_str()),
    ] {
        let message = fails(&with_lease(&[flag, value, flag, value]));
        assert_one_bounded_line(&message);
        assert!(
            message.len() <= 200 + MAX_SHOWN_CHARS + 3,
            "{}: {message}",
            message.len()
        );
    }
    let error = fails(&with_lease(&["a\nerror: forged\u{1b}[0m"]));
    assert_eq!(error, "unexpected argument 'a\\nerror: forged\\u{1b}[0m'");
}

#[test]
fn shown_cuts_and_escapes() {
    assert_eq!(shown(OsStr::new("plain")), "plain");
    assert_eq!(shown(OsStr::new("a\tb\nc\r")), "a\\tb\\nc\\r");
    assert_eq!(
        shown(OsStr::new("\u{2028}\u{2029}\u{85}")),
        "\\u{2028}\\u{2029}\\u{85}"
    );
    // A right-to-left override, a left-to-right isolate, a zero-width space and an ordinary
    // letter outside ASCII: none is shown raw.
    assert_eq!(
        shown(OsStr::new("a\u{202e}b\u{2066}c\u{200b}d é~ !")),
        "a\\u{202e}b\\u{2066}c\\u{200b}d \\u{e9}~ !"
    );
    let printable: String = (' '..='~').collect();
    assert_eq!(
        shown(OsStr::new(&printable)),
        format!("{}...", &printable[..64])
    );
    // The cut counts the argument's characters, not the escapes'.
    let exact = "é".repeat(MAX_SHOWN_CHARS);
    assert_eq!(shown(OsStr::new(&exact)), "\\u{e9}".repeat(MAX_SHOWN_CHARS));
    let over = format!("{exact}é");
    assert_eq!(
        shown(OsStr::new(&over)),
        format!("{}...", "\\u{e9}".repeat(MAX_SHOWN_CHARS))
    );
    assert_eq!(
        shown(&OsString::from_vec(vec![b'a', 0xff, b'b'])),
        "a\\u{fffd}b"
    );
}

#[test]
fn the_help_lists_every_flag_and_its_bounds() {
    let in_help: Vec<&str> = RUN_HELP
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("--"))
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    let flags: Vec<&str> = FLAGS.iter().map(|f| &f[2..]).collect();
    assert_eq!(
        in_help, flags,
        "one help entry per flag, in the order of FLAGS"
    );
    assert!(RUN_HELP.contains(&format!("up to {MAX_NAMESPACES};")));
    assert!(RUN_HELP.contains(&format!("(up to {MAX_GITOPS_MARKERS})")));
    assert!(RUN_HELP.contains(&format!(
        "(1-{}, default {DEFAULT_REMEDIATION_DAYS})",
        u16::MAX
    )));
    assert!(RUN_HELP.contains(&format!("default {DEFAULT_METRICS_ADDRESS}")));
    assert!(RUN_HELP.contains("POD_NAME"));
    for line in RUN_HELP.lines() {
        assert!(line.len() <= 80, "{line}");
    }
}
