//! The binary's `kurita run` as a process: a kubeconfig that points at a fake API server on a
//! loopback port (plain HTTP, threads of the standard library), `POD_NAME`, and a SIGTERM. The
//! Lease is free, the Remediations list is empty and kausa's Incident resource is not installed:
//! the process takes the Lease, lists, and on the signal releases the Lease and exits `0` within
//! its bound. A usage error exits `2`, an address already in use exits `1` at `bind`, and a
//! kubeconfig that skips the server's verification exits `1` at `configuration`, each without a
//! request.
//!
//! No cluster and no network but loopback. The environment that would point the client elsewhere
//! (`KUBERNETES_SERVICE_HOST`, the proxies) is removed from the child's.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const LEASE: &str = "/apis/coordination.k8s.io/v1/namespaces/kurita/leases/kurita-leader";
const REMEDIATIONS: &str = "/apis/kurita.fedeam.com/v1alpha1/remediations";

/// The longest a stop may take: the write bound and the release's (`kurita::run::SHUTDOWN_BOUND`),
/// with a margin for a loaded machine.
const STOP_LIMIT: Duration = Duration::from_secs(12 + 5);

/// The environment that could send the client anywhere but the kubeconfig's server.
const REMOVED: [&str; 10] = [
    "KUBERNETES_SERVICE_HOST",
    "KUBERNETES_SERVICE_PORT",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

/// One request: its line (method, path and query) and its body, parsed when it had one.
#[derive(Clone, Debug)]
struct Seen {
    line: String,
    body: Option<Value>,
}

#[derive(Default)]
struct State {
    holder: Option<String>,
    version: u64,
    seen: Vec<Seen>,
}

/// The fake API server: one thread accepting, one per connection, each answering one request
/// with `connection: close`.
fn serve() -> (String, Arc<Mutex<State>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(State {
        version: 1,
        ..State::default()
    }));
    let shared = Arc::clone(&state);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let state = Arc::clone(&shared);
            thread::spawn(move || answer(stream, &state));
        }
    });
    (format!("http://{address}"), state)
}

fn answer(stream: TcpStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut bytes = vec![0; length];
    if reader.read_exact(&mut bytes).is_err() {
        return;
    }
    let body = serde_json::from_slice::<Value>(&bytes).ok();
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let path = target.split('?').next().unwrap_or_default();
    let (status, reply) = {
        let mut state = state.lock().unwrap();
        state.seen.push(Seen {
            line: format!("{method} {target}"),
            body: body.clone(),
        });
        route(&mut state, &method, path, body.as_ref())
    };
    let text = reply.map(|r| r.to_string()).unwrap_or_default();
    let response = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{text}",
        text.len()
    );
    let mut stream = reader.into_inner();
    let _ = stream.write_all(response.as_bytes());
}

fn lease(state: &State) -> Value {
    json!({
        "apiVersion": "coordination.k8s.io/v1",
        "kind": "Lease",
        "metadata": {
            "name": "kurita-leader",
            "namespace": "kurita",
            "resourceVersion": state.version.to_string(),
            "uid": "5f0c2f3e-0000-4000-8000-000000000001",
        },
        "spec": {"holderIdentity": state.holder, "leaseDurationSeconds": 30},
    })
}

fn route(
    state: &mut State,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> (u16, Option<Value>) {
    match (method, path) {
        ("GET", LEASE) => (200, Some(lease(state))),
        ("PATCH", LEASE) => {
            let Some(body) = body else {
                return (400, None);
            };
            if body["metadata"]["resourceVersion"] != json!(state.version.to_string()) {
                return (409, None);
            }
            state.holder = body["spec"]["holderIdentity"].as_str().map(str::to_owned);
            state.version += 1;
            (200, Some(lease(state)))
        }
        ("GET", REMEDIATIONS) => (
            200,
            Some(json!({
                "apiVersion": "kurita.fedeam.com/v1alpha1",
                "kind": "RemediationList",
                "metadata": {"resourceVersion": "4242", "continue": ""},
                "items": [],
            })),
        ),
        _ => (404, None),
    }
}

/// A kubeconfig for `server`, with no credentials, in a directory of this test's own.
fn kubeconfig(server: &str, name: &str) -> PathBuf {
    kubeconfig_with(server, name, "")
}

/// [`kubeconfig`] with `more` lines in the cluster's entry.
fn kubeconfig_with(server: &str, name: &str, more: &str) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("run-{name}"));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("kubeconfig");
    let text = format!(
        "apiVersion: v1\nkind: Config\nclusters:\n- name: fake\n  cluster:\n    server: {server}\n\
         {more}contexts:\n- name: fake\n  context:\n    cluster: fake\n    user: fake\n\
         current-context: fake\nusers:\n- name: fake\n  user: {{}}\n"
    );
    std::fs::write(&path, text).unwrap();
    path
}

/// `kurita` with `args`, the kubeconfig at `config`, `POD_NAME` and nothing else that points
/// the client elsewhere.
fn kurita(args: &[&str], config: &PathBuf) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kurita"));
    command
        .args(args)
        .env("KUBECONFIG", config)
        .env("POD_NAME", "kurita-0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in REMOVED {
        command.env_remove(name);
    }
    command
}

/// Waits until `done` holds, up to `limit`.
fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    done()
}

/// Waits for `child` to exit, up to `limit`; kills it past that.
fn exit_within(mut child: Child, limit: Duration) -> (Output, Duration) {
    let start = Instant::now();
    let exited = wait_for(limit, || child.try_wait().unwrap().is_some());
    if !exited {
        let _ = child.kill();
    }
    let took = start.elapsed();
    (child.wait_with_output().unwrap(), took)
}

fn messages(stdout: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stdout)
        .lines()
        .map(|line| {
            let value: Value = serde_json::from_str(line).expect("one JSON object per line");
            value["msg"].as_str().unwrap().to_owned()
        })
        .collect()
}

#[test]
fn sigterm_releases_the_lease_and_exits_zero() {
    let (server, state) = serve();
    let config = kubeconfig(&server, "sigterm");
    let child = kurita(
        &[
            "run",
            "--leader-lease",
            "kurita/kurita-leader",
            "--metrics-address",
            "127.0.0.1:0",
        ],
        &config,
    )
    .spawn()
    .unwrap();
    let listed = wait_for(Duration::from_secs(20), || {
        let state = state.lock().unwrap();
        state.holder.as_deref() == Some("kurita-0")
            && state
                .seen
                .iter()
                .any(|s| s.line.starts_with("GET /apis/kausa"))
    });
    assert!(listed, "the Lease taken and the Incidents asked for");
    // The shell's builtin `kill`: the CI image has no `kill` binary (no procps), and the crate
    // forbids the unsafe code a direct `kill(2)` would need.
    let signal = Command::new("sh")
        .args(["-c", "kill -TERM \"$1\"", "sh", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(signal.success());
    let (output, took) = exit_within(child, STOP_LIMIT);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(took < STOP_LIMIT);
    let state = state.lock().unwrap();
    let release = state.seen.last().unwrap();
    assert!(release.line.starts_with(&format!("PATCH {LEASE}?")));
    assert_eq!(release.body.as_ref().unwrap()["spec"]["holderIdentity"], "");
    assert_eq!(state.holder.as_deref(), Some(""));
    let messages = messages(&output.stdout);
    assert_eq!(messages.first().map(String::as_str), Some("leading"));
    assert!(
        messages
            .iter()
            .any(|m| m == "stopping: no Incident is taken and no write starts")
    );
    assert_eq!(messages.last().map(String::as_str), Some("lease released"));
    assert!(output.stderr.is_empty());
}

#[test]
fn a_usage_error_exits_two_without_a_request() {
    let (server, state) = serve();
    let config = kubeconfig(&server, "usage");
    let output = kurita(&["run", "--leader-lease", "no-slash"], &config)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("error: "));
    assert!(state.lock().unwrap().seen.is_empty());
}

#[test]
fn an_address_in_use_cannot_start_and_sends_no_request() {
    let (server, state) = serve();
    let config = kubeconfig(&server, "bind");
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();
    let output = kurita(
        &[
            "run",
            "--leader-lease",
            "kurita/kurita-leader",
            "--metrics-address",
            &address,
        ],
        &config,
    )
    .output()
    .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let lines: Vec<Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
        .collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["level"], "error");
    assert_eq!(lines[0]["msg"], "kurita cannot start");
    assert_eq!(lines[0]["step"], "bind");
    assert!(output.stderr.is_empty());
    assert!(state.lock().unwrap().seen.is_empty());
    drop(taken);
}

#[test]
fn a_kubeconfig_that_skips_tls_verification_cannot_start() {
    let (server, state) = serve();
    let config = kubeconfig_with(&server, "insecure", "    insecure-skip-tls-verify: true\n");
    let child = kurita(&["run", "--leader-lease", "kurita/kurita-leader"], &config)
        .spawn()
        .unwrap();
    let (output, _) = exit_within(child, STOP_LIMIT);
    assert_eq!(output.status.code(), Some(1));
    let lines: Vec<Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
        .collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["level"], "error");
    assert_eq!(lines[0]["msg"], "kurita cannot start");
    assert_eq!(lines[0]["step"], "configuration");
    assert!(output.stderr.is_empty());
    assert!(state.lock().unwrap().seen.is_empty());
}
