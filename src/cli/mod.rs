//! The arguments of `kurita run`, parsed into one checked configuration
//! ([Metrics and logs](https://github.com/fedeam/kurita/blob/main/docs/reference/metrics-and-logs.md)
//! and ADR 0008 point 12, proposed).
//!
//! [`parse_run`] takes the arguments after `run` and the value of `POD_NAME`, both read by the
//! caller: this module reads no environment variable and no file. Each mistake has its own fixed
//! text; an argument from the command line appears in it only through [`shown`], which cuts it
//! and escapes its control characters, so an error is one bounded line whatever was passed.
//!
//! As in kausa, a value is the next argument (`--namespace dev`); `--namespace=dev` is refused,
//! with an error that says so. The binary does not call this yet: `kurita run` stays a usage error
//! until the change that writes the loop.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use crate::decision::{Namespace, ObjectName};
use crate::live_reads::MarkerKey;
use crate::remediation::RetentionDays;

/// The most namespaces `--namespace` lists: kausa's bound for its own flag (kausa
/// `src/main.rs:53-55`, from its `docs/adr/0013-namespaced-install-mode.md`), whose namespaced
/// install mode kurita's permissions follow (ADR 0006 point 11). [`RUN_HELP`] spells it out.
pub const MAX_NAMESPACES: usize = 32;

/// The most keys `--gitops-marker` adds. No ADR sets it: the bound keeps the configuration
/// finite, and is more than twice the six label and annotation keys kurita knows by itself
/// (ADR 0006 point 6). [`RUN_HELP`] spells it out.
pub const MAX_GITOPS_MARKERS: usize = 16;

/// `--remediation-days` when it is not given: `remediations.days`'s default (ADR 0008 point 8).
pub const DEFAULT_REMEDIATION_DAYS: u16 = 7;
const _: () = assert!(DEFAULT_REMEDIATION_DAYS >= 1);

/// `--metrics-address` when it is not given: every address, port 9090.
pub const DEFAULT_METRICS_ADDRESS: SocketAddr =
    SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 9090);

/// The most characters of an argument an error shows; more is cut and marked with `...`.
pub const MAX_SHOWN_CHARS: usize = 64;

/// The flags of `kurita run`, each backed by the ADR point its help line names.
pub const FLAGS: [&str; 5] = [
    "--leader-lease",
    "--namespace",
    "--remediation-days",
    "--gitops-marker",
    "--metrics-address",
];

/// The help of `kurita run`, for the binary's help once it routes `run`. A test keeps it equal to
/// [`FLAGS`] and to the bounds and defaults above.
pub const RUN_HELP: &str = concat!(
    "Options of kurita run:\n",
    "  --leader-lease <NAMESPACE>/<NAME>  Act only while holding this Lease\n",
    "                            (required; POD_NAME is this replica's identity)\n",
    "  --namespace <NAME>        Work only in this namespace; repeat for more\n",
    "                            (up to 32; none means every namespace)\n",
    "  --remediation-days <N>    Keep each Remediation N days (1-65535, default 7)\n",
    "  --gitops-marker <KEY>     One more label or annotation key that marks an\n",
    "                            object as managed by GitOps; repeat for more\n",
    "                            (up to 16)\n",
    "  --metrics-address <ADDR>  Serve /metrics, /healthz and /readyz there\n",
    "                            (an address and a port, default [::]:9090)\n",
);

/// The Lease that elects the replica that acts (ADR 0006 point 10).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LeaderLease {
    namespace: Namespace,
    name: ObjectName,
}

impl LeaderLease {
    /// The Lease's namespace.
    pub fn namespace(&self) -> &Namespace {
        &self.namespace
    }

    /// The Lease's name.
    pub fn name(&self) -> &ObjectName {
        &self.name
    }
}

/// Where kurita works (ADR 0006 point 11).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Namespaces {
    /// No `--namespace`: every namespace.
    All,
    /// The listed namespaces, in the order given: at least one, at most [`MAX_NAMESPACES`], no
    /// two the same.
    Listed(Vec<Namespace>),
}

/// The checked configuration of `kurita run`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RunConfig {
    leader_lease: LeaderLease,
    identity: ObjectName,
    namespaces: Namespaces,
    remediation_days: RetentionDays,
    gitops_markers: Vec<MarkerKey>,
    metrics_address: SocketAddr,
}

impl RunConfig {
    /// `--leader-lease`.
    pub fn leader_lease(&self) -> &LeaderLease {
        &self.leader_lease
    }

    /// `POD_NAME`: the identity this replica holds the Lease with, a valid Pod name.
    pub fn identity(&self) -> &ObjectName {
        &self.identity
    }

    /// `--namespace`.
    pub fn namespaces(&self) -> &Namespaces {
        &self.namespaces
    }

    /// `--remediation-days`, or [`DEFAULT_REMEDIATION_DAYS`].
    pub fn remediation_days(&self) -> RetentionDays {
        self.remediation_days
    }

    /// `--gitops-marker`, in the order given: at most [`MAX_GITOPS_MARKERS`], no two the same.
    /// What `live_reads::read` takes as its extra marker keys.
    pub fn gitops_markers(&self) -> &[MarkerKey] {
        &self.gitops_markers
    }

    /// `--metrics-address`, or [`DEFAULT_METRICS_ADDRESS`].
    pub fn metrics_address(&self) -> SocketAddr {
        self.metrics_address
    }
}

/// A usage error: one line, with no line end, that the binary prints after `error: ` before it
/// exits with status 2.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UsageError(String);

impl UsageError {
    /// The message.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

/// An argument as an error shows it: through `to_string_lossy`, cut to [`MAX_SHOWN_CHARS`]
/// characters (then `...`), with every character that is not ASCII graphic or the ASCII space
/// written as its Rust escape (`\n`, `\u{1b}`, `\u{202e}`, `\u{e9}`): no control character,
/// line or paragraph separator, bidirectional override, isolate or invisible character reaches
/// the message raw, so it cannot end the line or reorder what a terminal shows.
pub fn shown(arg: &OsStr) -> String {
    let text = arg.to_string_lossy();
    let mut out = String::new();
    let mut chars = text.chars();
    for c in chars.by_ref().take(MAX_SHOWN_CHARS) {
        if c.is_ascii_graphic() || c == ' ' {
            out.push(c);
        } else {
            out.extend(c.escape_default());
        }
    }
    if chars.next().is_some() {
        out.push_str("...");
    }
    out
}

fn error(message: String) -> UsageError {
    UsageError(message)
}

/// Parses the arguments of `kurita run` (those after `run`) and `POD_NAME`'s value (`None` when
/// unset). Every flag is checked as it comes, and `POD_NAME` last, once `--leader-lease` is known;
/// the first mistake is the error.
pub fn parse_run(args: &[OsString], pod_name: Option<&OsStr>) -> Result<RunConfig, UsageError> {
    let mut leader_lease: Option<LeaderLease> = None;
    let mut namespaces: Vec<Namespace> = Vec::new();
    let mut remediation_days: Option<RetentionDays> = None;
    let mut gitops_markers: Vec<MarkerKey> = Vec::new();
    let mut metrics_address: Option<SocketAddr> = None;

    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let Some(flag) = FLAGS.iter().copied().find(|f| arg.to_str() == Some(*f)) else {
            return Err(unknown(arg));
        };
        let value = match args.next() {
            Some(value) if !value.is_empty() => value,
            _ => return Err(error(format!("{flag} needs a value"))),
        };
        let text = value.to_str();
        match flag {
            "--leader-lease" => {
                if leader_lease.is_some() {
                    return Err(error("--leader-lease is given twice".into()));
                }
                leader_lease = Some(parse_leader_lease(value)?);
            }
            "--namespace" => {
                let Some(namespace) = text.and_then(Namespace::new) else {
                    return Err(error(format!(
                        "--namespace takes a namespace name (lowercase letters, digits and '-', \
                         starting and ending with a letter or digit, at most 63 characters), \
                         not '{}'",
                        shown(value)
                    )));
                };
                if namespaces.contains(&namespace) {
                    return Err(error(format!(
                        "--namespace '{}' is given twice",
                        shown(value)
                    )));
                }
                if namespaces.len() == MAX_NAMESPACES {
                    return Err(error(format!(
                        "--namespace is given more than {MAX_NAMESPACES} times; kurita works in \
                         at most {MAX_NAMESPACES} namespaces (leave --namespace out for every \
                         namespace)"
                    )));
                }
                namespaces.push(namespace);
            }
            "--remediation-days" => {
                if remediation_days.is_some() {
                    return Err(error("--remediation-days is given twice".into()));
                }
                let days = text
                    .filter(|t| t.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|t| t.parse::<u16>().ok())
                    .and_then(RetentionDays::new);
                let Some(days) = days else {
                    return Err(error(format!(
                        "--remediation-days takes a whole number of days from 1 to {}, not '{}'",
                        u16::MAX,
                        shown(value)
                    )));
                };
                remediation_days = Some(days);
            }
            "--gitops-marker" => {
                let Some(key) = text.and_then(MarkerKey::new) else {
                    return Err(error(format!(
                        "--gitops-marker takes a label or annotation key such as \
                         example.com/managed-by, not '{}'",
                        shown(value)
                    )));
                };
                if gitops_markers.contains(&key) {
                    return Err(error(format!(
                        "--gitops-marker '{}' is given twice",
                        shown(value)
                    )));
                }
                if gitops_markers.len() == MAX_GITOPS_MARKERS {
                    return Err(error(format!(
                        "--gitops-marker is given more than {MAX_GITOPS_MARKERS} times; kurita \
                         takes at most {MAX_GITOPS_MARKERS} extra marker keys"
                    )));
                }
                gitops_markers.push(key);
            }
            _ => {
                if metrics_address.is_some() {
                    return Err(error("--metrics-address is given twice".into()));
                }
                let Some(address) = text.and_then(|t| t.parse::<SocketAddr>().ok()) else {
                    return Err(error(format!(
                        "--metrics-address takes an address and a port such as [::]:9090, \
                         not '{}'",
                        shown(value)
                    )));
                };
                metrics_address = Some(address);
            }
        }
    }

    let Some(leader_lease) = leader_lease else {
        return Err(error(
            "kurita run needs --leader-lease <NAMESPACE>/<NAME>, the Lease that elects the \
             replica that acts"
                .into(),
        ));
    };
    let identity = check_pod_name(pod_name)?;
    let remediation_days = remediation_days.unwrap_or_else(|| {
        RetentionDays::new(DEFAULT_REMEDIATION_DAYS).expect("the default is at least 1")
    });
    Ok(RunConfig {
        leader_lease,
        identity,
        namespaces: if namespaces.is_empty() {
            Namespaces::All
        } else {
            Namespaces::Listed(namespaces)
        },
        remediation_days,
        gitops_markers,
        metrics_address: metrics_address.unwrap_or(DEFAULT_METRICS_ADDRESS),
    })
}

/// The error for an argument that is not one of [`FLAGS`]: a known flag with `=value` (refused,
/// as kausa does), another option, or a positional argument.
fn unknown(arg: &OsStr) -> UsageError {
    let lossy = arg.to_string_lossy();
    let joined = lossy
        .split_once('=')
        .and_then(|(name, _)| FLAGS.iter().find(|f| **f == name));
    if let Some(flag) = joined {
        return error(format!(
            "{flag} takes its value as the next argument ('{flag} <VALUE>'), not after '='"
        ));
    }
    if lossy.starts_with('-') {
        error(format!("unknown option '{}'", shown(arg)))
    } else {
        error(format!("unexpected argument '{}'", shown(arg)))
    }
}

/// Splits `--leader-lease`'s value, as kausa does: exactly one `/` between a namespace name and a
/// Lease name (a DNS-1123 subdomain).
fn parse_leader_lease(value: &OsStr) -> Result<LeaderLease, UsageError> {
    let parts = value
        .to_str()
        .and_then(|v| v.split_once('/'))
        .filter(|(namespace, name)| {
            !namespace.is_empty() && !name.is_empty() && !name.contains('/')
        });
    let Some((namespace, name)) = parts else {
        return Err(error(format!(
            "--leader-lease takes <NAMESPACE>/<NAME>, not '{}'",
            shown(value)
        )));
    };
    let Some(namespace) = Namespace::new(namespace) else {
        return Err(error(format!(
            "--leader-lease: '{}' is not a namespace name",
            shown(OsStr::new(namespace))
        )));
    };
    let Some(name) = ObjectName::new(name) else {
        return Err(error(format!(
            "--leader-lease: '{}' is not a Lease name",
            shown(OsStr::new(name))
        )));
    };
    Ok(LeaderLease { namespace, name })
}

/// `POD_NAME`: set, and a Pod's name (a DNS-1123 subdomain of at most 253 characters), unlike
/// kausa, which takes any 253 bytes: the Pod's name is what the chart sets it from.
fn check_pod_name(pod_name: Option<&OsStr>) -> Result<ObjectName, UsageError> {
    let Some(value) = pod_name.filter(|v| !v.is_empty()) else {
        return Err(error(
            "kurita run needs POD_NAME, the name this replica holds the Lease with (the chart \
             sets it from the Pod's name)"
                .into(),
        ));
    };
    value.to_str().and_then(ObjectName::new).ok_or_else(|| {
        error(format!(
            "POD_NAME is not a Pod name (a DNS-1123 subdomain of at most 253 characters): '{}'",
            shown(value)
        ))
    })
}

#[cfg(test)]
mod tests;
