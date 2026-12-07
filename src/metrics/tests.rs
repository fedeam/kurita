//! The exposition against its golden file, every series at 0, escaping and order; `respond` for
//! every path and method; and `answer` over loopback.
//!
//! The limit on writing the answer has no test: it would need a client that stops reading while
//! the answer is still being written, and on loopback the whole answer (about 4 KiB) is taken by
//! the kernel's buffers at once, even with a send buffer of 1 byte asked for on the listening
//! socket and a receive buffer of 1 byte on the client's, as tried on macOS. Growing the answer
//! for a test is not done, so the limit rests on reading [`answer`].

use std::io::{Read, Write};
use std::net::Shutdown;
use std::time::Instant;

use serde_json::json;

use super::*;

/// Every counter series, one per closed value.
fn every_counter() -> Vec<Counter> {
    let mut all = Vec::new();
    all.extend(
        IGNORED_REASONS
            .iter()
            .map(|r| Counter::IncidentsIgnored(Ignored::named(r).expect("listed"))),
    );
    all.extend(Skipped::ALL.iter().map(|v| Counter::IncidentsSkipped(*v)));
    all.extend(Action::ALL.map(Counter::Decisions));
    all.extend(
        CreateOutcome::ALL
            .iter()
            .map(|v| Counter::RemediationCreates(*v)),
    );
    all.extend(
        Deleted::ALL
            .iter()
            .map(|v| Counter::RemediationsDeleted(*v)),
    );
    all.extend(EventOutcome::ALL.iter().map(|v| Counter::EventsCreated(*v)));
    all.extend(Role::ALL.iter().map(|v| Counter::LeadershipChanges(*v)));
    all.extend(LeaseCall::ALL.iter().map(|v| Counter::LeaseErrors(*v)));
    all.extend([
        Counter::WatchRelists,
        Counter::WatchRestarts,
        Counter::IncidentFieldsSkipped,
    ]);
    all
}

/// The series lines of a rendering: not the comments.
fn series_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| !l.starts_with('#')).collect()
}

/// The exposition the golden file holds: a few series counted and set.
fn sample() -> Metrics {
    let m = Metrics::default();
    m.inc(Counter::of_skip(Skip::TooOld));
    m.add(Counter::IncidentsIgnored(Ignored::AT_CAP), 3);
    m.inc(Counter::of_skip(Skip::Claimed));
    m.add(Counter::Decisions(Action::Inspect), 4);
    m.inc(Counter::Decisions(Action::NeedsHuman));
    m.add(Counter::RemediationCreates(CreateOutcome::Created), 5);
    m.inc(Counter::RemediationCreates(CreateOutcome::Unknown));
    m.add(Counter::RemediationsDeleted(Deleted::RetentionOrCap), 2);
    m.add(Counter::EventsCreated(EventOutcome::Created), 5);
    m.inc(Counter::LeadershipChanges(Role::Leader));
    m.inc(Counter::LeaseErrors(LeaseCall::Patch));
    m.inc(Counter::WatchRestarts);
    m.add(Counter::IncidentFieldsSkipped, 2);
    m.set_leading(true);
    m.set_flag(Flag::IncidentSourceReady, true);
    m.set_flag(Flag::LedgerReady, true);
    m.set_gauge(Gauge::RemediationsListed, 42);
    m.set_gauge(Gauge::RemediationsFuture, 1);
    m
}

/// The golden file is `sample()` rendered. After an intended change to the registry, regenerate
/// it with
/// `KURITA_UPDATE_GOLDEN=1 cargo test --locked --lib the_exposition_matches_its_golden_file`
/// and read its diff before committing it.
#[test]
fn the_exposition_matches_its_golden_file() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/metrics.prom");
    if std::env::var_os("KURITA_UPDATE_GOLDEN").is_some() {
        std::fs::write(path, sample().render()).expect("the golden file written");
    }
    let golden = std::fs::read_to_string(path).expect("the golden file");
    assert_eq!(sample().render(), golden);
}

#[test]
fn every_series_renders_at_zero_from_the_start() {
    let text = Metrics::default().render();
    let expected: usize = FAMILIES
        .iter()
        .map(|f| f.label.map_or(1, |l| l.values.len()))
        .sum();
    let series = series_lines(&text);
    assert_eq!(series.len(), expected, "{text}");
    for line in &series {
        assert!(line.ends_with(" 0"), "{line}");
    }
    assert_eq!(text.lines().count(), expected + 2 * FAMILIES.len());
    assert!(
        series.contains(&"kurita_leader 0"),
        "kurita starts as a standby"
    );
}

#[test]
fn the_order_is_the_table_s_and_stable() {
    let m = sample();
    assert_eq!(m.render(), m.render());
    let text = m.render();
    let types: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("# TYPE "))
        .map(|l| l.split(' ').next().unwrap_or_default())
        .collect();
    let names: Vec<&str> = FAMILIES.iter().map(|f| f.name).collect();
    assert_eq!(types, names);
    // Counters first, then gauges; within a family, the list's order, not the alphabet's.
    let kinds: Vec<Kind> = FAMILIES.iter().map(|f| f.kind).collect();
    let first_gauge = kinds
        .iter()
        .position(|k| *k == Kind::Gauge)
        .expect("a gauge");
    assert!(kinds[first_gauge..].iter().all(|k| *k == Kind::Gauge));
    let text = Metrics::default().render();
    let ignored: Vec<&str> = series_lines(&text)
        .into_iter()
        .filter(|l| l.starts_with("kurita_incidents_ignored_total{"))
        .collect();
    assert_eq!(
        ignored,
        [
            "kurita_incidents_ignored_total{reason=\"too-old\"} 0",
            "kurita_incidents_ignored_total{reason=\"at-cap\"} 0",
            "kurita_incidents_ignored_total{reason=\"version\"} 0",
            "kurita_incidents_ignored_total{reason=\"metadata\"} 0",
            "kurita_incidents_ignored_total{reason=\"schema\"} 0",
            "kurita_incidents_ignored_total{reason=\"vocabulary\"} 0",
            "kurita_incidents_ignored_total{reason=\"name\"} 0",
            "kurita_incidents_ignored_total{reason=\"rule\"} 0",
            "kurita_incidents_ignored_total{reason=\"too-large\"} 0",
        ]
    );
}

#[test]
fn each_counter_counts_its_own_series_only() {
    let all = every_counter();
    let expected: usize = FAMILIES
        .iter()
        .filter(|f| f.kind == Kind::Counter)
        .map(|f| f.label.map_or(1, |l| l.values.len()))
        .sum();
    assert_eq!(all.len(), expected, "one counter per series");
    for counter in all {
        let m = Metrics::default();
        m.inc(counter);
        let text = m.render();
        let counted: Vec<&str> = series_lines(&text)
            .into_iter()
            .filter(|l| !l.ends_with(" 0"))
            .collect();
        let (name, value) = counter.series();
        let line = match value {
            Some(id) => {
                let label = FAMILIES
                    .iter()
                    .find(|f| f.name == name)
                    .and_then(|f| f.label)
                    .expect("a labelled family");
                format!("{name}{{{}=\"{id}\"}} 1", label.name)
            }
            None => format!("{name} 1"),
        };
        assert_eq!(counted, [line.as_str()], "{counter:?}");
    }
}

#[test]
fn counters_saturate() {
    let m = Metrics::default();
    m.add(Counter::WatchRelists, u64::MAX);
    m.inc(Counter::WatchRelists);
    let text = m.render();
    assert!(
        series_lines(&text).contains(&format!("kurita_watch_relists_total {}", u64::MAX).as_str()),
        "{text}"
    );
}

#[test]
fn gauges_are_set_not_added() {
    let m = Metrics::default();
    m.set_gauge(Gauge::RemediationsListed, 600);
    m.set_gauge(Gauge::RemediationsListed, 499);
    m.set_gauge(Gauge::RemediationsFuture, 2);
    m.set_flag(Flag::LedgerReady, true);
    m.set_flag(Flag::IncidentSourceReady, true);
    m.set_flag(Flag::IncidentSourceReady, false);
    m.set_leading(true);
    let text = m.render();
    let lines = series_lines(&text);
    for line in [
        "kurita_remediations_listed 499",
        "kurita_remediations_future 2",
        "kurita_ledger_ready 1",
        "kurita_incident_source_ready 0",
        "kurita_leader 1",
    ] {
        assert!(lines.contains(&line), "{line} in {text}");
    }
    m.set_leading(false);
    assert!(series_lines(&m.render()).contains(&"kurita_leader 0"));
}

#[test]
fn the_label_lists_are_the_api_s() {
    assert_eq!(ACTION_IDS, Action::ALL.map(Action::id));
    assert_eq!(Ignored::TOO_OLD.id(), "too-old");
    assert_eq!(Ignored::AT_CAP.id(), "at-cap");
    assert_eq!(Ignored::TOO_LARGE.id(), "too-large");
    // The parse's reasons are its labels, in its order, after the ledger's two; then the
    // source's. Every value of the list is one of these constants.
    let parse: Vec<Ignored> = Reason::ALL.map(Ignored::of_parse).to_vec();
    assert_eq!(
        parse.iter().map(|r| r.id()).collect::<Vec<_>>(),
        Reason::ALL.map(Reason::label)
    );
    let mut every = vec![Ignored::TOO_OLD, Ignored::AT_CAP];
    every.extend(parse);
    every.push(Ignored::TOO_LARGE);
    assert_eq!(
        every.iter().map(|r| r.id()).collect::<Vec<_>>(),
        IGNORED_REASONS
    );
    for reason in every {
        assert_eq!(Ignored::named(reason.id()), Some(reason));
    }
    assert_eq!(Ignored::named("deleted"), None);
    assert_eq!(Ignored::named("too-old\n"), None);
    let ids = |all: Vec<&'static str>| all;
    assert_eq!(
        ids(Skipped::ALL.iter().map(|v| v.id()).collect()),
        Skipped::VALUES
    );
    assert_eq!(
        ids(CreateOutcome::ALL.iter().map(|v| v.id()).collect()),
        CreateOutcome::VALUES
    );
    assert_eq!(
        ids(Deleted::ALL.iter().map(|v| v.id()).collect()),
        Deleted::VALUES
    );
    assert_eq!(
        ids(EventOutcome::ALL.iter().map(|v| v.id()).collect()),
        EventOutcome::VALUES
    );
    assert_eq!(
        ids(Role::ALL.iter().map(|v| v.id()).collect()),
        Role::VALUES
    );
    assert_eq!(
        ids(LeaseCall::ALL.iter().map(|v| v.id()).collect()),
        LeaseCall::VALUES
    );
    assert_eq!(Skipped::VALUES, ["claimed", "claimed-full"]);
    assert_eq!(CreateOutcome::VALUES, ["created", "exists", "unknown"]);
    assert_eq!(EventOutcome::VALUES, ["created", "exists", "failed"]);
    assert_eq!(Role::VALUES, ["leader", "standby"]);
    assert_eq!(LeaseCall::VALUES, ["get", "patch"]);
}

#[test]
fn the_ledger_s_answers_map_to_their_series() {
    assert_eq!(
        Counter::of_skip(Skip::TooOld),
        Counter::IncidentsIgnored(Ignored::TOO_OLD)
    );
    assert_eq!(
        Counter::of_skip(Skip::AtCap),
        Counter::IncidentsIgnored(Ignored::AT_CAP)
    );
    assert_eq!(
        Counter::of_skip(Skip::Claimed),
        Counter::IncidentsSkipped(Skipped::Claimed)
    );
    assert_eq!(
        Counter::of_skip(Skip::ClaimedFull),
        Counter::IncidentsSkipped(Skipped::ClaimedFull)
    );
    let object = json!({});
    assert_eq!(
        CreateOutcome::of(&CreateResult::Created(&object)),
        CreateOutcome::Created
    );
    assert_eq!(
        CreateOutcome::of(&CreateResult::AlreadyExists),
        CreateOutcome::Exists
    );
    assert_eq!(
        CreateOutcome::of(&CreateResult::Unknown),
        CreateOutcome::Unknown
    );
}

#[test]
fn label_values_are_escaped_and_the_closed_ones_need_none() {
    assert_eq!(
        escape("a\\b\"c\nd} 1\nforged 9"),
        "a\\\\b\\\"c\\nd} 1\\nforged 9"
    );
    assert_eq!(escape_help("a\\b\nc"), "a\\\\b\\nc");
    let clean = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    for family in FAMILIES {
        assert!(family.name.starts_with("kurita_"), "{}", family.name);
        assert!(
            family
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_'),
            "{}",
            family.name
        );
        assert_eq!(
            family.kind == Kind::Counter,
            family.name.ends_with("_total")
        );
        assert!(!family.help.contains(['\\', '\n']), "{}", family.help);
        assert!(family.help.ends_with('.'), "{}", family.help);
        if let Some(label) = family.label {
            assert!(clean(label.name), "{}", label.name);
            assert!(!label.values.is_empty());
            for (i, value) in label.values.iter().enumerate() {
                assert!(clean(value), "{value}");
                assert_eq!(escape(value), *value);
                assert!(!label.values[..i].contains(value), "{value} twice");
            }
        }
    }
    let mut names: Vec<&str> = FAMILIES.iter().map(|f| f.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), FAMILIES.len());
}

#[test]
fn health_and_readiness() {
    let m = Metrics::default();
    let status = |line: &str, m: &Metrics| {
        let (status, content_type, body) = respond(line, m);
        (status, content_type, body)
    };
    assert_eq!(
        status("GET /healthz HTTP/1.1", &m),
        ("200 OK", "text/plain", "ok\n".into())
    );
    assert_eq!(
        status("GET /readyz HTTP/1.1", &m),
        ("503 Service Unavailable", "text/plain", "starting\n".into())
    );
    // Leading but not ready is still starting.
    m.set_leading(true);
    assert_eq!(status("GET /readyz HTTP/1.1", &m).2, "starting\n");
    m.set_ready();
    assert_eq!(
        status("GET /readyz HTTP/1.1", &m),
        ("200 OK", "text/plain", "ready\n".into())
    );
    m.set_leading(false);
    assert_eq!(
        status("GET /readyz HTTP/1.1", &m),
        ("200 OK", "text/plain", "standby\n".into())
    );
    let (code, content_type, body) = status("GET /metrics HTTP/1.1", &m);
    assert_eq!(
        (code, content_type),
        ("200 OK", "text/plain; version=0.0.4")
    );
    assert_eq!(body, m.render());
    // A query is dropped; nothing past the path is read.
    assert_eq!(status("GET /healthz?x=1 HTTP/1.1", &m).2, "ok\n");
    assert_eq!(status("GET /healthz", &m).2, "ok\n");
    assert_eq!(status("GET /healthz HTTP/1.1 anything else", &m).2, "ok\n");
    for path in [
        "/",
        "/secrets",
        "/metrics/",
        "/healthz/x",
        "/readyz2",
        "metrics",
        "",
    ] {
        assert_eq!(
            status(&format!("GET {path} HTTP/1.1"), &m),
            ("404 Not Found", "text/plain", "not found\n".into()),
            "{path}"
        );
    }
    for method in ["POST", "PUT", "DELETE", "HEAD", "OPTIONS", "get", "G", ""] {
        for path in ["/metrics", "/healthz", "/readyz", "/x"] {
            assert_eq!(
                status(&format!("{method} {path} HTTP/1.1"), &m),
                (
                    "405 Method Not Allowed",
                    "text/plain",
                    "method not allowed\n".into()
                ),
                "{method} {path}"
            );
        }
    }
}

/// Answers the one connection of `client`, which runs in a thread, and returns what the client
/// read until kurita closed the connection. The connection is marked as having its line exactly
/// when it was answered.
fn answered(client: impl FnOnce(&mut std::net::TcpStream) + Send + 'static) -> String {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let address = listener.local_addr().expect("an address");
        let thread = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(address).expect("a connection");
            // Each write leaves at once, as its own piece.
            stream.set_nodelay(true).expect("no delay");
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("a read timeout");
            client(&mut stream);
            let mut answer = Vec::new();
            let _ = stream.read_to_end(&mut answer);
            String::from_utf8(answer).expect("UTF-8")
        });
        let (stream, _) = listener.accept().await.expect("a connection");
        let has_line = Cell::new(false);
        answer(stream, &Metrics::default(), &has_line).await;
        let text = thread.join().expect("the client");
        assert_eq!(has_line.get(), !text.is_empty(), "{text}");
        text
    })
}

/// Writes each piece on its own, with a pause long enough for kurita to read it first.
fn pieces(stream: &mut std::net::TcpStream, pieces: &[&str]) {
    for piece in pieces {
        stream.write_all(piece.as_bytes()).expect("a piece");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_whole_answer_closes_the_connection() {
    let answer = answered(|stream| pieces(stream, &["GET /metrics HTTP/1.1\r\n\r\n"]));
    let body = Metrics::default().render();
    assert_eq!(
        answer,
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/plain; version=0.0.4\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{body}",
            body.len()
        )
    );
}

#[test]
fn a_request_whose_first_byte_arrives_alone_is_answered_whole() {
    let answer = answered(|stream| pieces(stream, &["G", "ET /metrics HTTP/1.1\r\n\r\n"]));
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert!(answer.contains("\nkurita_leader 0\n"), "{answer}");
}

#[test]
fn a_request_line_in_pieces_is_answered_once_it_ends() {
    let answer = answered(|stream| pieces(stream, &["GET /hea", "lthz HTT", "P/1.1\r", "\n"]));
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert!(answer.ends_with("\r\n\r\nok\n"), "{answer}");
    // The method still decides: one that only begins like `GET` is not `GET`.
    let answer = answered(|stream| pieces(stream, &["G", " /metrics HTTP/1.1\r\n\r\n"]));
    assert!(
        answer.starts_with("HTTP/1.1 405 Method Not Allowed\r\n"),
        "{answer}"
    );
    let answer = answered(|stream| pieces(stream, &["GET /readyz HTTP/1.1\r\n"]));
    assert!(
        answer.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
        "{answer}"
    );
    assert!(answer.ends_with("\r\n\r\nstarting\n"), "{answer}");
}

#[test]
fn a_request_line_without_its_end_is_answered_when_the_client_stops_sending() {
    let answer = answered(|stream| {
        pieces(stream, &["GET /hea", "lthz"]);
        stream.shutdown(Shutdown::Write).expect("a shutdown");
    });
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
}

#[test]
fn a_request_line_longer_than_the_buffer_is_answered_by_what_fits() {
    let started = Instant::now();
    let answer = answered(|stream| {
        // The line fills the buffer exactly and never ends: what fits is answered at once.
        let line = format!("GET /{}", "a".repeat(MAX_REQUEST_LINE - "GET /".len()));
        stream.write_all(line.as_bytes()).expect("the line");
    });
    assert!(answer.starts_with("HTTP/1.1 404 Not Found\r\n"), "{answer}");
    assert!(started.elapsed() < IO_TIMEOUT, "it waited for more");
}

#[test]
fn the_endpoint_s_bounds_are_0008_s() {
    // ADR 0008 point 12: the request line within 1,024 bytes and 2 seconds, the answer within 2.
    assert_eq!(MAX_REQUEST_LINE, 1024);
    assert_eq!(IO_TIMEOUT, Duration::from_secs(2));
}

#[test]
fn a_client_that_never_ends_its_request_line_gets_no_answer() {
    let started = Instant::now();
    let answer = answered(|stream| pieces(stream, &["GET /metrics"]));
    assert_eq!(answer, "", "an answer to half a line");
    let waited = started.elapsed();
    assert!(waited >= IO_TIMEOUT, "closed after {waited:?}");
    assert!(waited < IO_TIMEOUT * 3, "closed after {waited:?}");
}

#[test]
fn a_request_line_that_trickles_in_is_closed_at_the_limit_of_the_whole_line() {
    // One byte every 200 ms, never a line end, for up to four limits: a limit on each read
    // would never fire, so the line's one limit must close the connection.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let (waited, answer) = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let address = listener.local_addr().expect("an address");
        let thread = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(address).expect("a connection");
            stream.set_nodelay(true).expect("no delay");
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("a read timeout");
            let started = Instant::now();
            while started.elapsed() < IO_TIMEOUT * 4 {
                if stream.write_all(b"a").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            let mut answer = Vec::new();
            let _ = stream.read_to_end(&mut answer);
            answer
        });
        let (stream, _) = listener.accept().await.expect("a connection");
        let started = Instant::now();
        let has_line = Cell::new(false);
        answer(stream, &Metrics::default(), &has_line).await;
        let waited = started.elapsed();
        assert!(!has_line.get(), "half a line taken for a line");
        (waited, thread.join().expect("the client"))
    });
    assert!(answer.is_empty(), "an answer to half a line");
    assert!(waited >= IO_TIMEOUT, "closed after {waited:?}");
    assert!(waited < IO_TIMEOUT * 2, "closed after {waited:?}");
}
