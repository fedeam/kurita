//! The pure decisions of the election, ported from kausa's and adapted: every Lease here is
//! untrusted input, and only `metadata.resourceVersion` and `spec.holderIdentity` may change an
//! answer. Values are invented.

use std::time::Duration;

use super::*;

const ME: &str = "kurita-7d9f8b6c5-x2x4z";
const OTHER: &str = "kurita-7d9f8b6c5-9wzzt";

fn me() -> ObjectName {
    ObjectName::new(ME).expect("a name")
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// An origin for the monotonic times of a test: nothing depends on its value.
fn origin() -> Instant {
    Instant::now()
}

fn read(lease: &Value) -> Option<Observed> {
    observe(&serde_json::to_vec(lease).expect("JSON"), &me())
}

fn lease(version: &str, holder: Option<&str>) -> Value {
    json!({
        "apiVersion": "coordination.k8s.io/v1",
        "kind": "Lease",
        "metadata": {"name": "kurita-leader", "namespace": "kurita", "resourceVersion": version},
        "spec": {"holderIdentity": holder},
    })
}

fn observed(version: &str, holder: Option<&str>) -> Observed {
    read(&lease(version, holder)).expect("a Lease with a resourceVersion is observed")
}

fn take(answer: Standby) -> bool {
    answer == Standby::Take
}

// --- Timings -------------------------------------------------------------------------------------

#[test]
fn the_timings_are_kausas() {
    assert_eq!(LEASE_DURATION, secs(30));
    assert_eq!(RENEW_DEADLINE, secs(20));
    assert_eq!(RETRY_PERIOD, secs(5));
    assert_eq!(CALL_TIMEOUT, secs(5));
    assert_eq!(RELEASE_TIMEOUT, secs(2));
    assert_eq!(WRITE_BOUND, secs(10));
    // Also a compile-time assertion in the module: a write started within a term ends before a
    // standby may take the Lease.
    assert!(RENEW_DEADLINE + WRITE_BOUND <= LEASE_DURATION);
}

#[test]
fn a_term_ends_the_renew_deadline_after_the_renewal_was_sent() {
    let sent = origin();
    assert_eq!(term_end(sent), sent + secs(20));
}

// --- observe -------------------------------------------------------------------------------------

#[test]
fn observe_keeps_the_version_and_who_it_names() {
    assert_eq!(
        observed("41", Some(OTHER)),
        Observed {
            version: "41".into(),
            holder: Holder::Other
        }
    );
    assert_eq!(observed("41", Some(ME)).holder, Holder::Me);
    // A released Lease, and one whose holder is null.
    assert_eq!(observed("42", Some("")).holder, Holder::Free);
    assert_eq!(observed("42", None).holder, Holder::Free);
    // As the chart creates it (`spec: {}`), with a null spec, and with no spec at all.
    for spec in [json!({}), Value::Null] {
        let mut lease = lease("43", None);
        lease["spec"] = spec;
        assert_eq!(read(&lease).expect("observed").holder, Holder::Free);
    }
    let bare = json!({"metadata": {"resourceVersion": "44"}});
    assert_eq!(
        read(&bare),
        Some(Observed {
            version: "44".into(),
            holder: Holder::Free
        })
    );
}

#[test]
fn a_lease_without_a_usable_resource_version_is_not_observed() {
    // No version, an empty one (an empty precondition would make the next patch
    // unconditional), `"0"` (as a hypothesis, no precondition either), and versions that are not
    // strings.
    let mut cases = vec![
        json!({"metadata": {}}),
        json!({"spec": {"holderIdentity": OTHER}}),
    ];
    for version in [
        json!(""),
        json!("0"),
        Value::Null,
        json!(41),
        json!(["41"]),
        json!({"v": "41"}),
    ] {
        let mut lease = lease("x", Some(OTHER));
        lease["metadata"]["resourceVersion"] = version;
        cases.push(lease);
    }
    for case in &cases {
        assert_eq!(read(case), None, "{case}");
    }
}

#[test]
fn what_is_not_a_lease_is_not_observed() {
    let version = r#""metadata":{"resourceVersion":"7"}"#;
    for text in [
        String::new(),
        "null".into(),
        "[]".into(),
        "\"a Lease\"".into(),
        format!("{{{version}"),
        format!("{{{version}}} {{}}"),
        format!("{{{version},\"metadata\":{{\"resourceVersion\":\"8\"}}}}"),
        r#"{"metadata":{"resourceVersion":"7","resourceVersion":"8"}}"#.into(),
        format!("{{{version},\"spec\":{{}},\"spec\":{{}}}}"),
        format!("{{{version},\"spec\":{{\"holderIdentity\":\"a\",\"holderIdentity\":\"b\"}}}}"),
        format!("{{{version},\"spec\":\"held\"}}"),
        format!("{{{version},\"spec\":{{\"holderIdentity\":7}}}}"),
        format!("{{{version},\"spec\":{{\"holderIdentity\":[\"{ME}\"]}}}}"),
        format!("{{\"metadata\":null,{}}}", "\"spec\":{}"),
    ] {
        assert_eq!(observe(text.as_bytes(), &me()), None, "{text}");
    }
    // Bytes that are not UTF-8 inside the holder.
    let mut bytes = br#"{"metadata":{"resourceVersion":"7"},"spec":{"holderIdentity":""#.to_vec();
    bytes.extend_from_slice(&[0xff, 0xfe]);
    bytes.extend_from_slice(br#""}}"#);
    assert_eq!(observe(&bytes, &me()), None);
}

#[test]
fn odd_holders_never_panic_and_are_compared_byte_for_byte() {
    let huge = "h".repeat(1024 * 1024);
    let near = [
        huge.as_str(),
        "\u{fffd}\\xff\\u0000",
        "kurita-7d9f8b6c5-x2x4z ",
        " kurita-7d9f8b6c5-x2x4z",
        "kurita-7d9f8b6c5-x2x4z\u{0}",
        "kurita-7d9f8b6c5-x2x4z\n",
        "KURITA-7D9F8B6C5-X2X4Z",
        "\u{202e}kurita",
        "\u{1b}[2J\r\u{7f}",
        "\u{0}",
    ];
    for holder in near {
        let o = observed("7", Some(holder));
        assert_eq!(o.holder, Holder::Other, "{holder:?}");
        let s = seen(None, &o, origin());
        // None of these is this replica: a standby waits while they hold the Lease.
        assert!(!take(standby(&o, &s, s.since)), "{holder:?}");
    }
    // The same text with JSON escapes is the same holder.
    let escaped = concat!(
        r#"{"metadata":{"resourceVersion":"7"},"#,
        r#""spec":{"holderIdentity":"kurita-7d9f8b6c5-x2x4\u007a"}}"#
    );
    assert_eq!(
        observe(escaped.as_bytes(), &me()).map(|o| o.holder),
        Some(Holder::Me)
    );
}

#[test]
fn hostile_numbers_and_fields_elsewhere_change_nothing() {
    // Numbers no integer or float holds, negative ones, and fields of any type where kurita reads
    // nothing: the version and the holder come through as they are.
    let hostile = format!(
        r#"{{"metadata":{{"resourceVersion":"9","generation":1e400,"uid":-1e400,
           "labels":{{"a":99999999999999999999999999999999999}},"resourceversion":"8"}},
           "spec":{{"holderIdentity":"{OTHER}","leaseDurationSeconds":-99999999999999999999999,
           "leaseTransitions":-1,"renewTime":12,"acquireTime":{{"x":[null,true]}},
           "holderidentity":"{ME}","strategy":1e-400}},
           "status":1e400,"resourceVersion":"8","holderIdentity":"{ME}"}}"#
    );
    assert_eq!(
        observe(hostile.as_bytes(), &me()),
        Some(Observed {
            version: "9".into(),
            holder: Holder::Other
        })
    );
    // A skipped field nested deeper than any parse would recurse is skipped all the same.
    let deep = format!(
        r#"{{"metadata":{{"resourceVersion":"9"}},"x":{}{}}}"#,
        "[".repeat(100_000),
        "]".repeat(100_000)
    );
    assert_eq!(
        observe(deep.as_bytes(), &me()).map(|o| o.version),
        Some("9".into())
    );
}

// --- seen and standby ----------------------------------------------------------------------------

#[test]
fn an_observation_of_another_version_never_frees_a_held_lease() {
    let t0 = origin();
    let old = seen(None, &observed("5", Some(OTHER)), t0);
    let newer = observed("6", Some(OTHER));
    assert!(!take(standby(&newer, &old, t0 + secs(3600))));
}

#[test]
fn a_free_an_empty_or_an_own_lease_is_taken_at_once() {
    let at = origin();
    for (case, holder) in [("free", None), ("empty", Some("")), ("own", Some(ME))] {
        let o = observed("5", holder);
        let s = seen(None, &o, at);
        assert!(take(standby(&o, &s, at)), "{case}");
    }
}

#[test]
fn another_holder_is_taken_only_once_its_version_is_unchanged_for_the_lease_duration() {
    let t0 = origin();
    let o = observed("5", Some(OTHER));
    let s = seen(None, &o, t0);
    assert_eq!(s.version, "5");
    assert_eq!(s.since, t0);
    assert!(!take(standby(&o, &s, t0)));
    let just_before = t0 + secs(30) - Duration::from_millis(1);
    assert!(!take(standby(&o, &s, just_before)));
    assert!(take(standby(&o, &s, t0 + secs(30))));
    assert!(take(standby(&o, &s, t0 + secs(3600))));
}

#[test]
fn the_same_version_keeps_when_it_was_first_seen() {
    let t0 = origin();
    let o = observed("5", Some(OTHER));
    let first = seen(None, &o, t0);
    let again = seen(Some(first), &o, t0 + secs(29));
    assert_eq!(again.since, t0);
    assert!(take(standby(&o, &again, t0 + secs(30))));
}

#[test]
fn a_new_version_resets_the_observation_time() {
    let t0 = origin();
    let first = seen(None, &observed("5", Some(OTHER)), t0);
    // The leader renewed at 29 s: the Lease is alive again, whoever holds it.
    let renewed = observed("6", Some(OTHER));
    let s = seen(Some(first), &renewed, t0 + secs(29));
    assert_eq!(s.version, "6");
    assert_eq!(s.since, t0 + secs(29));
    assert!(!take(standby(&renewed, &s, t0 + secs(30))));
    let just_before = t0 + secs(59) - Duration::from_millis(1);
    assert!(!take(standby(&renewed, &s, just_before)));
    assert!(take(standby(&renewed, &s, t0 + secs(59))));
}

#[test]
fn written_durations_and_times_are_never_read() {
    // Leases that differ only in what kurita writes for other readers: an edited
    // leaseDurationSeconds, or a renewTime far in the past or the future, moves no expiry.
    let variants = [
        json!({}),
        json!({"leaseDurationSeconds": 1}),
        json!({"leaseDurationSeconds": i32::MAX}),
        json!({"leaseDurationSeconds": -30}),
        json!({"leaseDurationSeconds": i64::MIN}),
        json!({"renewTime": "1970-01-01T00:00:00.000000Z", "acquireTime": "1970-01-01T00:00:00Z"}),
        json!({"renewTime": "2999-12-31T23:59:59.999999Z", "acquireTime": "2999-12-31T23:59:59Z"}),
        json!({"renewTime": "not a time", "leaseTransitions": i64::MAX}),
    ];
    let t0 = origin();
    for at in [secs(0), secs(29), secs(30), secs(31)] {
        let answers: Vec<bool> = variants
            .iter()
            .map(|spec| {
                let mut spec = spec.clone();
                spec["holderIdentity"] = json!(OTHER);
                let mut lease = lease("9", None);
                lease["spec"] = spec;
                let o = read(&lease).expect("observed");
                assert_eq!(o.version, "9");
                assert_eq!(o.holder, Holder::Other);
                let s = seen(None, &o, t0);
                take(standby(&o, &s, t0 + at))
            })
            .collect();
        assert!(
            answers.iter().all(|&a| a == (at >= secs(30))),
            "at {at:?}: {answers:?}"
        );
    }
}

// --- after_conflict ------------------------------------------------------------------------------

#[test]
fn after_a_conflict_a_lease_still_naming_this_pod_is_renewed_with_its_new_version() {
    assert_eq!(
        after_conflict(&observed("12", Some(ME))),
        AfterConflict::RenewWith("12".into())
    );
    for (case, holder) in [("other", Some(OTHER)), ("empty", Some("")), ("free", None)] {
        assert_eq!(
            after_conflict(&observed("12", holder)),
            AfterConflict::HeldByAnother,
            "{case}"
        );
    }
}

// --- Bodies --------------------------------------------------------------------------------------

/// A time with nanoseconds: the bodies carry it as a MicroTime, cut to microseconds.
fn now() -> Stamp {
    Stamp::new("2026-10-29T12:34:56.123456789Z".parse().expect("a time")).expect("a stamp")
}

const MICRO: &str = "2026-10-29T12:34:56.123456Z";

fn text(body: &Value) -> String {
    serde_json::to_string(body).expect("JSON")
}

fn assert_not_create_shaped(body: &Value) {
    let metadata = body["metadata"].as_object().expect("metadata");
    assert_eq!(
        metadata.keys().collect::<Vec<_>>(),
        ["resourceVersion"],
        "only the precondition"
    );
    assert_eq!(
        body.as_object()
            .map(|o| o.keys().map(String::as_str).collect::<Vec<_>>()),
        Some(vec!["metadata", "spec"]),
        "metadata and spec only"
    );
}

#[test]
fn a_stamp_is_a_micro_time_with_six_digits() {
    assert_eq!(now().as_str(), MICRO);
    let whole: Timestamp = "2026-10-29T12:34:56Z".parse().expect("a time");
    assert_eq!(
        Stamp::new(whole).expect("a stamp").as_str(),
        "2026-10-29T12:34:56.000000Z"
    );
    assert_eq!(
        Stamp::new(Timestamp::UNIX_EPOCH).expect("a stamp").as_str(),
        "1970-01-01T00:00:00.000000Z"
    );
}

#[test]
fn the_acquire_body_is_exact() {
    let body = acquire_body("41", &me(), &now());
    assert_eq!(
        text(&body),
        format!(
            "{{\"metadata\":{{\"resourceVersion\":\"41\"}},\"spec\":{{\"acquireTime\":\"{MICRO}\",\
             \"holderIdentity\":\"{ME}\",\"leaseDurationSeconds\":30,\"renewTime\":\"{MICRO}\"}}}}"
        )
    );
    assert_not_create_shaped(&body);
}

#[test]
fn the_renew_body_is_exact() {
    let body = renew_body("42", &me(), &now());
    assert_eq!(
        text(&body),
        format!(
            "{{\"metadata\":{{\"resourceVersion\":\"42\"}},\"spec\":{{\"holderIdentity\":\"{ME}\",\
             \"renewTime\":\"{MICRO}\"}}}}"
        )
    );
    assert_not_create_shaped(&body);
}

#[test]
fn the_release_body_is_exact() {
    let body = release_body("43", &now());
    assert_eq!(
        text(&body),
        format!(
            "{{\"metadata\":{{\"resourceVersion\":\"43\"}},\"spec\":{{\"holderIdentity\":\"\",\
             \"leaseDurationSeconds\":1,\"renewTime\":\"{MICRO}\"}}}}"
        )
    );
    assert_not_create_shaped(&body);
}

#[test]
fn bodies_carry_odd_versions_as_json_strings() {
    // The version is echoed as read; it can never break the body's structure.
    let version = "1\"},\"metadata\":{\"name\":\"x\u{0}\n";
    for body in [
        acquire_body(version, &me(), &now()),
        renew_body(version, &me(), &now()),
        release_body(version, &now()),
    ] {
        assert_eq!(body["metadata"]["resourceVersion"], json!(version));
        assert_not_create_shaped(&body);
        let back: Value = serde_json::from_str(&text(&body)).expect("JSON");
        assert_eq!(back, body);
    }
}
