//! The TLS stack in `Cargo.lock`: rustls with ring, as `Cargo.toml` asks, and never OpenSSL or
//! aws-lc. A feature added to `kube`, or a dependency that turns one on, could bring either in
//! without any change to kurita's own code; this test fails when that happens.

use std::collections::BTreeSet;

/// Every package name in `Cargo.lock`.
fn locked_packages() -> BTreeSet<String> {
    let lock = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.lock"));
    let mut names = BTreeSet::new();
    let mut in_package = false;
    for line in lock.lines() {
        if line.starts_with('[') {
            in_package = line == "[[package]]";
        } else if in_package && let Some(rest) = line.strip_prefix("name = \"") {
            let name = rest.strip_suffix('"').expect("a quoted package name");
            names.insert(name.to_owned());
        }
    }
    names
}

#[test]
fn the_lock_has_no_openssl_and_no_aws_lc() {
    let packages = locked_packages();
    for forbidden in [
        "openssl",
        "openssl-sys",
        "hyper-openssl",
        "aws-lc-rs",
        "aws-lc-sys",
        "aws-lc-fips-sys",
    ] {
        assert!(
            !packages.contains(forbidden),
            "{forbidden} is in Cargo.lock: the TLS stack is rustls with ring only (Cargo.toml)"
        );
    }
}

#[test]
fn the_lock_has_rustls_with_ring() {
    let packages = locked_packages();
    for required in ["kurita", "kube-client", "rustls", "hyper-rustls", "ring"] {
        assert!(
            packages.contains(required),
            "{required} is missing from Cargo.lock"
        );
    }
}
