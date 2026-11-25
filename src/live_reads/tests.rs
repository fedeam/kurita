//! Request-level tests of the live reads against a fake API server: a function behind the
//! Kubernetes client, no network, no cluster. Every value is fake.
//!
//! - The plan: the exact requests of each detection, and that every request any test sends to
//!   the fake is a permitted one (`assert_permitted`, run when a test reads the requests and
//!   when the fake is dropped).
//! - The oracle: on thousands of generated clusters and incidents, with GitOps markers, owner
//!   chains, malformed objects and whole resources that deny, fail or never answer, the decision
//!   on the planned reads equals the decision on every read the core could use, and the walk's
//!   `managed_by` equals the one the page's rules give, computed from the cluster directly.
//! - Pagination, the byte caps, the timeouts and the deadline, and each failure.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body::{Frame, SizeHint};
use kube::Client;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::api::{Api, Got, ListFailed, Resource};
use super::*;
use crate::decision::{
    BudgetUse, DeploymentAtDetection, Guards, IncidentObject, Missing, Namespace,
    PER_CLUSTER_PER_HOUR, PER_FINGERPRINT_PER_6H, PER_NAMESPACE_PER_HOUR, Regarding, Revision,
    Sample, SampleController, decide,
};
use crate::decision::{Outcome, TemplateDiff};

const NS: &str = "shop";

// The objects' UIDs.
const POD: u8 = 1;
const RS_NEW: u8 = 2;
const RS_OLD: u8 = 3;
const DEPLOY: u8 = 4;
const JOB: u8 = 5;
const CLAIM: u8 = 6;
const HPA: u8 = 7;
const RS_OLDER: u8 = 8;
const OTHER: u8 = 9;
const CRON: u8 = 10;
const RS_FOREIGN: u8 = 11;
const FOREIGN_DEPLOY: u8 = 12;
const SIBLING: u8 = 13;

fn uid(n: u8) -> Uid {
    Uid::from_bytes([n; 16])
}

fn name(text: &str) -> ObjectName {
    ObjectName::new(text).unwrap()
}

// ---------------------------------------------------------------------------------------------
// The fake API server.

/// A response body: chunks, one that never ends, one that claims a size, or one that must never
/// be read.
enum FakeBody {
    Chunks(VecDeque<Bytes>),
    Stall,
    Claims(u64),
    Poison,
}

impl http_body::Body for FakeBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            FakeBody::Chunks(chunks) => Poll::Ready(chunks.pop_front().map(|c| Ok(Frame::data(c)))),
            FakeBody::Stall => Poll::Pending,
            FakeBody::Claims(_) => panic!("a body larger than the cap was read"),
            FakeBody::Poison => panic!("the body of a response that is not 200 was read"),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            FakeBody::Claims(size) => SizeHint::with_exact(*size),
            _ => SizeHint::default(),
        }
    }
}

enum Reply {
    Body(u16, FakeBody),
    Never,
    After(Duration, Box<Reply>),
}

fn json_reply(value: &Value) -> Reply {
    bytes_reply(200, serde_json::to_vec(value).unwrap())
}

fn bytes_reply(status: u16, body: Vec<u8>) -> Reply {
    Reply::Body(
        status,
        FakeBody::Chunks(VecDeque::from([Bytes::from(body)])),
    )
}

/// A status whose body is never read: reading it panics.
fn status(code: u16) -> Reply {
    Reply::Body(code, FakeBody::Poison)
}

async fn respond(mut reply: Reply) -> http::Response<FakeBody> {
    loop {
        match reply {
            Reply::Body(code, body) => {
                return http::Response::builder().status(code).body(body).unwrap();
            }
            Reply::Never => std::future::pending::<()>().await,
            Reply::After(delay, next) => {
                tokio::time::sleep(delay).await;
                reply = *next;
            }
        }
    }
}

struct Fake {
    client: LiveClient,
    seen: Arc<Mutex<Vec<String>>>,
    /// The namespace whose requests are permitted: the incident's, [`NS`] unless a test says
    /// otherwise with [`Fake::in_namespace`].
    namespace: &'static str,
}

impl Fake {
    /// Every request, as `METHOD path?query`, each checked by [`assert_permitted`].
    fn seen(&self) -> Vec<String> {
        let seen = self.seen.lock().unwrap().clone();
        assert_permitted(&seen, self.namespace);
        seen
    }

    /// The requests in short: `get <plural>/<name>` or `list <plural>?<query>`.
    fn plan(&self) -> Vec<String> {
        self.seen().iter().map(|line| short(line)).collect()
    }

    /// The same fake, for an incident in `namespace`.
    fn in_namespace(mut self, namespace: &'static str) -> Self {
        self.namespace = namespace;
        self
    }
}

impl Drop for Fake {
    /// Every request a test sent, read back or not, is checked by [`assert_permitted`]. Not while
    /// the test is already failing, where a second panic would abort the test binary.
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_permitted(&self.seen.lock().unwrap(), self.namespace);
        }
    }
}

fn fake(handler: impl Fn(&str, Option<&str>) -> Reply + Send + Sync + 'static) -> Fake {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let service = tower::service_fn(move |request: http::Request<kube::client::Body>| {
        let path = request.uri().path().to_owned();
        let query = request.uri().query().map(str::to_owned);
        let line = match &query {
            Some(query) => format!("{} {path}?{query}", request.method()),
            None => format!("{} {path}", request.method()),
        };
        log.lock().unwrap().push(line);
        let reply = handler(&path, query.as_deref());
        async move { Ok::<_, Infallible>(respond(reply).await) }
    });
    Fake {
        // The tests are inside the module, so they wrap their fake server's client directly.
        client: LiveClient(Client::new(service, "default")),
        seen,
        namespace: NS,
    }
}

/// The permissions of 0006 §11 that the reads use: `get` on the six resources and `list` on
/// `replicasets`, in the incident's namespace, and nothing else.
fn assert_permitted(seen: &[String], namespace: &str) {
    let gets = [
        format!("/api/v1/namespaces/{namespace}/pods/"),
        format!("/apis/apps/v1/namespaces/{namespace}/deployments/"),
        format!("/apis/apps/v1/namespaces/{namespace}/replicasets/"),
        format!("/apis/batch/v1/namespaces/{namespace}/jobs/"),
        format!("/api/v1/namespaces/{namespace}/persistentvolumeclaims/"),
        format!("/apis/autoscaling/v2/namespaces/{namespace}/horizontalpodautoscalers/"),
    ];
    let list = format!("/apis/apps/v1/namespaces/{namespace}/replicasets");
    for line in seen {
        let (method, rest) = line.split_once(' ').unwrap();
        assert_eq!(method, "GET", "{line}");
        let (path, query) = match rest.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (rest, None),
        };
        let get = query.is_none()
            && gets.iter().any(|prefix| {
                path.strip_prefix(prefix)
                    .is_some_and(|name| ObjectName::new(name).is_some())
            });
        let is_list = path == list
            && query.is_some_and(|q| {
                // The client writes `?&limit=10`: an empty pair, which the API server ignores.
                q.split('&').all(|pair| {
                    pair.is_empty() || pair == "limit=10" || pair.starts_with("continue=")
                }) && q.split('&').any(|pair| pair == "limit=10")
            });
        assert!(get || is_list, "not permitted: {line}");
    }
}

fn short(line: &str) -> String {
    let rest = line.split_once(' ').unwrap().1;
    let rest = rest
        .split_once("/namespaces/shop/")
        .unwrap()
        .1
        .replace("?&", "?");
    if rest.split('?').next().unwrap().contains('/') {
        format!("get {rest}")
    } else {
        format!("list {rest}")
    }
}

// ---------------------------------------------------------------------------------------------
// A fake cluster served by the fake server.

#[derive(Clone, Default)]
struct World {
    /// By (plural, name), so a list is in name order.
    objects: BTreeMap<(String, String), Value>,
    /// The resources whose every request, `get` or `list`, fails, by plural (a role without the
    /// verb, a server error, a server that never answers).
    faults: BTreeMap<String, Fault>,
    /// Whether a list's items keep `kind` and `apiVersion`. A real API server omits both on the
    /// items of a typed list, so the fake does too unless a test sets this.
    typed_items: bool,
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    Status(u16),
    Timeout,
}

fn plural(kind: &str) -> &'static str {
    match kind {
        "Pod" => "pods",
        "Deployment" => "deployments",
        "ReplicaSet" => "replicasets",
        "Job" => "jobs",
        "PersistentVolumeClaim" => "persistentvolumeclaims",
        "HorizontalPodAutoscaler" => "horizontalpodautoscalers",
        other => panic!("{other}"),
    }
}

fn list_kind(plural: &str) -> (&'static str, &'static str) {
    match plural {
        "pods" => ("v1", "PodList"),
        "deployments" => ("apps/v1", "DeploymentList"),
        "replicasets" => ("apps/v1", "ReplicaSetList"),
        "jobs" => ("batch/v1", "JobList"),
        "persistentvolumeclaims" => ("v1", "PersistentVolumeClaimList"),
        "horizontalpodautoscalers" => ("autoscaling/v2", "HorizontalPodAutoscalerList"),
        other => panic!("{other}"),
    }
}

impl World {
    fn put(&mut self, value: Value) {
        let kind = value["kind"].as_str().unwrap();
        let name = value["metadata"]["name"].as_str().unwrap().to_owned();
        self.objects.insert((plural(kind).to_owned(), name), value);
    }

    fn get(&self, plural: &str, name: &str) -> Option<&Value> {
        self.objects.get(&(plural.to_owned(), name.to_owned()))
    }

    /// The object a `get` of a resource that does not fail finds.
    fn readable(&self, plural: &str, name: &str) -> Option<&Value> {
        if self.faults.contains_key(plural) {
            return None;
        }
        self.get(plural, name)
    }

    /// The objects a `list` of a resource that does not fail finds.
    fn listable(&self, of: &str) -> Option<Vec<&Value>> {
        (!self.faults.contains_key(of)).then(|| self.list(of))
    }

    fn list(&self, of: &str) -> Vec<&Value> {
        self.objects
            .iter()
            .filter(|((p, _), _)| p == of)
            .map(|(_, v)| v)
            .collect()
    }

    fn serve(&self, path: &str, query: Option<&str>) -> Reply {
        let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let rest = match segments.as_slice() {
            ["api", "v1", rest @ ..] | ["apis", _, _, rest @ ..] => rest,
            _ => return status(400),
        };
        if let ["namespaces", _, plural, ..] = rest
            && let Some(fault) = self.faults.get(*plural)
        {
            return match fault {
                Fault::Status(code) => status(*code),
                Fault::Timeout => Reply::Never,
            };
        }
        match rest {
            ["namespaces", ns, _, ..] if *ns != NS => status(404),
            ["namespaces", _, plural, name] => match self.get(plural, name) {
                Some(object) => json_reply(object),
                None => status(404),
            },
            ["namespaces", _, plural] => {
                let mut limit = usize::MAX;
                let mut start = 0;
                for pair in query.unwrap_or("").split('&') {
                    match pair.split_once('=') {
                        Some(("limit", n)) => limit = n.parse().unwrap(),
                        Some(("continue", token)) => {
                            start = token.strip_prefix('t').unwrap().parse().unwrap();
                        }
                        _ => {}
                    }
                }
                let items = self.list(plural);
                let end = items.len().min(start + limit);
                let next = (end < items.len()).then(|| format!("t{end}"));
                let items: Vec<Value> = items[start..end]
                    .iter()
                    .map(|&item| {
                        let mut item = item.clone();
                        if !self.typed_items {
                            let fields = item.as_object_mut().unwrap();
                            drop((fields.remove("kind"), fields.remove("apiVersion")));
                        }
                        item
                    })
                    .collect();
                let (api_version, kind) = list_kind(plural);
                json_reply(&json!({
                    "apiVersion": api_version,
                    "kind": kind,
                    "metadata": {"resourceVersion": "100", "continue": next},
                    "items": items,
                }))
            }
            _ => status(400),
        }
    }
}

fn serve(world: World) -> Fake {
    fake(move |path, query| world.serve(path, query))
}

// Object builders.

fn metadata(name: &str, n: u8) -> Value {
    json!({"name": name, "namespace": NS, "uid": uid(n).to_string()})
}

fn controller(api_version: &str, kind: &str, name: &str, n: u8) -> Value {
    json!([{"apiVersion": api_version, "kind": kind, "name": name, "uid": uid(n).to_string(), "controller": true}])
}

fn deployment_object(
    revision: Option<u64>,
    generation: u64,
    observed: Option<u64>,
    progressing: Option<(&str, &str)>,
) -> Value {
    let mut metadata = metadata("web", DEPLOY);
    metadata["generation"] = json!(generation);
    if let Some(revision) = revision {
        metadata["annotations"] =
            json!({"deployment.kubernetes.io/revision": revision.to_string()});
    }
    let conditions: Vec<Value> = progressing
        .map(|(status, reason)| json!({"type": "Progressing", "status": status, "reason": reason}))
        .into_iter()
        .collect();
    json!({
        "apiVersion": "apps/v1",
        "kind": "Deployment",
        "metadata": metadata,
        "spec": {"replicas": 2},
        "status": {"observedGeneration": observed, "conditions": conditions}
    })
}

fn replica_set_object(
    name: &str,
    n: u8,
    owner: Option<u8>,
    revision: Option<u64>,
    (available, ready): (u32, u32),
    failure: bool,
    image: &str,
) -> Value {
    let mut metadata = metadata(name, n);
    if let Some(owner) = owner {
        metadata["ownerReferences"] = controller("apps/v1", "Deployment", "web", owner);
    }
    if let Some(revision) = revision {
        metadata["annotations"] =
            json!({"deployment.kubernetes.io/revision": revision.to_string()});
    }
    let conditions: Vec<Value> = failure
        .then(|| json!({"type": "ReplicaFailure", "status": "True", "reason": "FailedCreate"}))
        .into_iter()
        .collect();
    json!({
        "apiVersion": "apps/v1",
        "kind": "ReplicaSet",
        "metadata": metadata,
        "spec": {"replicas": 1, "template": {
            "metadata": {"labels": {"app": "web", "pod-template-hash": format!("h{n}")}},
            "spec": {"containers": [{"name": "app", "image": image, "env": [{"name": "MODE", "value": "a"}]}]}
        }},
        "status": {"availableReplicas": available, "readyReplicas": ready, "conditions": conditions}
    })
}

/// The state of the fake Pod's one container.
#[derive(Clone, Copy, Debug)]
enum PodState {
    /// `CrashLoopBackOff` after a termination with this reason.
    CrashLoop(&'static str),
    Waiting(&'static str),
    Terminated(&'static str),
    NotReady,
    Unschedulable,
    NotStarted,
    Evicted,
    Healthy,
}

fn pod_object(
    n: u8,
    owner: Option<(&str, &str, &str, u8)>,
    state: PodState,
    memory: Option<&str>,
    policy: &str,
) -> Value {
    use PodState as S;
    let none = json!({});
    let (phase, scheduled, started, container, last, ready, reason) = match state {
        S::CrashLoop(last) => (
            "Running",
            "True",
            "True",
            json!({"waiting": {"reason": "CrashLoopBackOff"}}),
            json!({"terminated": {"reason": last}}),
            false,
            None,
        ),
        S::Waiting(why) => (
            "Pending",
            "True",
            "True",
            json!({"waiting": {"reason": why}}),
            none,
            false,
            None,
        ),
        S::Terminated(why) => (
            "Running",
            "True",
            "True",
            json!({"terminated": {"reason": why}}),
            none,
            false,
            None,
        ),
        S::NotReady => (
            "Running",
            "True",
            "True",
            json!({"running": {}}),
            none,
            false,
            None,
        ),
        S::Unschedulable => ("Pending", "False", "False", json!({}), none, false, None),
        S::NotStarted => (
            "Pending",
            "True",
            "False",
            json!({"waiting": {"reason": "ContainerCreating"}}),
            none,
            false,
            None,
        ),
        S::Evicted => (
            "Failed",
            "True",
            "False",
            json!({"terminated": {"reason": "Error"}}),
            none,
            false,
            Some("Evicted"),
        ),
        S::Healthy => (
            "Running",
            "True",
            "True",
            json!({"running": {}}),
            none,
            true,
            None,
        ),
    };
    let mut metadata = metadata("web-abc", n);
    if let Some((api_version, kind, owner_name, owner)) = owner {
        metadata["ownerReferences"] = controller(api_version, kind, owner_name, owner);
    }
    let mut spec = json!({
        "name": "app", "image": "registry.example.com/app:2", "imagePullPolicy": policy,
        "readinessProbe": {"httpGet": {"path": "/ready", "port": 8080}}
    });
    if let Some(memory) = memory {
        spec["resources"] = json!({"limits": {"memory": memory}});
    }
    json!({
        "apiVersion": "v1",
        "kind": "Pod",
        "metadata": metadata,
        "spec": {"containers": [spec]},
        "status": {
            "phase": phase,
            "reason": reason,
            "conditions": [
                {"type": "PodScheduled", "status": scheduled},
                {"type": "PodReadyToStartContainers", "status": started}
            ],
            "containerStatuses": [{
                "name": "app", "ready": ready, "restartCount": 3,
                "state": container, "lastState": last
            }]
        }
    })
}

fn job_object(failed: bool, cron: bool) -> Value {
    let mut metadata = metadata("nightly", JOB);
    if cron {
        metadata["ownerReferences"] = controller("batch/v1", "CronJob", "nightly", CRON);
    }
    let status = if failed { "True" } else { "False" };
    json!({
        "apiVersion": "batch/v1", "kind": "Job", "metadata": metadata,
        "status": {"conditions": [{"type": "Failed", "status": status, "reason": "BackoffLimitExceeded"}]}
    })
}

fn claim_object(phase: &str, volume: &str) -> Value {
    json!({
        "apiVersion": "v1", "kind": "PersistentVolumeClaim", "metadata": metadata("data", CLAIM),
        "spec": {"volumeName": volume}, "status": {"phase": phase}
    })
}

fn autoscaler_object(active: (&str, &str), able: (&str, &str)) -> Value {
    json!({
        "apiVersion": "autoscaling/v2", "kind": "HorizontalPodAutoscaler", "metadata": metadata("web", HPA),
        "status": {"conditions": [
            {"type": "ScalingActive", "status": active.0, "reason": active.1},
            {"type": "AbleToScale", "status": able.0, "reason": able.1}
        ]}
    })
}

const POD_UNDER_NEW: Option<(&str, &str, &str, u8)> =
    Some(("apps/v1", "ReplicaSet", "web-new", RS_NEW));

/// A Deployment mid-rollout: revision 2 crash-loops, revision 1 is ready, only the image differs.
fn world() -> World {
    let mut world = World::default();
    let mut deployment =
        deployment_object(Some(2), 3, Some(3), Some(("True", "ReplicaSetUpdated")));
    deployment["metadata"]["annotations"]["argocd.argoproj.io/tracking-id"] =
        json!("shop:apps/Deployment:shop/web");
    world.put(deployment);
    world.put(replica_set_object(
        "web-new",
        RS_NEW,
        Some(DEPLOY),
        Some(2),
        (0, 0),
        false,
        "registry.example.com/app:2",
    ));
    world.put(replica_set_object(
        "web-old",
        RS_OLD,
        Some(DEPLOY),
        Some(1),
        (1, 1),
        false,
        "registry.example.com/app:1",
    ));
    world.put(replica_set_object(
        "api-1",
        RS_FOREIGN,
        Some(FOREIGN_DEPLOY),
        Some(5),
        (1, 1),
        true,
        "registry.example.com/api:5",
    ));
    world.put(pod_object(
        POD,
        POD_UNDER_NEW,
        PodState::CrashLoop("Error"),
        Some("256Mi"),
        "IfNotPresent",
    ));
    world.put(job_object(true, true));
    world.put(claim_object("Pending", ""));
    world.put(autoscaler_object(
        ("False", "FailedGetResourceMetric"),
        ("True", "SucceededGetScale"),
    ));
    world
}

fn incident(detection: Detection, kind: ObjectKind, object: Option<u8>) -> Incident {
    Incident {
        detection,
        namespace: Namespace::new(NS).unwrap(),
        object: IncidentObject {
            kind,
            uid: object.map(uid),
        },
        sample: Some(Sample {
            pod_uid: uid(POD),
            controller: Some(SampleController {
                kind: ControllerKind::ReplicaSet,
                uid: uid(RS_NEW),
                revision: Revision::new(2),
            }),
        }),
        deployment: Some(DeploymentAtDetection {
            generation: 3,
            revision: Revision::new(2).unwrap(),
        }),
        regarding: None,
        missing: Missing::default(),
    }
}

fn names(object: &str) -> Names {
    Names {
        object: name(object),
        sample_pod: Some(name("web-abc")),
        regarding: None,
    }
}

fn guards(managed_by: Option<ManagedBy>) -> Guards {
    Guards {
        budget: BudgetUse::default(),
        managed_by,
    }
}

const LIST: &str = "list replicasets?limit=10";

// ---------------------------------------------------------------------------------------------
// The plan.

#[tokio::test]
async fn the_reads_feed_the_core_end_to_end() {
    let fake = serve(world());
    let incident = incident(Detection::D001, ObjectKind::Deployment, Some(DEPLOY));
    let reading = read(&fake.client, &incident, &names("web"), &[]).await;
    assert_eq!(
        fake.plan(),
        ["get pods/web-abc", "get deployments/web", LIST]
    );
    assert_eq!(reading.managed_by, Some(ManagedBy::Argocd));
    let decision = decide(
        &incident,
        &reading.observations,
        &guards(reading.managed_by),
    );
    let Outcome::RolloutUndo(undo) = decision.outcome else {
        panic!("{decision:?}");
    };
    assert_eq!(undo.deployment.name.as_str(), "web");
    assert_eq!(decision.managed_by, Some(ManagedBy::Argocd));
    // Only the Deployment's ReplicaSets are kept, and one comparison, newest against previous.
    let Listed::Items(kept) = &reading.observations.replica_sets else {
        panic!();
    };
    assert_eq!(
        kept.iter().map(|rs| rs.uid).collect::<Vec<_>>(),
        [uid(RS_NEW), uid(RS_OLD)]
    );
    let [diff]: &[TemplateDiff] = reading.observations.template_diffs.as_slice() else {
        panic!();
    };
    assert_eq!((diff.newer, diff.older), (uid(RS_NEW), uid(RS_OLD)));
    assert!(diff.differs.is_image_only() && diff.same_containers && diff.same_repositories);
    // Never read.
    assert_eq!(reading.observations.pods, Listed::Failed);
    assert_eq!(reading.observations.job, Read::Failed);
}

/// A list's items without `kind` and `apiVersion`, as a real API server sends them (the fake's
/// default), and with both: the same reading.
#[tokio::test]
async fn list_items_read_the_same_with_or_without_kind() {
    let incident = incident(Detection::D001, ObjectKind::Deployment, Some(DEPLOY));
    let mut readings = Vec::new();
    for typed_items in [false, true] {
        let fake = serve(World {
            typed_items,
            ..world()
        });
        let reading = read(&fake.client, &incident, &names("web"), &[]).await;
        assert_eq!(
            fake.plan(),
            ["get pods/web-abc", "get deployments/web", LIST]
        );
        let Listed::Items(kept) = &reading.observations.replica_sets else {
            panic!("{typed_items}");
        };
        assert_eq!(kept.len(), 2, "{typed_items}");
        readings.push(reading);
    }
    assert_eq!(readings[0], readings[1]);
}

/// Each detection's requests in the same cluster, and that each is permitted.
#[tokio::test]
async fn every_detection_reads_only_its_plan() {
    use Detection as D;
    use ObjectKind as K;
    let pod_plan = ["get pods/web-abc", "get deployments/web", LIST].as_slice();
    let cases: [(Detection, K, u8, &str, &[&str]); 14] = [
        (D::D001, K::Deployment, DEPLOY, "web", pod_plan),
        (D::D002, K::Deployment, DEPLOY, "web", pod_plan),
        (D::D003, K::Deployment, DEPLOY, "web", pod_plan),
        (D::D004, K::Deployment, DEPLOY, "web", pod_plan),
        (D::D005, K::Deployment, DEPLOY, "web", pod_plan),
        (D::D006, K::Deployment, DEPLOY, "web", pod_plan),
        (D::D007, K::Deployment, DEPLOY, "web", pod_plan),
        (D::D008, K::Job, JOB, "nightly", &["get jobs/nightly"]),
        (D::D009, K::Deployment, DEPLOY, "web", pod_plan),
        (D::D010, K::Deployment, DEPLOY, "web", pod_plan),
        (
            D::D011,
            K::Deployment,
            DEPLOY,
            "web",
            &["get deployments/web", LIST],
        ),
        (
            D::D012,
            K::PersistentVolumeClaim,
            CLAIM,
            "data",
            &["get persistentvolumeclaims/data"],
        ),
        (
            D::D013,
            K::HorizontalPodAutoscaler,
            HPA,
            "web",
            &["get horizontalpodautoscalers/web"],
        ),
        // The Deployment is not past its deadline: the core stops there, so no list.
        (
            D::D014,
            K::Deployment,
            DEPLOY,
            "web",
            &["get deployments/web"],
        ),
    ];
    for (detection, kind, object, object_name, plan) in cases {
        let fake = serve(world());
        let incident = incident(detection, kind, Some(object));
        read(&fake.client, &incident, &names(object_name), &[]).await;
        assert_eq!(fake.plan(), plan, "{detection:?}");
    }
}

#[tokio::test]
async fn pod_detections_stop_where_the_core_stops() {
    use Detection as D;
    use ObjectKind as K;
    let run = |world: World, incident: Incident, names: Names| async move {
        let fake = serve(world);
        let reading = read(&fake.client, &incident, &names, &[]).await;
        (fake.plan(), reading)
    };

    // No sample: nothing to read, and the walk cannot say the target is unmanaged.
    let mut no_sample = incident(D::D001, K::Deployment, Some(DEPLOY));
    no_sample.sample = None;
    let (plan, reading) = run(world(), no_sample, names("web")).await;
    assert!(plan.is_empty());
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));

    // The sample's name not carried: no request, the Pod unreadable.
    let mut nameless = names("web");
    nameless.sample_pod = None;
    let (plan, reading) = run(
        world(),
        incident(D::D001, K::Deployment, Some(DEPLOY)),
        nameless,
    )
    .await;
    assert!(plan.is_empty());
    assert_eq!(reading.observations.pod, Read::Failed);

    // The Pod is gone, or another Pod has its name: nothing more.
    let mut gone = world();
    gone.objects
        .remove(&("pods".to_owned(), "web-abc".to_owned()));
    let (plan, reading) = run(
        gone,
        incident(D::D001, K::Deployment, Some(DEPLOY)),
        names("web"),
    )
    .await;
    assert_eq!(plan, ["get pods/web-abc"]);
    assert_eq!(reading.observations.pod, Read::Gone);
    let mut replaced = world();
    replaced.put(pod_object(
        OTHER,
        POD_UNDER_NEW,
        PodState::CrashLoop("Error"),
        None,
        "Always",
    ));
    let (plan, reading) = run(
        replaced,
        incident(D::D001, K::Deployment, Some(DEPLOY)),
        names("web"),
    )
    .await;
    assert_eq!(plan, ["get pods/web-abc"]);
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));

    // Not an undo row, and the Pod's controller is not the one kausa saw: the core stops at the
    // Pod, and the Pod is not tied to the incident's object, so no walk either. An undo row reads
    // on (0008 point 5 decides it), and the Pod is still not tied: `unknown`.
    let mut moved = world();
    moved.put(pod_object(
        POD,
        Some(("apps/v1", "ReplicaSet", "web-old", RS_OLD)),
        PodState::NotReady,
        None,
        "Always",
    ));
    let (plan, reading) = run(
        moved.clone(),
        incident(D::D006, K::Deployment, Some(DEPLOY)),
        names("web"),
    )
    .await;
    assert_eq!(plan, ["get pods/web-abc"]);
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));
    let (plan, reading) = run(
        moved,
        incident(D::D001, K::Deployment, Some(DEPLOY)),
        names("web"),
    )
    .await;
    assert_eq!(plan, ["get pods/web-abc", "get deployments/web", LIST]);
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));

    // An owner that is not a Deployment: the Pod only, then the walk reads its owners.
    let (plan, reading) = run(
        world(),
        incident(D::D006, K::ReplicaSet, Some(RS_NEW)),
        names("web-new"),
    )
    .await;
    assert_eq!(
        plan,
        [
            "get pods/web-abc",
            "get replicasets/web-new",
            "get deployments/web"
        ]
    );
    assert_eq!(reading.managed_by, Some(ManagedBy::Argocd));

    // A Deployment owner without a UID cannot be identified: the Pod only, and no walk.
    let (plan, reading) = run(
        world(),
        incident(D::D001, K::Deployment, None),
        names("web"),
    )
    .await;
    assert_eq!(plan, ["get pods/web-abc"]);
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));

    // The Deployment read with another UID: no list, and no walk.
    let mut other = world();
    let mut replacement = deployment_object(Some(2), 3, Some(3), None);
    replacement["metadata"]["uid"] = json!(uid(OTHER).to_string());
    other.put(replacement);
    let (plan, reading) = run(
        other,
        incident(D::D001, K::Deployment, Some(DEPLOY)),
        names("web"),
    )
    .await;
    assert_eq!(plan, ["get pods/web-abc", "get deployments/web"]);
    assert_eq!(reading.observations.replica_sets, Listed::Failed);
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));
}

/// Three cases, for D001 and D003: the Deployment's read is denied (`403`) or gone (`404`), and the
/// Pod's live chain no longer passes through it (its ReplicaSet is an orphan, annotated by Argo CD
/// in the last case). The
/// incident's object is not established, so `managed_by` is `unknown`, never absent nor the
/// orphan's tool, and the Deployment is not read a second time.
#[tokio::test]
async fn a_deployment_not_established_leaves_managed_by_unknown() {
    use Detection as D;
    use ObjectKind as K;
    for detection in [D::D001, D::D003] {
        for (what, code, annotated) in [
            ("403, an orphan chain", 403, false),
            ("404, an orphan chain", 404, false),
            ("404, an annotated orphan", 404, true),
        ] {
            let mut w = world();
            let mut orphan = replica_set_object(
                "web-new",
                RS_NEW,
                None,
                Some(2),
                (0, 0),
                false,
                "registry.example.com/app:2",
            );
            if annotated {
                orphan["metadata"]["annotations"]["argocd.argoproj.io/tracking-id"] =
                    json!("shop:apps/ReplicaSet:shop/web-new");
            }
            w.put(orphan);
            w.objects
                .remove(&("deployments".to_owned(), "web".to_owned()));
            if code == 403 {
                w.faults
                    .insert("deployments".to_owned(), Fault::Status(403));
            }
            let incident = incident(detection, K::Deployment, Some(DEPLOY));
            let fake = serve(w);
            let reading = read(&fake.client, &incident, &names("web"), &[]).await;
            assert_eq!(
                fake.plan(),
                ["get pods/web-abc", "get deployments/web"],
                "{detection:?}, {what}"
            );
            assert_eq!(
                reading.managed_by,
                Some(ManagedBy::Unknown),
                "{detection:?}, {what}"
            );
            let decision = decide(
                &incident,
                &reading.observations,
                &guards(reading.managed_by),
            );
            assert_eq!(
                decision.managed_by,
                Some(ManagedBy::Unknown),
                "{detection:?}, {what}"
            );
        }
    }
}

#[tokio::test]
async fn the_list_is_read_for_the_owner_check_or_the_change_check() {
    use Detection as D;
    use ObjectKind as K;
    // The Pod under a Job: no owner check; the change check of an undo row still needs the newest
    // ReplicaSet, when the live revision is the sample's.
    let mut under_job = world();
    under_job.put(pod_object(
        POD,
        Some(("batch/v1", "Job", "nightly", JOB)),
        PodState::CrashLoop("Error"),
        None,
        "Always",
    ));
    let fake = serve(under_job.clone());
    let reading = read(
        &fake.client,
        &incident(D::D001, K::Deployment, Some(DEPLOY)),
        &names("web"),
        &[],
    )
    .await;
    assert_eq!(
        fake.plan(),
        ["get pods/web-abc", "get deployments/web", LIST]
    );
    // No template comparison: the Pod is not under the ReplicaSet kausa saw.
    assert!(reading.observations.template_diffs.is_empty());
    // The Pod is not under the Deployment: no walk, unknown.
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));

    // In the three cases below the Pod, under a Job, is not tied to the Deployment: no walk.
    // The live revision already differs from the sample's: a change whatever the list holds.
    let mut moved_on = under_job;
    moved_on.put(deployment_object(Some(3), 3, Some(3), None));
    let fake = serve(moved_on);
    read(
        &fake.client,
        &incident(D::D001, K::Deployment, Some(DEPLOY)),
        &names("web"),
        &[],
    )
    .await;
    assert_eq!(fake.plan(), ["get pods/web-abc", "get deployments/web"]);

    // A failed lookup at detection: the change check cannot run, no list for it.
    let mut world_job = world();
    world_job.put(pod_object(
        POD,
        Some(("batch/v1", "Job", "nightly", JOB)),
        PodState::CrashLoop("Error"),
        None,
        "Always",
    ));
    let mut missing = incident(D::D001, K::Deployment, Some(DEPLOY));
    missing.missing.revision_lookup_failed = true;
    let fake = serve(world_job.clone());
    read(&fake.client, &missing, &names("web"), &[]).await;
    assert_eq!(fake.plan(), ["get pods/web-abc", "get deployments/web"]);

    // The Pod does not show the detection: the core stops before the change check.
    let mut healthy = world_job;
    healthy.put(pod_object(
        POD,
        Some(("batch/v1", "Job", "nightly", JOB)),
        PodState::Healthy,
        None,
        "Always",
    ));
    let fake = serve(healthy);
    read(
        &fake.client,
        &incident(D::D001, K::Deployment, Some(DEPLOY)),
        &names("web"),
        &[],
    )
    .await;
    assert_eq!(fake.plan(), ["get pods/web-abc", "get deployments/web"]);
}

#[tokio::test]
async fn d008_reads_the_job_regarding_names() {
    use ObjectKind as K;
    let run = |incident: Incident, names: Names| async move {
        let fake = serve(world());
        let reading = read(&fake.client, &incident, &names, &[]).await;
        (fake.plan(), reading)
    };
    let regarding_job = |kind| {
        let mut i = incident(Detection::D008, K::CronJob, Some(CRON));
        i.regarding = Some(Regarding {
            kind,
            uid: Some(uid(JOB)),
        });
        i
    };
    let mut by_regarding = names("nightly");
    by_regarding.regarding = Some(name("nightly"));
    let (plan, reading) = run(regarding_job(RegardingKind::Job), by_regarding.clone()).await;
    assert_eq!(plan, ["get jobs/nightly"]);
    assert!(matches!(reading.observations.job, Read::Found(ref job) if job.failed));
    let (plan, _) = run(regarding_job(RegardingKind::CronJob), by_regarding).await;
    assert!(plan.is_empty());
    // A regarding the incident carries without its name: no request, unreadable.
    let (plan, reading) = run(regarding_job(RegardingKind::Job), names("nightly")).await;
    assert!(plan.is_empty());
    assert_eq!(reading.observations.job, Read::Failed);
    // Neither a Job owner nor a regarding: nothing the core can identify.
    let (plan, _) = run(
        incident(Detection::D008, K::CronJob, Some(CRON)),
        names("nightly"),
    )
    .await;
    assert!(plan.is_empty());
    let (plan, _) = run(incident(Detection::D008, K::Job, None), names("nightly")).await;
    assert!(plan.is_empty());
    // A Job object without a UID: nothing, even when `regarding` names a Job (`check::job`
    // needs the object's UID first); with the UID, the Job `regarding` names.
    let mut job_object = regarding_job(RegardingKind::Job);
    job_object.object = IncidentObject {
        kind: K::Job,
        uid: None,
    };
    let mut both = names("nightly");
    both.regarding = Some(name("nightly"));
    let (plan, reading) = run(job_object.clone(), both.clone()).await;
    assert!(plan.is_empty());
    assert_eq!(reading.observations.job, Read::Failed);
    job_object.object.uid = Some(uid(JOB));
    let (plan, reading) = run(job_object, both).await;
    assert_eq!(plan, ["get jobs/nightly"]);
    assert!(matches!(reading.observations.job, Read::Found(_)));
}

#[tokio::test]
async fn d011_reads_the_replica_set_or_the_list() {
    use ObjectKind as K;
    let run = |incident: Incident, names: Names| async move {
        let fake = serve(world());
        let reading = read(&fake.client, &incident, &names, &[]).await;
        (fake.plan(), reading)
    };
    let mut with_regarding = incident(Detection::D011, K::Deployment, Some(DEPLOY));
    with_regarding.regarding = Some(Regarding {
        kind: RegardingKind::ReplicaSet,
        uid: Some(uid(RS_NEW)),
    });
    let mut regarding_names = names("web");
    regarding_names.regarding = Some(name("web-new"));
    let (plan, reading) = run(with_regarding.clone(), regarding_names.clone()).await;
    assert_eq!(plan, ["get deployments/web", "get replicasets/web-new"]);
    assert!(matches!(reading.observations.replica_set, Read::Found(_)));

    // A ReplicaSet owner: the ReplicaSet by name, no Deployment.
    let mut rs_owner = with_regarding.clone();
    rs_owner.object = IncidentObject {
        kind: K::ReplicaSet,
        uid: Some(uid(RS_NEW)),
    };
    let (plan, _) = run(rs_owner.clone(), regarding_names.clone()).await;
    assert_eq!(plan, ["get replicasets/web-new", "get deployments/web"]);
    // Without regarding: the list, keeping the owner itself.
    rs_owner.regarding = None;
    let (plan, reading) = run(rs_owner, names("web-new")).await;
    assert_eq!(plan, [LIST, "get deployments/web"]);
    let Listed::Items(kept) = reading.observations.replica_sets else {
        panic!();
    };
    assert_eq!(
        kept.iter().map(|rs| rs.uid).collect::<Vec<_>>(),
        [uid(RS_NEW)]
    );

    // A Deployment object without a UID: no Deployment read (`check::replica_failure` skips it),
    // and still the ReplicaSet `regarding` names; the Deployment the walk reads after is not an
    // observation.
    let mut no_uid = with_regarding.clone();
    no_uid.object.uid = None;
    let (plan, reading) = run(no_uid, regarding_names.clone()).await;
    assert_eq!(plan, ["get replicasets/web-new", "get deployments/web"]);
    assert!(matches!(reading.observations.replica_set, Read::Found(_)));
    assert_eq!(reading.observations.deployment, Read::Failed);

    // A ReplicaSet object without `regarding`: the GitOps target is that ReplicaSet itself,
    // so its own markers count. Flux on it, none on the Deployment: `flux`.
    let mut marked = world();
    let mut rs = marked.get("replicasets", "web-new").unwrap().clone();
    rs["metadata"]["labels"] = json!({"kustomize.toolkit.fluxcd.io/name": "web"});
    marked.put(rs);
    let mut deployment = marked.get("deployments", "web").unwrap().clone();
    drop(
        deployment["metadata"]["annotations"]
            .as_object_mut()
            .unwrap()
            .remove("argocd.argoproj.io/tracking-id"),
    );
    marked.put(deployment);
    let fake = serve(marked);
    let itself = incident(Detection::D011, K::ReplicaSet, Some(RS_NEW));
    let reading = read(&fake.client, &itself, &names("web-new"), &[]).await;
    assert_eq!(fake.plan(), [LIST, "get deployments/web"]);
    assert_eq!(reading.managed_by, Some(ManagedBy::Flux));

    // A regarding of another kind, or an owner of another kind: nothing after the owner.
    let mut other_kind = with_regarding;
    other_kind.regarding = Some(Regarding {
        kind: RegardingKind::StatefulSet,
        uid: None,
    });
    let (plan, _) = run(other_kind, regarding_names).await;
    assert_eq!(plan, ["get deployments/web"]);
    let (plan, _) = run(
        incident(Detection::D011, K::StatefulSet, Some(OTHER)),
        names("web"),
    )
    .await;
    assert!(plan.is_empty());
}

#[tokio::test]
async fn d012_d013_need_their_kind_and_uid() {
    for (detection, right) in [
        (Detection::D012, ObjectKind::PersistentVolumeClaim),
        (Detection::D013, ObjectKind::HorizontalPodAutoscaler),
    ] {
        for (kind, object) in [(right, None), (ObjectKind::Deployment, Some(DEPLOY))] {
            let fake = serve(world());
            read(
                &fake.client,
                &incident(detection, kind, object),
                &names("web"),
                &[],
            )
            .await;
            assert!(fake.plan().is_empty(), "{detection:?} {kind:?}");
        }
    }
    let fake = serve(world());
    let reading = read(
        &fake.client,
        &incident(
            Detection::D012,
            ObjectKind::PersistentVolumeClaim,
            Some(CLAIM),
        ),
        &names("data"),
        &[],
    )
    .await;
    assert!(matches!(reading.observations.claim, Read::Found(_)));
    assert_eq!(reading.managed_by, None);
}

#[tokio::test]
async fn d014_lists_only_when_unchanged() {
    let past_deadline = |revision, generation| {
        let mut w = world();
        w.put(deployment_object(
            Some(revision),
            generation,
            Some(generation),
            Some(("False", "ProgressDeadlineExceeded")),
        ));
        w
    };
    let d014 = incident(Detection::D014, ObjectKind::Deployment, Some(DEPLOY));
    let fake = serve(past_deadline(2, 3));
    let reading = read(&fake.client, &d014, &names("web"), &[]).await;
    assert_eq!(fake.plan(), ["get deployments/web", LIST]);
    assert_eq!(reading.observations.template_diffs.len(), 1);
    for (revision, generation) in [(3, 3), (2, 4)] {
        let fake = serve(past_deadline(revision, generation));
        read(&fake.client, &d014, &names("web"), &[]).await;
        assert_eq!(fake.plan(), ["get deployments/web"]);
    }
    let mut no_at = d014.clone();
    no_at.deployment = None;
    let fake = serve(past_deadline(2, 3));
    read(&fake.client, &no_at, &names("web"), &[]).await;
    assert_eq!(fake.plan(), ["get deployments/web"]);
}

#[tokio::test]
async fn extra_marker_keys_mark_unknown() {
    let mut marked = world();
    let mut deployment =
        deployment_object(Some(2), 3, Some(3), Some(("True", "ReplicaSetUpdated")));
    deployment["metadata"]["labels"] = json!({"example.com/pipeline": "deploys"});
    marked.put(deployment);
    let incident = incident(Detection::D001, ObjectKind::Deployment, Some(DEPLOY));
    let fake = serve(marked.clone());
    assert_eq!(
        read(&fake.client, &incident, &names("web"), &[])
            .await
            .managed_by,
        None
    );
    let extra = [MarkerKey::new("example.com/pipeline").unwrap()];
    let fake = serve(marked);
    let reading = read(&fake.client, &incident, &names("web"), &extra).await;
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));
}

/// The walk starts only from the object the core establishes as the target: read with every UID
/// the incident carries for it (and, for `D011`'s ReplicaSet, under the Deployment owner). Any
/// other answer leaves `managed_by` unknown, never "not managed". Each case has its control: the
/// same world with the right object, unmarked, is `None`.
#[tokio::test]
async fn the_walk_starts_only_from_the_incident_target() {
    use Detection as D;
    use ObjectKind as K;
    /// A world without any GitOps marker, the Job without a CronJob, the ReplicaSets under `web`.
    fn unmarked() -> World {
        let mut w = world();
        w.put(deployment_object(
            Some(2),
            3,
            Some(3),
            Some(("False", "ProgressDeadlineExceeded")),
        ));
        w.put(job_object(true, false));
        w.put(pod_object(
            POD,
            POD_UNDER_NEW,
            PodState::CrashLoop("Error"),
            None,
            "Always",
        ));
        w
    }
    fn with_uid(mut object: Value, n: u8) -> Value {
        object["metadata"]["uid"] = json!(uid(n).to_string());
        object
    }
    let regarding = |mut i: Incident, kind, n: Option<u8>| {
        i.regarding = Some(Regarding {
            kind,
            uid: n.map(uid),
        });
        i
    };
    let named = |object: &str, regarding: Option<&str>| {
        let mut n = names(object);
        n.regarding = regarding.map(name);
        n
    };
    let pod = incident(D::D001, K::Deployment, Some(DEPLOY));
    let own_job = incident(D::D008, K::Job, Some(JOB));
    let cron_job = regarding(
        incident(D::D008, K::CronJob, Some(CRON)),
        RegardingKind::Job,
        Some(JOB),
    );
    let rs = regarding(
        incident(D::D011, K::Deployment, Some(DEPLOY)),
        RegardingKind::ReplicaSet,
        Some(RS_NEW),
    );
    let claim = incident(D::D012, K::PersistentVolumeClaim, Some(CLAIM));
    let hpa = incident(D::D013, K::HorizontalPodAutoscaler, Some(HPA));
    let d014 = incident(D::D014, K::Deployment, Some(DEPLOY));
    let rs_new = |owner| {
        replica_set_object(
            "web-new",
            RS_NEW,
            owner,
            Some(2),
            (0, 0),
            true,
            "registry.example.com/app:2",
        )
    };
    // (what, incident, names, the object that replaces the right one)
    let cases: Vec<(&str, Incident, Names, Option<Value>)> = vec![
        (
            "a Pod of another UID",
            pod.clone(),
            names("web"),
            Some(with_uid(
                pod_object(OTHER, None, PodState::CrashLoop("Error"), None, "Always"),
                OTHER,
            )),
        ),
        (
            "D008, the own Job of another UID",
            own_job.clone(),
            names("nightly"),
            Some(with_uid(job_object(true, false), OTHER)),
        ),
        (
            "D008, the own Job and a regarding of another UID",
            regarding(own_job.clone(), RegardingKind::Job, Some(SIBLING)),
            named("nightly", Some("nightly")),
            None,
        ),
        (
            "D008, the Job regarding names of another UID",
            cron_job.clone(),
            named("nightly", Some("nightly")),
            Some(with_uid(job_object(true, false), OTHER)),
        ),
        (
            "D011, the ReplicaSet of another UID",
            rs.clone(),
            named("web", Some("web-new")),
            Some(with_uid(rs_new(Some(DEPLOY)), OTHER)),
        ),
        (
            "D011, the ReplicaSet not under the Deployment",
            rs.clone(),
            named("web", Some("web-new")),
            Some(rs_new(None)),
        ),
        (
            "D011, the ReplicaSet gone",
            rs.clone(),
            named("web", Some("web-gone")),
            None,
        ),
        (
            "D011, a regarding of another kind",
            regarding(
                incident(D::D011, K::Deployment, Some(DEPLOY)),
                RegardingKind::StatefulSet,
                None,
            ),
            named("web", Some("web-new")),
            None,
        ),
        (
            "D012, the claim of another UID",
            claim.clone(),
            names("data"),
            Some(with_uid(claim_object("Pending", ""), OTHER)),
        ),
        (
            "D013, the autoscaler of another UID",
            hpa.clone(),
            names("web"),
            Some(with_uid(
                autoscaler_object(
                    ("False", "FailedGetResourceMetric"),
                    ("True", "SucceededGetScale"),
                ),
                OTHER,
            )),
        ),
        (
            "D014, the Deployment of another UID",
            d014.clone(),
            names("web"),
            Some(with_uid(
                deployment_object(
                    Some(2),
                    3,
                    Some(3),
                    Some(("False", "ProgressDeadlineExceeded")),
                ),
                OTHER,
            )),
        ),
    ];
    for (what, incident, names, replacement) in cases {
        let mut w = unmarked();
        if let Some(replacement) = replacement {
            w.put(replacement);
        }
        let fake = serve(w);
        let reading = read(&fake.client, &incident, &names, &[]).await;
        assert_eq!(reading.managed_by, Some(ManagedBy::Unknown), "{what}");
        let decision = decide(
            &incident,
            &reading.observations,
            &guards(reading.managed_by),
        );
        assert_eq!(decision.managed_by, Some(ManagedBy::Unknown), "{what}");
    }
    // The controls: the right objects, unmarked, are not managed.
    for (what, incident, names) in [
        ("a Pod", pod, names("web")),
        ("D008, the own Job", own_job, names("nightly")),
        (
            "D008, the Job regarding names",
            cron_job,
            named("nightly", Some("nightly")),
        ),
        ("D011, the ReplicaSet", rs, named("web", Some("web-new"))),
        ("D012", claim, names("data")),
        ("D013", hpa, names("web")),
        ("D014", d014, names("web")),
    ] {
        let fake = serve(unmarked());
        let reading = read(&fake.client, &incident, &names, &[]).await;
        assert_eq!(reading.managed_by, None, "{what}");
    }
}

#[tokio::test]
async fn the_walk_is_bounded() {
    // A Job owned by a Job owned by a Job...: at most MAX_WALK_READS owner reads, then unknown.
    let mut chain = World::default();
    for i in 0..10u8 {
        let mut metadata = metadata(&format!("job-{i}"), 100 + i);
        metadata["ownerReferences"] =
            controller("batch/v1", "Job", &format!("job-{}", i + 1), 101 + i);
        chain.put(json!({
            "apiVersion": "batch/v1", "kind": "Job", "metadata": metadata,
            "status": {"conditions": [{"type": "Failed", "status": "True"}]}
        }));
    }
    let mut d008 = incident(Detection::D008, ObjectKind::Job, Some(100));
    d008.sample = None;
    let fake = serve(chain);
    let reading = read(&fake.client, &d008, &names("job-0"), &[]).await;
    let plan = fake.plan();
    assert_eq!(plan.len(), 1 + MAX_WALK_READS, "{plan:?}");
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));

    // An owner answering with another UID is unknown.
    let mut cycle = World::default();
    let mut job = job_object(true, false);
    job["metadata"]["ownerReferences"] = controller("batch/v1", "Job", "nightly", OTHER);
    cycle.put(job);
    let fake = serve(cycle);
    let reading = read(
        &fake.client,
        &incident(Detection::D008, ObjectKind::Job, Some(JOB)),
        &names("nightly"),
        &[],
    )
    .await;
    assert_eq!(fake.plan(), ["get jobs/nightly", "get jobs/nightly"]);
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));
}

// ---------------------------------------------------------------------------------------------
// The oracle: the planned reads decide as all the reads.

/// A small deterministic generator (xorshift64*), so a failure is reproducible, with a rate of
/// faults: each fact of a scenario is the one a proposal needs, or a fault at that rate.
struct Rng {
    state: u64,
    faults: u64,
}

impl Rng {
    fn next(&mut self) -> u64 {
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        self.state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn fault(&mut self) -> bool {
        self.chance(self.faults)
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[(self.next() % items.len() as u64) as usize]
    }

    /// `good`, or on a fault one of `others`.
    fn mostly<T: Copy>(&mut self, good: T, others: &[T]) -> T {
        if self.fault() {
            self.pick(others)
        } else {
            good
        }
    }
}

/// A state of the Pod that shows the detection.
fn showing(detection: Detection) -> PodState {
    use Detection as D;
    match detection {
        D::D002 => PodState::Waiting("ImagePullBackOff"),
        D::D003 => PodState::CrashLoop("OOMKilled"),
        D::D004 => PodState::Waiting("CreateContainerConfigError"),
        D::D005 => PodState::Unschedulable,
        D::D006 => PodState::NotReady,
        D::D007 | D::D010 => PodState::NotStarted,
        D::D009 => PodState::Evicted,
        _ => PodState::CrashLoop("Error"),
    }
}

fn scenario(rng: &mut Rng) -> (World, Incident, Names, Guards) {
    use ObjectKind as K;
    rng.faults = rng.pick(&[0, 0, 5, 20, 40]);
    let detection = rng.pick(&Detection::ALL);
    let mut world = World::default();

    if !rng.fault() {
        let mut deployment = deployment_object(
            rng.mostly(Some(2), &[None, Some(1), Some(3)]),
            rng.mostly(3, &[2, 4]),
            rng.mostly(Some(3), &[None, Some(2)]),
            rng.mostly(
                match detection {
                    Detection::D014 => Some(("False", "ProgressDeadlineExceeded")),
                    _ => Some(("True", "ReplicaSetUpdated")),
                },
                &[
                    Some(("True", "ReplicaSetUpdated")),
                    Some(("False", "ProgressDeadlineExceeded")),
                    Some(("True", "NewReplicaSetAvailable")),
                    None,
                ],
            ),
        );
        if rng.fault() {
            deployment["spec"]["paused"] = json!(true);
        }
        if rng.fault() {
            deployment["metadata"]["ownerReferences"] =
                controller("example.com/v1", "Rollout", "web", OTHER);
        }
        mark(&mut deployment, rng.pick(&MARKS));
        world.put(deployment);
    }
    for (rs_name, n) in [
        ("web-new", RS_NEW),
        ("web-old", RS_OLD),
        ("web-older", RS_OLDER),
        ("api-1", RS_FOREIGN),
    ] {
        if rng.fault() {
            continue;
        }
        let owner = match rs_name {
            "api-1" => Some(FOREIGN_DEPLOY),
            _ => rng.mostly(Some(DEPLOY), &[Some(FOREIGN_DEPLOY), None]),
        };
        let revision = match rs_name {
            "web-new" => rng.mostly(Some(2), &[None, Some(1), Some(3)]),
            "web-old" => rng.mostly(Some(1), &[None, Some(2), Some(3)]),
            _ => rng.pick(&[None, Some(1), Some(2), Some(5)]),
        };
        let image = match rs_name {
            "web-new" => rng.mostly(
                "registry.example.com/app:2",
                &["registry.example.com/other:2", "registry.example.com/app:1"],
            ),
            _ => "registry.example.com/app:1",
        };
        let available = match rs_name {
            "web-new" => rng.mostly(0, &[1]),
            _ => rng.pick(&[0, 1]),
        };
        let ready = match rs_name {
            "web-old" => rng.mostly(1, &[0]),
            _ => rng.pick(&[0, 1]),
        };
        let mut rs = replica_set_object(
            rs_name,
            n,
            owner,
            revision,
            (available, ready),
            rng.chance(30),
            image,
        );
        if rng.fault() {
            rs["spec"]["template"]["spec"]["containers"][0]["env"][0]["value"] = json!("b");
        }
        if rng.fault() {
            rs["spec"].as_object_mut().unwrap().remove("template");
        }
        mark(&mut rs, rng.pick(&MARKS));
        world.put(rs);
    }
    if !rng.fault() {
        let owner = rng.mostly(
            POD_UNDER_NEW,
            &[
                Some(("apps/v1", "ReplicaSet", "web-old", RS_OLD)),
                Some(("batch/v1", "Job", "nightly", JOB)),
                Some(("apps/v1", "StatefulSet", "db", OTHER)),
                None,
            ],
        );
        let state = rng.mostly(
            showing(detection),
            &[
                PodState::CrashLoop("Error"),
                PodState::CrashLoop("OOMKilled"),
                PodState::CrashLoop("StartError"),
                PodState::Waiting("ImagePullBackOff"),
                PodState::Waiting("CreateContainerConfigError"),
                PodState::Terminated("OOMKilled"),
                PodState::Terminated("Error"),
                PodState::NotReady,
                PodState::Unschedulable,
                PodState::NotStarted,
                PodState::Evicted,
                PodState::Healthy,
            ],
        );
        let memory = rng.pick(&[None, Some("256Mi"), Some("1Gi")]);
        let policy = rng.pick(&["Always", "IfNotPresent", "Never"]);
        let mut pod = pod_object(rng.mostly(POD, &[OTHER]), owner, state, memory, policy);
        if rng.fault() {
            pod["spec"]["containers"][0]
                .as_object_mut()
                .unwrap()
                .remove("imagePullPolicy");
            assert!(map::pod(&pod).is_none());
        }
        mark(&mut pod, rng.pick(&MARKS));
        world.put(pod);
    }
    // Another Pod: the core's R2 also looks at the listed Pods, which the reads never list.
    if rng.chance(50) {
        let owner = rng.pick(&[
            POD_UNDER_NEW,
            Some(("apps/v1", "ReplicaSet", "web-old", RS_OLD)),
        ]);
        let mut sibling = pod_object(SIBLING, owner, showing(detection), None, "Always");
        sibling["metadata"]["name"] = json!("web-xyz");
        world.put(sibling);
    }
    if !rng.fault() {
        let mut job = job_object(rng.chance(70), rng.chance(50));
        if rng.fault() {
            job["status"]["conditions"] = json!("Failed");
            assert!(map::job(&job).is_none());
        }
        mark(&mut job, rng.pick(&MARKS));
        world.put(job);
    }
    if !rng.fault() {
        let mut claim = claim_object(
            rng.pick(&["Pending", "Bound", "Lost"]),
            rng.pick(&["", "pv-1"]),
        );
        if rng.fault() {
            claim["status"]["phase"] = json!(5);
            assert!(map::claim(&claim).is_none());
        }
        mark(&mut claim, rng.pick(&MARKS));
        world.put(claim);
    }
    if !rng.fault() {
        let mut autoscaler = autoscaler_object(
            rng.pick(&[
                ("False", "FailedGetResourceMetric"),
                ("True", "ValidMetricFound"),
                ("False", "Other"),
            ]),
            rng.pick(&[("False", "FailedGetScale"), ("True", "SucceededGetScale")]),
        );
        if rng.fault() {
            autoscaler["status"]["conditions"] = json!(7);
            assert!(map::autoscaler(&autoscaler).is_none());
        }
        mark(&mut autoscaler, rng.pick(&MARKS));
        world.put(autoscaler);
    }
    // Whole resources that fail: at a quarter of the fault rate each, so most scenarios read.
    let rate = rng.faults / 4;
    for resource in [
        "pods",
        "deployments",
        "replicasets",
        "jobs",
        "persistentvolumeclaims",
        "horizontalpodautoscalers",
    ] {
        if rng.chance(rate) {
            let fault = rng.pick(&[Fault::Status(403), Fault::Status(500), Fault::Timeout]);
            world.faults.insert(resource.to_owned(), fault);
        }
    }

    let right = match detection {
        Detection::D008 => K::Job,
        Detection::D012 => K::PersistentVolumeClaim,
        Detection::D013 => K::HorizontalPodAutoscaler,
        _ => K::Deployment,
    };
    let kind = rng.mostly(
        right,
        &[
            K::Deployment,
            K::ReplicaSet,
            K::Pod,
            K::Job,
            K::CronJob,
            K::StatefulSet,
            K::Other,
        ],
    );
    let (object_name, real) = match kind {
        K::Deployment => ("web", DEPLOY),
        K::ReplicaSet => ("web-new", RS_NEW),
        K::Pod => ("web-abc", POD),
        K::Job => ("nightly", JOB),
        K::CronJob => ("nightly", CRON),
        K::PersistentVolumeClaim => ("data", CLAIM),
        K::HorizontalPodAutoscaler => ("web", HPA),
        _ => ("db", OTHER),
    };
    let sample = rng.mostly(Some(()), &[None]).map(|()| Sample {
        pod_uid: uid(rng.mostly(POD, &[OTHER])),
        controller: rng
            .mostly(
                Some((ControllerKind::ReplicaSet, RS_NEW, Some(2))),
                &[
                    None,
                    Some((ControllerKind::ReplicaSet, RS_NEW, None)),
                    Some((ControllerKind::ReplicaSet, RS_NEW, Some(3))),
                    Some((ControllerKind::ReplicaSet, RS_OLD, Some(1))),
                    Some((ControllerKind::Job, JOB, None)),
                ],
            )
            .map(|(kind, n, revision)| SampleController {
                kind,
                uid: uid(n),
                revision: revision.and_then(Revision::new),
            }),
    });
    let (regarding, regarding_name) = if rng.chance(50) {
        (None, None)
    } else {
        let (kind, rname, n) = rng.pick(&[
            (RegardingKind::Job, "nightly", JOB),
            (RegardingKind::ReplicaSet, "web-new", RS_NEW),
            (RegardingKind::ReplicaSet, "web-old", RS_OLD),
            (RegardingKind::ReplicaSet, "api-1", RS_FOREIGN),
            (RegardingKind::CronJob, "nightly", CRON),
            (RegardingKind::StatefulSet, "db", OTHER),
        ]);
        let regarding_uid = rng.mostly(Some(uid(n)), &[None, Some(uid(OTHER))]);
        (
            Some(Regarding {
                kind,
                uid: regarding_uid,
            }),
            rng.mostly(Some(rname), &[None, Some("gone")]).map(name),
        )
    };
    let incident = Incident {
        detection,
        namespace: Namespace::new(NS).unwrap(),
        object: IncidentObject {
            kind,
            uid: rng.mostly(Some(uid(real)), &[None, Some(uid(OTHER))]),
        },
        sample,
        deployment: rng
            .mostly(
                Some((3, 2)),
                &[None, Some((2, 2)), Some((3, 1)), Some((3, 3))],
            )
            .map(|(generation, revision)| DeploymentAtDetection {
                generation,
                revision: Revision::new(revision).unwrap(),
            }),
        regarding,
        missing: Missing {
            owner_lookup_failed: rng.fault(),
            revision_lookup_failed: rng.fault(),
        },
    };
    let names = Names {
        object: name(object_name),
        sample_pod: rng.mostly(Some("web-abc"), &[None]).map(name),
        regarding: regarding_name,
    };
    let guards = Guards {
        budget: BudgetUse {
            fingerprint_last_6h: rng.mostly(0, &[PER_FINGERPRINT_PER_6H]),
            namespace_last_hour: rng.mostly(0, &[PER_NAMESPACE_PER_HOUR]),
            cluster_last_hour: rng.mostly(0, &[PER_CLUSTER_PER_HOUR]),
        },
        managed_by: None,
    };
    (world, incident, names, guards)
}

/// The GitOps marker an object of the oracle's world carries.
#[derive(Clone, Copy, Debug)]
enum Mark {
    No,
    Argocd,
    Flux,
    /// `app.kubernetes.io/instance` without Argo CD's annotation.
    Instance,
}

const MARKS: [Mark; 6] = [
    Mark::No,
    Mark::No,
    Mark::No,
    Mark::Argocd,
    Mark::Flux,
    Mark::Instance,
];

fn mark(object: &mut Value, mark: Mark) {
    let metadata = &mut object["metadata"];
    match mark {
        Mark::No => {}
        Mark::Argocd => {
            metadata["annotations"]["argocd.argoproj.io/tracking-id"] = json!("shop:apps/x:shop/y");
        }
        Mark::Flux => metadata["labels"]["kustomize.toolkit.fluxcd.io/name"] = json!("shop"),
        Mark::Instance => metadata["labels"]["app.kubernetes.io/instance"] = json!("web"),
    }
}

/// The oracle's `managed_by`, from the page's rules (live-reads.md, GitOps markers) and not from
/// the module: the target the incident establishes, else `unknown`; from it, every owner up the
/// chain through ReplicaSets, Deployments and Jobs, each read by name and checked by UID.
///
/// What it does not cover: it shares the module's mapping layer (`map::uid`, `map::pod`,
/// `map::replica_set` and the other mappers decide what an object is, here as in the module), and
/// its world carries a reduced set of markers (Argo CD's annotation, Flux's label,
/// `app.kubernetes.io/instance`; no `managedFields`, no Helm labels, no extra marker keys, and at
/// most one owner per object, never near `gitops.rs`'s limit of eight). Those are covered by the
/// unit tests of `gitops.rs` and `map.rs` only.
fn expected_managed_by(world: &World, incident: &Incident, names: &Names) -> Option<ManagedBy> {
    let Some(target) = established_target(world, incident, names) else {
        return Some(ManagedBy::Unknown);
    };
    let (mut argocd, mut flux, mut unknown) = (false, false, false);
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::from([target]);
    while let Some(object) = queue.pop_front() {
        let metadata = &object["metadata"];
        let has = |map: &str, key: &str| metadata[map].get(key).is_some();
        let tracked = has("annotations", "argocd.argoproj.io/tracking-id");
        argocd |= tracked;
        flux |= has("labels", "kustomize.toolkit.fluxcd.io/name");
        unknown |= has("labels", "app.kubernetes.io/instance") && !tracked;
        visited.insert(object["metadata"]["uid"].as_str().unwrap().to_owned());
        for reference in metadata["ownerReferences"].as_array().into_iter().flatten() {
            let plural = match (
                reference["apiVersion"].as_str().unwrap(),
                reference["kind"].as_str().unwrap(),
            ) {
                ("apps/v1", "ReplicaSet") => "replicasets",
                ("apps/v1", "Deployment") => "deployments",
                ("batch/v1", "Job") => "jobs",
                _ => {
                    unknown = true;
                    continue;
                }
            };
            let owner_uid = reference["uid"].as_str().unwrap();
            if visited.contains(owner_uid) {
                continue;
            }
            let owner = world
                .readable(plural, reference["name"].as_str().unwrap())
                .filter(|owner| owner["metadata"]["uid"] == owner_uid);
            match owner {
                Some(owner) => {
                    visited.insert(owner_uid.to_owned());
                    queue.push_back(owner);
                }
                None => unknown = true,
            }
        }
    }
    match (argocd, flux, unknown) {
        (true, false, _) => Some(ManagedBy::Argocd),
        (false, true, _) => Some(ManagedBy::Flux),
        (true, true, _) | (false, false, true) => Some(ManagedBy::Unknown),
        (false, false, false) => None,
    }
}

/// The object the walk starts from, as the page's table "Established when" and the plan's "Made
/// when" state it, read from the world directly.
fn established_target<'w>(
    world: &'w World,
    incident: &Incident,
    names: &Names,
) -> Option<&'w Value> {
    use Detection as D;
    use ObjectKind as K;
    let object = incident.object;
    let uid_of = |value: &Value| map::uid(value);
    // Read by name, mapped as the core needs it, with the expected UID when there is one.
    let get = |plural: &str, name: Option<&ObjectName>, mapped: fn(&Value) -> bool| {
        world
            .readable(plural, name?.as_str())
            .filter(|value| mapped(value))
    };
    let is = |want: Option<Uid>, value: &Value| want.is_none_or(|want| uid_of(value) == Some(want));
    // The Deployment the incident names, when it is its object with a UID and answers that UID.
    let deployment = || {
        get("deployments", Some(&names.object), |v| {
            map::deployment(v).is_some()
        })
        .filter(|v| object.uid.is_some_and(|want| uid_of(v) == Some(want)))
    };
    match incident.detection {
        D::D008 => {
            let regarding = incident.regarding;
            if regarding.is_some_and(|r| r.kind != RegardingKind::Job)
                || (object.kind == K::Job && object.uid.is_none())
            {
                return None;
            }
            let own = object.kind == K::Job;
            let name = match regarding {
                Some(_) => names.regarding.as_ref(),
                None if own => Some(&names.object),
                None => None,
            };
            get("jobs", name, |v| map::job(v).is_some())
                .filter(|v| is(regarding.and_then(|r| r.uid), v) && (!own || is(object.uid, v)))
        }
        D::D011 => {
            if !matches!(object.kind, K::Deployment | K::ReplicaSet) {
                return None;
            }
            let read_deployment = object.kind == K::Deployment && object.uid.is_some();
            let owner = if read_deployment {
                Some(deployment()?)
            } else {
                None
            };
            match incident.regarding {
                Some(r) if r.kind == RegardingKind::ReplicaSet => {
                    get("replicasets", names.regarding.as_ref(), |v| {
                        map::replica_set(v).is_some()
                    })
                    .filter(|v| {
                        let rs = map::replica_set(v).unwrap();
                        is(r.uid, v)
                            && (object.kind != K::ReplicaSet || is(object.uid, v))
                            && (!read_deployment || rs.controller_uid == object.uid)
                    })
                }
                Some(_) => None,
                None => {
                    let want = object.uid?;
                    // A list that fails leaves the Deployment, when it was read, as the target.
                    let listed: Option<Vec<&Value>> = world.listable("replicasets").and_then(|l| {
                        l.into_iter()
                            .map(|v| map::replica_set(v).map(|_| v))
                            .collect()
                    });
                    let Some(listed) = listed else {
                        return owner;
                    };
                    let kept: Vec<&Value> = listed
                        .into_iter()
                        .filter(|v| {
                            let rs = map::replica_set(v).unwrap();
                            match object.kind {
                                K::ReplicaSet => rs.uid == want,
                                _ => rs.controller_uid == Some(want),
                            }
                        })
                        .collect();
                    let failing = kept
                        .iter()
                        .find(|v| map::replica_set(v).unwrap().replica_failure);
                    let itself = kept.iter().find(|v| uid_of(v) == Some(want));
                    failing.or(itself).copied().or(owner)
                }
            }
        }
        D::D012 if object.kind == K::PersistentVolumeClaim => {
            get("persistentvolumeclaims", Some(&names.object), |v| {
                map::claim(v).is_some()
            })
            .filter(|v| object.uid.is_some() && is(object.uid, v))
        }
        D::D013 if object.kind == K::HorizontalPodAutoscaler => {
            get("horizontalpodautoscalers", Some(&names.object), |v| {
                map::autoscaler(v).is_some()
            })
            .filter(|v| object.uid.is_some() && is(object.uid, v))
        }
        D::D014 if object.kind == K::Deployment => deployment(),
        D::D012 | D::D013 | D::D014 => None,
        // A Pod detection: the sample Pod, when it ties to the incident's object as 0008 point 5
        // and `check::owner` identify that object: its controller the one kausa saw, and the
        // object, with its UID, the Pod, its controller, or a Deployment that answers its UID and
        // controls the Pod's ReplicaSet.
        _ => {
            let sample = incident.sample?;
            let pod = get("pods", names.sample_pod.as_ref(), |v| map::pod(v).is_some())
                .filter(|v| uid_of(v) == Some(sample.pod_uid))?;
            let controller = map::pod(pod).unwrap().controller;
            if sample.controller.is_some_and(|seen| {
                controller.is_none_or(|c| (c.kind, c.uid) != (seen.kind, seen.uid))
            }) {
                return None;
            }
            let want = object.uid?;
            let controlled_as = |kind| controller.is_some_and(|c| c.kind == kind && c.uid == want);
            let tied = match object.kind {
                K::Pod => uid_of(pod) == Some(want),
                K::ReplicaSet => controlled_as(ControllerKind::ReplicaSet),
                K::StatefulSet => controlled_as(ControllerKind::StatefulSet),
                K::DaemonSet => controlled_as(ControllerKind::DaemonSet),
                K::Job => controlled_as(ControllerKind::Job),
                K::Deployment => {
                    deployment().is_some()
                        && controller
                            .filter(|c| c.kind == ControllerKind::ReplicaSet)
                            .is_some_and(|c| {
                                let listed: Option<Vec<_>> = world
                                    .listable("replicasets")
                                    .and_then(|l| l.into_iter().map(map::replica_set).collect());
                                listed.is_some_and(|l| {
                                    l.iter().any(|rs| {
                                        rs.uid == c.uid && rs.controller_uid == Some(want)
                                    })
                                })
                            })
                }
                _ => false,
            };
            tied.then_some(pod)
        }
    }
}

/// Every read the core could use, each made: the objects by the names the incident carries, every
/// ReplicaSet and every Pod of the namespace, and the comparison of every pair of templates.
fn read_all(world: &World, incident: &Incident, names: &Names) -> Observations {
    fn by<T>(
        world: &World,
        plural: &str,
        name: Option<&ObjectName>,
        map: fn(&Value) -> Option<T>,
    ) -> Read<T> {
        let Some(name) = name else {
            return Read::Failed;
        };
        if world.faults.contains_key(plural) {
            return Read::Failed;
        }
        match world.get(plural, name.as_str()) {
            Some(value) => map(value).map_or(Read::Failed, Read::Found),
            None => Read::Gone,
        }
    }
    fn all<T>(world: &World, plural: &str, map: fn(&Value) -> Option<T>) -> Listed<T> {
        let Some(listed) = world.listable(plural) else {
            return Listed::Failed;
        };
        let items: Option<Vec<T>> = listed.into_iter().map(map).collect();
        items.map_or(Listed::Failed, Listed::Items)
    }
    let mut template_diffs = Vec::new();
    let replica_sets = world.listable("replicasets").unwrap_or_default();
    for &a in &replica_sets {
        for &b in &replica_sets {
            let (Some(x), Some(y)) = (map::replica_set(a), map::replica_set(b)) else {
                continue;
            };
            if y.revision.is_some() && x.revision > y.revision {
                let template = |v: &Value| v["spec"]["template"].clone();
                template_diffs.extend(template::diff(x.uid, template(a), y.uid, template(b)));
            }
        }
    }
    // The Job of a `D008` incident as 0008 point 1 defines it, not as the plan picks it: the
    // object `regarding` names when it is a Job, else the incident's object when it is a Job.
    let job_name = match incident.regarding {
        Some(r) if r.kind == RegardingKind::Job => names.regarding.as_ref(),
        _ if incident.object.kind == ObjectKind::Job => Some(&names.object),
        _ => None,
    };
    Observations {
        pod: by(world, "pods", names.sample_pod.as_ref(), map::pod),
        deployment: by(world, "deployments", Some(&names.object), map::deployment),
        replica_sets: all(world, "replicasets", map::replica_set),
        replica_set: by(
            world,
            "replicasets",
            names.regarding.as_ref(),
            map::replica_set,
        ),
        pods: all(world, "pods", map::pod),
        template_diffs,
        job: by(world, "jobs", job_name, map::job),
        claim: by(
            world,
            "persistentvolumeclaims",
            Some(&names.object),
            map::claim,
        ),
        autoscaler: by(
            world,
            "horizontalpodautoscalers",
            Some(&names.object),
            map::autoscaler,
        ),
    }
}

fn outcome_id(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::None(_) => "none",
        Outcome::NeedsHuman(_) => "needs-human",
        Outcome::Inspect(_) => "inspect",
        Outcome::RolloutUndo(_) => "rollout-undo",
        Outcome::DeleteEvictedPods(_) => "delete-evicted-pods",
        Outcome::RaiseMemoryLimit(_) => "raise-memory-limit",
        Outcome::SetImagePullPolicy(_) => "set-image-pull-policy",
    }
}

#[tokio::test(start_paused = true)]
async fn the_planned_reads_decide_as_all_the_reads() {
    let mut rng = Rng {
        state: 0x6b75_7269_7461_0001,
        faults: 0,
    };
    let mut seen: BTreeMap<(Detection, &str), usize> = BTreeMap::new();
    let mut managed: BTreeSet<String> = BTreeSet::new();
    let mut faults: BTreeSet<String> = BTreeSet::new();
    let mut requests = 0;
    for i in 0..6000 {
        let (world, incident, names, guards) = scenario(&mut rng);
        let fake = serve(world.clone());
        let reading = read(&fake.client, &incident, &names, &[]).await;
        let plan = fake.plan();
        requests += plan.len();
        let expected = expected_managed_by(&world, &incident, &names);
        assert_eq!(
            reading.managed_by, expected,
            "scenario {i}: {incident:?} {names:?} {plan:?}"
        );
        let planned = decide(
            &incident,
            &reading.observations,
            &Guards {
                managed_by: reading.managed_by,
                ..guards
            },
        );
        let full = decide(
            &incident,
            &read_all(&world, &incident, &names),
            &Guards {
                managed_by: expected,
                ..guards
            },
        );
        assert_eq!(
            planned, full,
            "scenario {i}: {incident:?} {names:?} {plan:?}"
        );
        managed.insert(format!("{expected:?}"));
        faults.extend(world.faults.values().map(|f| format!("{f:?}")));
        *seen
            .entry((incident.detection, outcome_id(&full.outcome)))
            .or_default() += 1;
    }
    // The generator reaches every detection, and the acting outcomes.
    let detections: BTreeSet<Detection> = seen.keys().map(|(d, _)| *d).collect();
    assert_eq!(detections.len(), 14);
    for (detection, id) in [
        (Detection::D001, "rollout-undo"),
        (Detection::D002, "rollout-undo"),
        (Detection::D004, "rollout-undo"),
        (Detection::D014, "rollout-undo"),
        (Detection::D003, "raise-memory-limit"),
        (Detection::D001, "none"),
        (Detection::D001, "needs-human"),
        (Detection::D011, "inspect"),
        (Detection::D012, "inspect"),
    ] {
        assert!(
            seen.contains_key(&(detection, id)),
            "{detection:?} {id}: {seen:?}"
        );
    }
    assert!(requests > 0);
    // The walk is exercised: every value of `managed_by` occurs, and every kind of failure.
    assert_eq!(managed.len(), 4, "{managed:?}");
    assert_eq!(faults.len(), 3, "{faults:?}");
}

// ---------------------------------------------------------------------------------------------
// Pagination, caps, timeouts and failures, at the request level.

fn namespace() -> Namespace {
    Namespace::new(NS).unwrap()
}

#[tokio::test]
async fn a_list_is_read_page_by_page() {
    let mut many = World::default();
    for i in 0..25u8 {
        many.put(replica_set_object(
            &format!("rs-{i:02}"),
            100 + i,
            Some(DEPLOY),
            Some(1),
            (0, 0),
            false,
            "registry.example.com/app:1",
        ));
    }
    let fake = serve(many);
    let ns = namespace();
    let api = Api::new(&fake.client.0, &ns, Instant::now() + INCIDENT_DEADLINE);
    let mut count = 0;
    let result = api
        .list(Resource::ReplicaSets, |_| {
            count += 1;
            true
        })
        .await;
    assert_eq!(result, Ok(()));
    assert_eq!(count, 25);
    assert_eq!(
        fake.plan(),
        [
            LIST,
            "list replicasets?limit=10&continue=t10",
            "list replicasets?limit=10&continue=t20"
        ]
    );
}

#[tokio::test]
async fn a_token_of_the_api_servers_alphabet_is_sent_back() {
    // The form the API server writes: base64url of a JSON document, with or without padding.
    const TOKEN: &str = "eyJ2IjoibWV0YS5rOHMuaW8vdjEiLCJydiI6MTIzLCJzdGFydCI6IndlYi0xIn0_-=";
    let fake = fake(|_, query| match query {
        Some(q) if q.contains("continue=") => json_reply(&list_page(json!([item()]), None)),
        _ => json_reply(&list_page(json!([item()]), Some(TOKEN))),
    });
    let ns = namespace();
    let api = Api::new(&fake.client.0, &ns, Instant::now() + INCIDENT_DEADLINE);
    let result = api.list(Resource::ReplicaSets, |_| true).await;
    assert_eq!(result, Ok(()));
    assert_eq!(
        fake.plan(),
        [
            LIST.to_owned(),
            format!("{LIST}&continue={}", TOKEN.replace('=', "%3D"))
        ]
    );
}

/// The least a list item is: an object of the namespace read.
fn item() -> Value {
    json!({"metadata": {"namespace": NS}})
}

fn list_page(items: Value, next: Option<&str>) -> Value {
    json!({"apiVersion": "apps/v1", "kind": "ReplicaSetList", "metadata": {"continue": next}, "items": items})
}

async fn list_with(
    reply: impl Fn() -> Reply + Send + Sync + 'static,
) -> (Result<(), ListFailed>, usize, Fake) {
    let fake = fake(move |_, _| reply());
    let ns = namespace();
    let api = Api::new(&fake.client.0, &ns, Instant::now() + INCIDENT_DEADLINE);
    let mut count = 0;
    let result = api
        .list(Resource::ReplicaSets, |_| {
            count += 1;
            true
        })
        .await;
    (result, count, fake)
}

#[tokio::test(start_paused = true)]
async fn a_list_that_never_ends_stops_at_max_pages() {
    let (result, count, fake) =
        list_with(|| json_reply(&list_page(json!([item()]), Some("again")))).await;
    assert_eq!(result, Err(ListFailed));
    assert_eq!(count, MAX_PAGES);
    assert_eq!(fake.seen().len(), MAX_PAGES);
}

#[tokio::test]
async fn malformed_pages_fail_the_list() {
    let eleven: Vec<Value> = (0..=PAGE_SIZE).map(|_| item()).collect();
    let long_token = "t".repeat(MAX_CONTINUE_BYTES + 1);
    let pages = [
        list_page(json!(eleven), None),
        list_page(json!([]), Some(&long_token)),
        // A token outside the alphabet the API server writes (base64url and `=`).
        list_page(json!([]), Some("a b")),
        list_page(json!([]), Some("a/b")),
        list_page(json!([]), Some("a+b")),
        list_page(json!([]), Some("a%2Fb")),
        list_page(json!([]), Some("a&b=c")),
        list_page(json!([]), Some("a\nb")),
        list_page(json!([]), Some("\u{e9}")),
        json!({"apiVersion": "apps/v1", "kind": "ReplicaSetList", "metadata": {"continue": 1}, "items": []}),
        // An item of another namespace, or of none.
        list_page(json!([{"metadata": {"namespace": "other"}}]), None),
        list_page(json!([item(), {"metadata": {}}]), None),
        list_page(json!([{}]), None),
        json!({"apiVersion": "apps/v1", "kind": "PodList", "items": []}),
        json!({"apiVersion": "v1", "kind": "ReplicaSetList", "items": []}),
        json!({"kind": "ReplicaSetList", "items": []}),
        json!({"apiVersion": "apps/v1", "kind": "ReplicaSetList", "items": {}}),
        json!({"apiVersion": "apps/v1", "kind": "ReplicaSetList", "items": [], "metadata": null}),
        json!([]),
    ];
    for page in pages {
        let shown = page.to_string();
        let (result, _, _) = list_with(move || json_reply(&page)).await;
        assert_eq!(
            result,
            Err(ListFailed),
            "{}",
            &shown[..shown.len().min(120)]
        );
    }
    for body in [
        b"{\"kind\": \"ReplicaSetList\"".to_vec(),
        b"not json".to_vec(),
    ] {
        let (result, _, _) = list_with(move || bytes_reply(200, body.clone())).await;
        assert_eq!(result, Err(ListFailed));
    }
    let mut trailing = serde_json::to_vec(&list_page(json!([]), None)).unwrap();
    trailing.extend_from_slice(b" {}");
    let (result, _, _) = list_with(move || bytes_reply(200, trailing.clone())).await;
    assert_eq!(result, Err(ListFailed));
    for code in [403, 404, 410, 500] {
        let (result, _, _) = list_with(move || status(code)).await;
        assert_eq!(result, Err(ListFailed), "{code}");
    }
}

#[tokio::test]
async fn an_empty_list_and_an_empty_token_end_the_list() {
    for page in [
        list_page(json!(null), None),
        list_page(json!([]), Some("")),
        json!({"apiVersion": "apps/v1", "kind": "ReplicaSetList", "items": []}),
    ] {
        let (result, count, fake) = list_with(move || json_reply(&page)).await;
        assert_eq!((result, count, fake.seen().len()), (Ok(()), 0, 1));
    }
}

#[tokio::test]
async fn an_item_the_caller_cannot_map_fails_the_list() {
    let fake = fake(|_, _| json_reply(&list_page(json!([item(), item()]), None)));
    let ns = namespace();
    let api = Api::new(&fake.client.0, &ns, Instant::now() + INCIDENT_DEADLINE);
    let mut count = 0;
    let result = api
        .list(Resource::ReplicaSets, |_| {
            count += 1;
            false
        })
        .await;
    assert_eq!((result, count), (Err(ListFailed), 1));

    // Through the reads: one malformed ReplicaSet makes the whole list unreadable.
    let mut bad = world();
    bad.put(json!({"apiVersion": "apps/v1", "kind": "ReplicaSet", "metadata": {"name": "web-bad", "uid": "nope"}}));
    let fake = serve(bad);
    let reading = read(
        &fake.client,
        &incident(Detection::D001, ObjectKind::Deployment, Some(DEPLOY)),
        &names("web"),
        &[],
    )
    .await;
    assert_eq!(reading.observations.replica_sets, Listed::Failed);
    assert!(reading.observations.template_diffs.is_empty());
}

#[tokio::test]
async fn a_page_larger_than_the_cap_is_not_read_whole() {
    // Streamed in 1 MiB chunks with no size announced: reading stops past the cap.
    let chunk = Bytes::from(vec![b' '; 1 << 20]);
    let chunks = MAX_PAGE_BYTES / (1 << 20) + 1;
    let (result, _, _) = list_with(move || {
        Reply::Body(
            200,
            FakeBody::Chunks(std::iter::repeat_n(chunk.clone(), chunks).collect()),
        )
    })
    .await;
    assert_eq!(result, Err(ListFailed));
    // Announced: not read at all (reading this body panics).
    let (result, _, _) =
        list_with(|| Reply::Body(200, FakeBody::Claims(MAX_PAGE_BYTES as u64 + 1))).await;
    assert_eq!(result, Err(ListFailed));
}

/// The HTTP requests one `get` sends to a loopback server that answers every request `503` with
/// `Retry-After: 0`, through a client built from a default `Config` by the module's [`client`]
/// or, for the control, by kube's own `Client::try_from`.
async fn requests_on_503(through_the_module: bool) -> usize {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let count = Arc::new(Mutex::new(0usize));
    let counted = Arc::clone(&count);
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let counted = Arc::clone(&counted);
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(n) = socket.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                    while let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                        buffer.drain(..end + 4);
                        *counted.lock().unwrap() += 1;
                        let reply = b"HTTP/1.1 503 Service Unavailable\r\nRetry-After: 0\r\nContent-Length: 0\r\n\r\n";
                        if socket.write_all(reply).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    let config = kube::Config::new(format!("http://{address}").parse().unwrap());
    assert!(
        config.default_retry,
        "kube's default, which the module turns off"
    );
    // The control is a plain `kube::Client`, which `read` does not take: its request is sent
    // through the module's `Api` directly.
    let client = if through_the_module {
        super::client(config).unwrap().0
    } else {
        Client::try_from(config).unwrap()
    };
    let ns = namespace();
    // A short deadline: the retries of the control stop at it.
    let api = Api::new(&client, &ns, Instant::now() + Duration::from_secs(1));
    let got = api.get(Resource::Deployments, &name("web")).await;
    assert!(matches!(got, Got::Failed));
    server.abort();
    *count.lock().unwrap()
}

#[tokio::test]
async fn the_module_client_sends_one_request_per_read() {
    // The client `read` supports (live-reads.md, Bounds): kube's retry layer off, one request.
    assert_eq!(requests_on_503(true).await, 1);
    // The control: a client built elsewhere keeps kube's default, which retries a `503` up to 15
    // times, under the module's timeout.
    assert!(requests_on_503(false).await > 1);
}

async fn get_with(reply: impl Fn() -> Reply + Send + Sync + 'static) -> Got {
    let fake = fake(move |_, _| reply());
    let ns = namespace();
    let api = Api::new(&fake.client.0, &ns, Instant::now() + INCIDENT_DEADLINE);
    let got = api.get(Resource::Deployments, &name("web")).await;
    assert_eq!(fake.plan(), ["get deployments/web"]);
    got
}

#[tokio::test]
async fn get_failures() {
    let good = deployment_object(Some(1), 1, Some(1), None);
    assert!(matches!(
        get_with({
            let g = good.clone();
            move || json_reply(&g)
        })
        .await,
        Got::Found(_)
    ));
    // 404 is gone; every other status is a failure, and no body but a 200's is read.
    assert!(matches!(get_with(|| status(404)).await, Got::Gone));
    for code in [401, 403, 409, 429, 500, 503, 201, 301] {
        assert!(
            matches!(get_with(move || status(code)).await, Got::Failed),
            "{code}"
        );
    }
    // Another object, or not an object.
    let wrong: [fn(&mut Value); 6] = [
        |v| v["metadata"]["name"] = json!("api"),
        |v| v["metadata"]["namespace"] = json!("other"),
        |v| v["kind"] = json!("ReplicaSet"),
        |v| v["apiVersion"] = json!("apps/v1beta2"),
        |v| drop(v["metadata"].as_object_mut().unwrap().remove("namespace")),
        |v| *v = json!([]),
    ];
    for (i, change) in wrong.iter().enumerate() {
        let mut value = good.clone();
        change(&mut value);
        assert!(
            matches!(get_with(move || json_reply(&value)).await, Got::Failed),
            "case {i}"
        );
    }
    for body in [
        b"{".to_vec(),
        b"".to_vec(),
        b"{\"kind\": 1} trailing".to_vec(),
    ] {
        assert!(matches!(
            get_with(move || bytes_reply(200, body.clone())).await,
            Got::Failed
        ));
    }
    // Larger than the cap: streamed, or announced.
    let chunk = Bytes::from(vec![b' '; 1 << 20]);
    let chunks = MAX_OBJECT_BYTES / (1 << 20) + 1;
    let streamed = move || {
        Reply::Body(
            200,
            FakeBody::Chunks(std::iter::repeat_n(chunk.clone(), chunks).collect()),
        )
    };
    assert!(matches!(get_with(streamed).await, Got::Failed));
    let announced = || Reply::Body(200, FakeBody::Claims(MAX_OBJECT_BYTES as u64 + 1));
    assert!(matches!(get_with(announced).await, Got::Failed));
}

/// `count` objects of one key, the shape whose value takes the most heap per byte of JSON.
fn many_objects(count: usize) -> Value {
    Value::Array((0..count).map(|_| json!({"a": 0})).collect())
}

#[tokio::test]
async fn a_value_past_its_budget_is_a_failed_read_never_gone() {
    // Each `{"a": 0}` is charged a whole B-tree node: 8000 of them fit in `MAX_VALUE_BYTES`,
    // 10000 do not, with about 80 KiB of JSON.
    let mut fits = deployment_object(Some(1), 1, Some(1), None);
    fits["spec"]["extra"] = many_objects(8000);
    assert!(matches!(
        get_with(move || json_reply(&fits)).await,
        Got::Found(_)
    ));
    let mut past = deployment_object(Some(1), 1, Some(1), None);
    past["spec"]["extra"] = many_objects(10_000);
    assert!(serde_json::to_vec(&past).unwrap().len() < MAX_OBJECT_BYTES / 32);
    assert!(matches!(
        get_with(move || json_reply(&past)).await,
        Got::Failed
    ));

    // In a list, each item has its own budget: an item past it fails the list.
    let mut fits = item();
    fits["spec"] = many_objects(8000);
    let page = list_page(json!([fits.clone(), fits]), None);
    let (result, count, _) = list_with(move || json_reply(&page)).await;
    assert_eq!((result, count), (Ok(()), 2));
    let mut past = item();
    past["spec"] = many_objects(10_000);
    let page = list_page(json!([past]), None);
    let (result, count, _) = list_with(move || json_reply(&page)).await;
    assert_eq!((result, count), (Err(ListFailed), 0));

    // Through the reads: the Deployment past its budget is `Failed`, which the core stops on as
    // unreadable, not as replaced.
    let mut big = world();
    let mut deployment = big.get("deployments", "web").unwrap().clone();
    deployment["spec"]["extra"] = many_objects(10_000);
    big.put(deployment);
    let fake = serve(big);
    let reading = read(
        &fake.client,
        &incident(Detection::D014, ObjectKind::Deployment, Some(DEPLOY)),
        &names("web"),
        &[],
    )
    .await;
    assert_eq!(reading.observations.deployment, Read::Failed);
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));
}

#[tokio::test]
async fn the_value_built_under_the_budget_is_the_value_serde_json_parses() {
    let extra = br#"{"s": "plain", "e": "tab\there \"quoted\" \u00e9 \ud83d\ude00 \\",
        "\u006bey": [1, -2, 18446744073709551615, -9223372036854775808, 1.5, -0.0, 1e300, 2E-3],
        "dup": 1, "dup": [true, false, null], "nested": [[[]], {}, {"a": {"b": [{}]}}],
        "big": [{"a": 0}, {"b": 0}, {"c": 0}, {"d": 0}, {"e": 0}, {"f": 0}, {"g": 0}, {"h": 0}],
        "wide": {"k01": 1, "k02": 2, "k03": 3, "k04": 4, "k05": 5, "k06": 6, "k07": 7,
            "k08": 8, "k09": 9, "k10": 10, "k11": 11, "k12": 12, "k13": 13, "k14": 14}}"#;
    let good = serde_json::to_vec(&deployment_object(Some(1), 1, Some(1), None)).unwrap();
    // The deployment's JSON, with `extra` spliced in as written.
    let mut body = good[..good.len() - 1].to_vec();
    body.extend_from_slice(b", \"extra\": ");
    body.extend_from_slice(extra);
    body.push(b'}');
    let expected: Value = serde_json::from_slice(&body).unwrap();
    let Got::Found(value) = get_with(move || bytes_reply(200, body.clone())).await else {
        panic!("not found");
    };
    assert_eq!(value, expected);
}

#[tokio::test]
async fn a_malformed_object_is_a_failed_read() {
    let mut broken = world();
    let mut pod = pod_object(POD, POD_UNDER_NEW, PodState::Healthy, None, "Always");
    pod["spec"]["containers"][0]["imagePullPolicy"] = json!("Sometimes");
    broken.put(pod);
    let fake = serve(broken);
    let reading = read(
        &fake.client,
        &incident(Detection::D001, ObjectKind::Deployment, Some(DEPLOY)),
        &names("web"),
        &[],
    )
    .await;
    assert_eq!(fake.plan(), ["get pods/web-abc"]);
    assert_eq!(reading.observations.pod, Read::Failed);
    assert_eq!(reading.managed_by, Some(ManagedBy::Unknown));
}

#[tokio::test(start_paused = true)]
async fn each_request_times_out() {
    for reply in [(|| Reply::Never) as fn() -> Reply, || {
        Reply::Body(200, FakeBody::Stall)
    }] {
        let start = Instant::now();
        assert!(matches!(get_with(reply).await, Got::Failed));
        assert_eq!(start.elapsed(), REQUEST_TIMEOUT);
    }
    // Under the timeout: read.
    let good = deployment_object(Some(1), 1, Some(1), None);
    let slow = move || {
        Reply::After(
            REQUEST_TIMEOUT - Duration::from_millis(1),
            Box::new(json_reply(&good)),
        )
    };
    assert!(matches!(get_with(slow).await, Got::Found(_)));
}

#[tokio::test(start_paused = true)]
async fn the_deadline_bounds_all_the_requests_of_an_incident() {
    let never = fake(|_, _| Reply::Never);
    let ns = namespace();
    let start = Instant::now();
    let api = Api::new(&never.client.0, &ns, start + INCIDENT_DEADLINE);
    for _ in 0..5 {
        assert!(matches!(
            api.get(Resource::Pods, &name("web-abc")).await,
            Got::Failed
        ));
    }
    assert_eq!(start.elapsed(), INCIDENT_DEADLINE);
    // Three requests of 10 s; the fourth and fifth are never sent.
    assert_eq!(never.seen().len(), 3);

    // Through the reads: every answer 9 s late, and 25 ReplicaSets to list. The Deployment (9 s),
    // two pages (18 s), and the third page is cut at 30 s: the list is unreadable.
    let mut many = world();
    for i in 0..25u8 {
        many.put(replica_set_object(
            &format!("rs-{i:02}"),
            100 + i,
            Some(DEPLOY),
            Some(1),
            (0, 0),
            false,
            "registry.example.com/app:1",
        ));
    }
    let slow = fake(move |path, query| {
        Reply::After(Duration::from_secs(9), Box::new(many.serve(path, query)))
    });
    let start = Instant::now();
    let reading = read(
        &slow.client,
        &incident(Detection::D011, ObjectKind::Deployment, Some(DEPLOY)),
        &names("web"),
        &[],
    )
    .await;
    assert_eq!(start.elapsed(), INCIDENT_DEADLINE);
    assert!(matches!(reading.observations.deployment, Read::Found(_)));
    assert_eq!(reading.observations.replica_sets, Listed::Failed);
    assert_eq!(
        slow.plan(),
        [
            "get deployments/web",
            LIST,
            "list replicasets?limit=10&continue=t10",
            "list replicasets?limit=10&continue=t20"
        ]
    );
}

#[tokio::test]
async fn requests_stay_in_the_incident_namespace() {
    // The same names in another namespace are never asked for.
    let fake = serve(world()).in_namespace("other");
    let mut elsewhere = incident(Detection::D001, ObjectKind::Deployment, Some(DEPLOY));
    elsewhere.namespace = Namespace::new("other").unwrap();
    read(&fake.client, &elsewhere, &names("web"), &[]).await;
    let seen = fake.seen();
    assert_eq!(seen, ["GET /api/v1/namespaces/other/pods/web-abc"]);
}
