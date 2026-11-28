//! The live reads of one incident: the requests that fill the decision core's
//! [`Observations`](crate::decision::Observations) and find the target's `managed_by`
//! (0006 §5, §6 and §11).
//!
//! [`read`] takes one incident, the names it carries and a Kubernetes client, and makes only the
//! reads the incident's row in the core uses, in the core's order: a read the core would not reach,
//! because an earlier one already decides the outcome, is not made. The read plan per detection is
//! in `docs/reference/live-reads.md`; the `tests` module pins it request by request. Nothing runs
//! these reads yet: the binary does not call them, and no release wires them before 0008 is
//! accepted.
//!
//! The contract:
//!
//! - **Permissions.** Only `get` on `pods`, `deployments`, `replicasets`, `jobs`,
//!   `persistentvolumeclaims` and `horizontalpodautoscalers`, and `list` on `replicasets`, in the
//!   incident's namespace (0006 §11). The `list` on `pods` that §11 grants is never needed: the
//!   only Pod R2 can look for is the sample Pod, already read (see `docs/reference/live-reads.md`).
//!   No `watch`, no Events, no write.
//! - **Typed at the boundary.** Every string the cluster returns becomes an enum, a flag, a number
//!   or a validated name before it leaves this module; nothing of the cluster's text is kept,
//!   logged or put in an error (there are no errors: a read that fails is `Failed`).
//! - **Failures.** `404` on a `get` is [`Read::Gone`](crate::decision::Read::Gone). Anything else
//!   that is not a `200` with the object asked for (denied, timed out, too large, malformed,
//!   another object) is `Failed`, as is a read the plan needs but cannot make (a name the incident
//!   does not carry). Each request is sent once: [`read`] takes a [`LiveClient`], which only
//!   [`client`] builds outside this module, without kube's retry layer
//!   (`Config::default_retry = false`, see `docs/reference/live-reads.md`).
//! - **Bounds.** Each request: [`REQUEST_TIMEOUT`], and [`MAX_OBJECT_BYTES`] or [`MAX_PAGE_BYTES`].
//!   Each object's JSON value: [`MAX_VALUE_BYTES`]. Each incident: [`INCIDENT_DEADLINE`] for all
//!   its requests, [`MAX_PAGES`] pages of [`PAGE_SIZE`] objects in a list, [`MAX_WALK_READS`]
//!   owner reads in the GitOps walk. The memory this bounds is in `docs/reference/live-reads.md`.

pub(crate) mod api;
mod gitops;
mod map;
mod template;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::time::Duration;

use kube::Client;
use serde_json::Value;
use tokio::time::Instant;

use crate::decision::{
    ControllerKind, Detection, Incident, Listed, LiveDeployment, LivePod, LiveReplicaSet,
    ManagedBy, ObjectKind, ObjectName, Observations, Progressing, Read, RegardingKind, Uid, shows,
};
use api::{Api, Got, Resource};
pub use gitops::MarkerKey;
use gitops::Meta;
use template::Tracker;

/// Objects per list request (`limit`). With [`MAX_PAGE_BYTES`], a page of ten objects of about
/// 800 KiB of JSON each still fits.
pub const PAGE_SIZE: usize = 10;
/// List requests per list: [`PAGE_SIZE`] × 500 = 5000 objects. A namespace with more ReplicaSets
/// than that is unreadable.
pub const MAX_PAGES: usize = 500;
/// The largest list page read, in bytes: ten ordinary ReplicaSets take some tens of KiB; this
/// holds ten of about 800 KiB, or two at [`MAX_OBJECT_BYTES`]. A larger page fails the list.
pub const MAX_PAGE_BYTES: usize = 8 << 20;
/// The largest object read by `get`, in bytes. etcd stores at most 1.5 MiB per object by default,
/// and the JSON the API server writes adds the field names, which the stored form encodes as
/// numbers; 4 MiB leaves room for that (H1 in `docs/reference/live-reads.md`). A larger object
/// fails its read.
pub const MAX_OBJECT_BYTES: usize = 4 << 20;
/// The heap the JSON value of one object, from a `get` or a list item, may take, as the reads
/// count it (strings, array buffers, the nodes of each object). A value built for it can take 50
/// to 80 times its JSON, an ordinary one a few times; past this, its read fails.
pub const MAX_VALUE_BYTES: usize = 8 << 20;
/// The longest continue token sent back, in bytes.
pub const MAX_CONTINUE_BYTES: usize = 4 << 10;
/// The longest one request may take, from sending it to the last byte of its body.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest all the requests of one incident may take together; a request that would start
/// after it is not sent, and one running at it is cut. So one incident's reads take at most this.
pub const INCIDENT_DEADLINE: Duration = Duration::from_secs(30);
/// The owner reads of the GitOps walk, beyond the objects the plan already read.
pub const MAX_WALK_READS: usize = 4;
/// The containers of one Pod, init containers included. A Pod with more is unreadable.
pub const MAX_CONTAINERS: usize = 256;

/// The names an incident carries for the objects it names (0008 point 1). The core's [`Incident`]
/// holds no text; these are what the reads look the objects up by.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Names {
    /// The incident's object, kausa's top-level owner.
    pub object: ObjectName,
    /// The sample Pod, when the incident carries one.
    pub sample_pod: Option<ObjectName>,
    /// The object `regarding` names, when the incident carries it.
    pub regarding: Option<ObjectName>,
}

/// What the reads of one incident found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Reading {
    /// The observations, for [`decide`](crate::decision::decide).
    pub observations: Observations,
    /// The target's GitOps tool, for [`Guards::managed_by`](crate::decision::Guards).
    pub managed_by: Option<ManagedBy>,
}

/// The Kubernetes client [`read`] takes: one built by [`client`], without kube's retry layer.
///
/// Its field is private, so code outside this module cannot wrap a `kube::Client` built
/// elsewhere: the type is what makes each request be sent once.
#[derive(Clone)]
pub struct LiveClient(Client);

impl LiveClient {
    /// The client inside, for the requests about the record
    /// ([`RecordClient`](crate::record_requests::RecordClient)), which take a [`LiveClient`] for
    /// the same reason [`read`] does.
    pub(crate) fn kube(&self) -> &Client {
        &self.0
    }

    /// The client of a test's fake API server, which has no retry layer. Not in a build without
    /// tests.
    #[cfg(test)]
    pub(crate) fn from_client(client: Client) -> LiveClient {
        LiveClient(client)
    }
}

/// Builds the client [`read`] takes from `config`, with kube's retry layer off: the only way to
/// build a [`LiveClient`] outside this module.
///
/// kube's constructors (`Client::try_default`, `Client::try_from(Config)`) keep
/// `Config::default_retry`, which is `true` by default, and then resend a request answered `429`,
/// `503` or `504` up to 15 times, against an API server that is already throttling. A `Client`
/// does not show whether that layer is there, so [`read`] does not take one: it takes the
/// [`LiveClient`] this function returns. It must run inside a Tokio runtime, as kube's own
/// constructors.
///
/// # Errors
///
/// What `Client::try_from(Config)` returns.
pub fn client(mut config: kube::Config) -> Result<LiveClient, kube::Error> {
    config.default_retry = false;
    Client::try_from(config).map(LiveClient)
}

/// Reads what the incident's row uses, then walks the target's owners for GitOps markers.
///
/// `client` comes from [`client`], the only way to build a [`LiveClient`]: each request is sent
/// once.
///
/// `extra_markers` are label or annotation keys that also mark an object as managed (0006 §6: the
/// chart's list, which can only add markers); an object that carries one is `managed_by: unknown`.
///
/// It never fails: a read that fails is `Failed` in the observations, and the core decides what
/// that means. It takes at most [`INCIDENT_DEADLINE`].
pub async fn read(
    client: &LiveClient,
    incident: &Incident,
    names: &Names,
    extra_markers: &[MarkerKey],
) -> Reading {
    let deadline = Instant::now() + INCIDENT_DEADLINE;
    let mut reader = Reader {
        api: Api::new(&client.0, &incident.namespace, deadline),
        incident,
        names,
        extra: extra_markers,
        live: unread(),
        metas: HashMap::new(),
    };
    let start = reader.plan().await;
    let managed_by = match start {
        Some(uid) => gitops::walk(&reader.api, &reader.metas, uid, extra_markers).await,
        // The target was not read: the walk cannot say it is not managed.
        None => Some(ManagedBy::Unknown),
    };
    Reading {
        observations: reader.live,
        managed_by,
    }
}

/// Observations with nothing read.
fn unread() -> Observations {
    Observations {
        pod: Read::Failed,
        deployment: Read::Failed,
        replica_sets: Listed::Failed,
        replica_set: Read::Failed,
        pods: Listed::Failed,
        template_diffs: Vec::new(),
        job: Read::Failed,
        claim: Read::Failed,
        autoscaler: Read::Failed,
    }
}

/// Which ReplicaSets of the namespace a list keeps.
#[derive(Clone, Copy, Debug)]
enum Keep {
    /// Those a Deployment's UID controls.
    ControlledBy(Uid),
    /// The one with this UID (`D011` with a ReplicaSet owner).
    Itself(Uid),
}

impl Keep {
    fn keeps(self, rs: &LiveReplicaSet) -> bool {
        match self {
            Keep::ControlledBy(uid) => rs.controller_uid == Some(uid),
            Keep::Itself(uid) => rs.uid == uid,
        }
    }
}

struct Reader<'a> {
    api: Api<'a>,
    incident: &'a Incident,
    names: &'a Names,
    extra: &'a [MarkerKey],
    live: Observations,
    /// What the GitOps walk needs of each object read, by UID.
    metas: HashMap<Uid, Meta>,
}

impl Reader<'_> {
    /// Makes the incident's reads and returns the UID of the object the GitOps walk starts from,
    /// when it was read.
    async fn plan(&mut self) -> Option<Uid> {
        use Detection as D;
        match self.incident.detection {
            D::D001
            | D::D002
            | D::D003
            | D::D004
            | D::D005
            | D::D006
            | D::D007
            | D::D009
            | D::D010 => self.pod_detection().await,
            D::D008 => self.d008().await,
            D::D011 => self.d011().await,
            D::D012 => self.d012().await,
            D::D013 => self.d013().await,
            D::D014 => self.d014().await,
        }
    }

    /// A Pod detection: the sample Pod, then the incident's owner when it is a Deployment, as the
    /// core's live check and change since detection read them (`check::pod`, `check::owner`,
    /// `check::change_since_detection`).
    ///
    /// The walk starts from the sample Pod only when the reads tie it to the incident's object as
    /// `check::owner` identifies that object: the Pod has the UID the sample carries, its live
    /// controller is the one kausa saw, and the object, with the UID the incident carries, is the
    /// Pod itself, its controller, or a Deployment read live that controls the Pod's ReplicaSet in
    /// the list. Anything else leaves the walk without a start: `managed_by` is about the
    /// incident's object, and is `unknown` when the reads did not establish it.
    async fn pod_detection(&mut self) -> Option<Uid> {
        let incident = self.incident;
        let sample = incident.sample?;
        let pod = self.read_pod().await?;
        // Another Pod under the same name is not the target: no walk from it.
        if pod.uid != sample.pod_uid {
            return None;
        }
        let start = Some(pod.uid);
        let as_seen = sample.controller.is_none_or(|seen| {
            pod.controller
                .is_some_and(|c| c.kind == seen.kind && c.uid == seen.uid)
        });
        let undo_row = incident.detection.has_rollout_undo();
        // Without its UID the core cannot identify the incident's object: no walk.
        let owner = incident.object.uid?;
        let controller = match incident.object.kind {
            ObjectKind::Deployment => None,
            ObjectKind::Pod => return start.filter(|_| as_seen && pod.uid == owner),
            ObjectKind::ReplicaSet => Some(ControllerKind::ReplicaSet),
            ObjectKind::StatefulSet => Some(ControllerKind::StatefulSet),
            ObjectKind::DaemonSet => Some(ControllerKind::DaemonSet),
            ObjectKind::Job => Some(ControllerKind::Job),
            ObjectKind::CronJob
            | ObjectKind::PersistentVolumeClaim
            | ObjectKind::HorizontalPodAutoscaler
            | ObjectKind::Other => return None,
        };
        if let Some(kind) = controller {
            let tied = pod
                .controller
                .is_some_and(|c| c.kind == kind && c.uid == owner);
            return start.filter(|_| as_seen && tied);
        }
        if !(undo_row || as_seen) {
            return None;
        }
        // Gone, replaced or unreadable: the core stops there, and the walk has no start.
        let deployment = self.read_deployment(owner).await?;
        // The owner check needs the list when the Pod's controller is a ReplicaSet.
        let for_owner = pod
            .controller
            .is_some_and(|c| c.kind == ControllerKind::ReplicaSet);
        // The change since detection runs only once the live check saw the failure, and compares
        // the newest ReplicaSet's UID with the sample's controller, unless the live revision
        // already differs (a change whatever the list holds).
        let shown = shows(&pod, incident.detection);
        let seen_revision = sample
            .controller
            .filter(|c| c.kind == ControllerKind::ReplicaSet)
            .and_then(|c| c.revision.map(|revision| (c.uid, revision)));
        let missing =
            incident.missing.owner_lookup_failed || incident.missing.revision_lookup_failed;
        let change_revision = seen_revision
            .filter(|_| undo_row && shown && !missing)
            .filter(|&(_, revision)| deployment.revision.is_none_or(|live| live == revision));
        // Without the list the Pod is not under a ReplicaSet: not tied to the Deployment.
        if !(for_owner || change_revision.is_some()) {
            return None;
        }
        // The templates matter only to an undo: the change check unchanged (the live revision the
        // sample's) and the sample Pod still under the controller kausa saw.
        let templates = change_revision
            .filter(|&(_, revision)| deployment.revision == Some(revision) && as_seen)
            .is_some();
        self.list_replica_sets(
            Keep::ControlledBy(deployment.uid),
            templates.then_some(deployment.uid),
        )
        .await;
        // The list keeps only the ReplicaSets the Deployment controls.
        let tied = pod
            .controller
            .filter(|c| c.kind == ControllerKind::ReplicaSet)
            .is_some_and(|c| match &self.live.replica_sets {
                Listed::Items(kept) => kept.iter().any(|rs| rs.uid == c.uid),
                _ => false,
            });
        start.filter(|_| as_seen && tied)
    }

    /// `D008`: the Job, by the name `regarding` gives when the incident carries it, else by the
    /// object's name (`check::job`).
    async fn d008(&mut self) -> Option<Uid> {
        let incident = self.incident;
        if incident
            .regarding
            .is_some_and(|r| r.kind != RegardingKind::Job)
        {
            return None;
        }
        let own = incident.object.kind == ObjectKind::Job;
        if own && incident.object.uid.is_none() {
            return None;
        }
        let regarding = incident.regarding.and_then(|r| r.uid);
        // The UIDs the core compares the Job read with (`check::job`): the walk starts from it
        // only when they all match.
        let (name, expected) = match (incident.regarding.is_some(), own) {
            (true, true) => (
                self.names.regarding.clone(),
                [incident.object.uid, regarding],
            ),
            (true, false) => (self.names.regarding.clone(), [regarding, None]),
            (false, true) => (Some(self.names.object.clone()), [incident.object.uid, None]),
            (false, false) => return None,
        };
        let got = self.get(Resource::Jobs, name.as_ref()).await;
        let (read, start) = self.found(got, map::job, expected);
        self.live.job = read;
        start
    }

    /// `D011`: the Deployment owner, then the ReplicaSet `regarding` names, or the owner's
    /// ReplicaSets from the list (`check::replica_failure`).
    async fn d011(&mut self) -> Option<Uid> {
        let incident = self.incident;
        let kind = incident.object.kind;
        if !matches!(kind, ObjectKind::Deployment | ObjectKind::ReplicaSet) {
            return None;
        }
        let owner = incident.object.uid;
        let mut start = None;
        if kind == ObjectKind::Deployment
            && let Some(uid) = owner
        {
            let deployment = self.read_deployment(uid).await?;
            start = Some(deployment.uid);
        }
        match incident.regarding {
            Some(r) if r.kind == RegardingKind::ReplicaSet => {
                let got = self
                    .get(Resource::ReplicaSets, self.names.regarding.clone().as_ref())
                    .await;
                let own = owner.filter(|_| kind == ObjectKind::ReplicaSet);
                let (read, uid) = self.found(got, map::replica_set, [r.uid, own]);
                // With a Deployment owner, the ReplicaSet is the target only under it.
                let controlled = match (&read, kind, owner) {
                    (Read::Found(rs), ObjectKind::Deployment, Some(deployment)) => {
                        rs.controller_uid == Some(deployment)
                    }
                    _ => true,
                };
                self.live.replica_set = read;
                // A ReplicaSet the core cannot establish leaves the walk without a start, not
                // with the Deployment's.
                uid.filter(|_| controlled)
            }
            // The core cannot identify the target (`unconfirmable`): no walk.
            Some(_) => None,
            None => {
                let owner = owner?;
                let keep = match kind {
                    ObjectKind::ReplicaSet => Keep::Itself(owner),
                    _ => Keep::ControlledBy(owner),
                };
                self.list_replica_sets(keep, None).await;
                // The walk starts from the ReplicaSet the core names, the first kept one with
                // `ReplicaFailure`, else from the owner read.
                let Listed::Items(items) = &self.live.replica_sets else {
                    return start;
                };
                let failing = items.iter().find(|rs| rs.replica_failure);
                let itself = items.iter().find(|rs| rs.uid == owner);
                failing.or(itself).map(|rs| rs.uid).or(start)
            }
        }
    }

    /// `D012`: the claim, by the object's name (`check::claim`).
    async fn d012(&mut self) -> Option<Uid> {
        if !self.identifiable(ObjectKind::PersistentVolumeClaim) {
            return None;
        }
        let got = self
            .get(
                Resource::PersistentVolumeClaims,
                Some(&self.names.object.clone()),
            )
            .await;
        let (read, start) = self.found(got, map::claim, [self.incident.object.uid, None]);
        self.live.claim = read;
        start
    }

    /// `D013`: the autoscaler, by the object's name (`check::autoscaler`).
    async fn d013(&mut self) -> Option<Uid> {
        if !self.identifiable(ObjectKind::HorizontalPodAutoscaler) {
            return None;
        }
        let got = self
            .get(
                Resource::HorizontalPodAutoscalers,
                Some(&self.names.object.clone()),
            )
            .await;
        let (read, start) = self.found(got, map::autoscaler, [self.incident.object.uid, None]);
        self.live.autoscaler = read;
        start
    }

    /// `D014`: the Deployment; its ReplicaSets and their templates only when the change since
    /// detection finds it unchanged (`check::deployment`, `check::change_since_detection`).
    async fn d014(&mut self) -> Option<Uid> {
        let incident = self.incident;
        if !self.identifiable(ObjectKind::Deployment) {
            return None;
        }
        let owner = incident.object.uid?;
        let deployment = self.read_deployment(owner).await?;
        let start = Some(deployment.uid);
        let seen = deployment.progressing == Progressing::FalseDeadlineExceeded
            && !deployment.paused
            && deployment
                .observed_generation
                .is_some_and(|observed| observed >= deployment.generation);
        let missing =
            incident.missing.owner_lookup_failed || incident.missing.revision_lookup_failed;
        let unchanged = incident.deployment.is_some_and(|at| {
            deployment.generation == at.generation && deployment.revision == Some(at.revision)
        });
        if seen && !missing && unchanged {
            self.list_replica_sets(Keep::ControlledBy(deployment.uid), Some(deployment.uid))
                .await;
        }
        start
    }

    /// Whether the core can identify the incident's object as `kind` (`check::identify`).
    fn identifiable(&self, kind: ObjectKind) -> bool {
        self.incident.object.kind == kind && self.incident.object.uid.is_some()
    }

    /// Reads the sample Pod; the Pod when it was found.
    async fn read_pod(&mut self) -> Option<LivePod> {
        let got = self
            .get(Resource::Pods, self.names.sample_pod.clone().as_ref())
            .await;
        // The caller compares the Pod's UID with the sample's.
        let (read, _) = self.found(got, map::pod, [None, None]);
        self.live.pod = read;
        match &self.live.pod {
            Read::Found(pod) => Some(pod.clone()),
            _ => None,
        }
    }

    /// Reads the incident's Deployment by the object's name; the Deployment when it was found
    /// with the owner's UID (`check::by_uid`: any other answer stops the core).
    async fn read_deployment(&mut self, owner: Uid) -> Option<LiveDeployment> {
        let got = self
            .get(Resource::Deployments, Some(&self.names.object.clone()))
            .await;
        let (read, _) = self.found(got, map::deployment, [Some(owner), None]);
        self.live.deployment = read;
        match &self.live.deployment {
            Read::Found(d) if d.uid == owner => Some(d.clone()),
            _ => None,
        }
    }

    /// One `get`; `Failed` without a request when the incident does not carry the name.
    async fn get(&self, resource: Resource, name: Option<&ObjectName>) -> Got {
        match name {
            Some(name) => self.api.get(resource, name).await,
            None => Got::Failed,
        }
    }

    /// Maps a `get`'s object, keeps what the walk needs of it, and returns the typed read and the
    /// object's UID when it is every UID of `expected` the incident carries (`check::by_name`): an
    /// object with another UID is read, for the core to compare, but the walk never starts from it.
    fn found<T>(
        &mut self,
        got: Got,
        map: fn(&Value) -> Option<T>,
        expected: [Option<Uid>; 2],
    ) -> (Read<T>, Option<Uid>) {
        match got {
            Got::Found(value) => match (map(&value), gitops::meta(&value, self.extra)) {
                (Some(typed), Some(meta)) => {
                    let uid = meta.uid;
                    self.metas.insert(uid, meta);
                    let established = expected.iter().flatten().all(|&want| want == uid);
                    (Read::Found(typed), established.then_some(uid))
                }
                _ => (Read::Failed, None),
            },
            Got::Gone => (Read::Gone, None),
            Got::Failed => (Read::Failed, None),
        }
    }

    /// Lists the namespace's ReplicaSets page by page and keeps those `keep` selects. With
    /// `templates`, also compares the templates of the newest and the previous ReplicaSets that
    /// Deployment controls, as `rules::rollout` picks them.
    async fn list_replica_sets(&mut self, keep: Keep, templates: Option<Uid>) {
        let mut kept: Vec<LiveReplicaSet> = Vec::new();
        let mut metas: Vec<Meta> = Vec::new();
        let mut tracker = Tracker::default();
        let extra = self.extra;
        let listed = self
            .api
            .list(Resource::ReplicaSets, |mut value| {
                let Some(rs) = map::replica_set(&value) else {
                    return false;
                };
                if !keep.keeps(&rs) {
                    return true;
                }
                let Some(meta) = gitops::meta(&value, extra) else {
                    return false;
                };
                if let (Some(deployment), Some(revision)) = (templates, rs.revision)
                    && rs.controller_uid == Some(deployment)
                {
                    tracker.offer(revision, rs.uid, || take_template(&mut value));
                }
                kept.push(rs);
                metas.push(meta);
                true
            })
            .await;
        if listed.is_err() {
            self.live.replica_sets = Listed::Failed;
            return;
        }
        self.live.template_diffs = tracker.compare().into_iter().collect();
        for meta in metas {
            self.metas.insert(meta.uid, meta);
        }
        self.live.replica_sets = Listed::Items(kept);
    }
}

/// Takes a ReplicaSet's `spec.template` out of its object.
fn take_template(value: &mut Value) -> Option<Value> {
    value.pointer_mut("/spec/template").map(Value::take)
}
