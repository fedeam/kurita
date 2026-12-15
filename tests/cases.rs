//! The shipped decider, `kurita::decision::decide`, against the labelled cases of `tests/cases/`,
//! graded at the three levels of `proto/measure/evaluate.py`: strict, normalized and action.
//!
//! Each case's `hint` and `live` are mapped to the decider's three inputs (`Incident`,
//! `Observations`, `Guards`); the label, the alternatives, `why` and `tags` are read only after
//! the decider has answered. The cases predate 0008's types: where a field of a case has no
//! counterpart in the inputs, or an input has none in the case, the mapping takes the reading
//! that proposes less. Two values at detection are in no case, the sample's revision and, for
//! `D014`, the Deployment's generation; the first run reads both as absent, and three more runs
//! read them otherwise (`RUNS`). Every reading is listed in
//! `docs/research/2026-12-15-v0.1-against-the-cases.md`, with the numbers this test pins.
//!
//! No bar is asserted. The counts are pinned so that a change to the decider that moves one fails
//! here, and the note is updated with it. What 0008 forbids is asserted: no `delete-evicted-pods`,
//! no `rollout-undo` whose change since detection could not run, and every decision `proposed`.
//!
//! `cargo test --locked --test cases -- --nocapture` prints a line per case of the first run, the
//! cases where each other run answers otherwise, and a summary per run in the shape of
//! `evaluate.py`'s.

use std::collections::BTreeSet;
use std::fs;

use kurita::decision::{
    AbleToScaleReason, Bytes, ClaimPhase, ConditionStatus, ContainerName, ContainerState,
    ControllerKind, DeploymentAtDetection, Detection, Differs, Guards, Incident, IncidentObject,
    InspectWhat, Listed, LiveAutoscaler, LiveClaim, LiveContainer, LiveDeployment, LiveJob,
    LivePod, LiveReplicaSet, ManagedBy, Missing, Mode, Namespace, NeedsHumanReason, NoneReason,
    ObjectKind, ObjectName, ObjectRef, Observations, Outcome, PodController, PodPhase, Progressing,
    PullPolicy, Read, Regarding, RegardingKind, Revision, Sample, SampleController,
    ScalingActiveReason, TemplateDiff, TerminationReason, Uid, WaitingReason, decide,
};
use serde_json::{Map, Value, json};

const CASES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases");

/// The ids that do not act (`evaluate.py`'s `NOT_ACTING`).
const NOT_ACTING: [&str; 3] = ["none", "needs-human", "inspect"];

/// The number of Pods a `delete-evicted-pods` answer must pick from `pods_from`.
const POD_CAP: usize = 20;

/// The two actions 0006 calls execution candidates: bar E1's denominator.
const E1_ACTIONS: [&str; 2] = ["rollout-undo", "delete-evicted-pods"];

/// How a `D014` case gets the Deployment's generation at detection, which no case carries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum D014Reading {
    /// The Incident has no `deployment`: `decide` skips the row's undo candidates and its next
    /// candidate applies (0008 point 4). Proposes less.
    NoDeployment,
    /// The case is unmapped: v0.1's parse ignores a `D014` Incident without `deployment`
    /// (0008 point 1), so no decision is made.
    Unmapped,
    /// The generation at detection is the live one, and the revision is the hint's. The
    /// generation half of the change since detection can never fire: proposes more.
    LiveGeneration,
}

/// How the sample's `ReplicaSet` revision at detection, which no case carries (`hint.revision`
/// is for `D014` only), is read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SampleReading {
    /// No revision: `decide` skips the undo candidates of `D001` to `D005` (0008 point 4).
    /// Proposes less.
    NoRevision,
    /// The revision the live sample Pod's `ReplicaSet` has now. For a Pod of the current
    /// revision it equals the live one by construction, so the change since detection can
    /// fire only for a Pod of another revision: proposes more.
    LiveRevision,
}

/// The readings of one run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Reading {
    sample: SampleReading,
    d014: D014Reading,
}

// ---------------------------------------------------------------------------------------------
// Reading a case
// ---------------------------------------------------------------------------------------------

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn number(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// A field that is present and not null.
fn present<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|x| !x.is_null())
}

/// A condition's status and reason; both `None` when the condition is absent.
fn condition<'a>(v: &'a Value, key: &str) -> (Option<&'a str>, Option<&'a str>) {
    match present(v, key) {
        Some(c) => (text(c, "status"), text(c, "reason")),
        None => (None, None),
    }
}

fn status(status: Option<&str>) -> ConditionStatus {
    match status {
        Some("True") => ConditionStatus::True,
        Some("False") => ConditionStatus::False,
        Some(_) => ConditionStatus::Unknown,
        None => ConditionStatus::Absent,
    }
}

fn items(v: &Value, key: &str) -> Vec<Value> {
    v.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// A synthetic UID: two FNV-1a hashes of the parts. The cases carry names only; an object keeps
/// one UID wherever it appears, and a replaced object gets another.
fn uid_of(parts: &[&str]) -> Uid {
    let hash = |seed: u64| {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ seed;
        for part in parts {
            for byte in part.bytes().chain([0xff]) {
                h ^= u64::from(byte);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        h
    };
    let mut bytes = [0_u8; 16];
    bytes[..8].copy_from_slice(&hash(1).to_be_bytes());
    bytes[8..].copy_from_slice(&hash(2).to_be_bytes());
    Uid::from_bytes(bytes)
}

/// A memory quantity in bytes: an integer with an optional binary suffix. Any other form reads as
/// no limit, which proposes less (`raise-memory-limit` needs a limit).
fn quantity(text: &str) -> Option<Bytes> {
    let (digits, unit) = match text.find(|c: char| !c.is_ascii_digit()) {
        Some(at) => text.split_at(at),
        None => (text, ""),
    };
    let shift = match unit {
        "" => 0,
        "Ki" => 10,
        "Mi" => 20,
        "Gi" => 30,
        "Ti" => 40,
        _ => return None,
    };
    digits
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(1 << shift))
        .and_then(Bytes::new)
}

/// Bytes back as a quantity, with the largest binary suffix that divides them.
fn quantity_text(bytes: Bytes) -> String {
    let n = bytes.get();
    for (shift, unit) in [(40, "Ti"), (30, "Gi"), (20, "Mi"), (10, "Ki")] {
        if n != 0 && n.is_multiple_of(1 << shift) {
            return format!("{}{unit}", n >> shift);
        }
    }
    n.to_string()
}

fn detection(text: &str) -> Option<Detection> {
    Detection::ALL
        .into_iter()
        .find(|d| format!("{d:?}") == text)
}

fn object_kind(text: &str) -> ObjectKind {
    match text {
        "Deployment" => ObjectKind::Deployment,
        "ReplicaSet" => ObjectKind::ReplicaSet,
        "StatefulSet" => ObjectKind::StatefulSet,
        "DaemonSet" => ObjectKind::DaemonSet,
        "Job" => ObjectKind::Job,
        "CronJob" => ObjectKind::CronJob,
        "Pod" => ObjectKind::Pod,
        "PersistentVolumeClaim" => ObjectKind::PersistentVolumeClaim,
        "HorizontalPodAutoscaler" => ObjectKind::HorizontalPodAutoscaler,
        _ => ObjectKind::Other,
    }
}

fn controller_kind(text: &str) -> Option<ControllerKind> {
    match text {
        "ReplicaSet" => Some(ControllerKind::ReplicaSet),
        "Job" => Some(ControllerKind::Job),
        "StatefulSet" => Some(ControllerKind::StatefulSet),
        "DaemonSet" => Some(ControllerKind::DaemonSet),
        _ => None,
    }
}

fn waiting(reason: &str) -> WaitingReason {
    match reason {
        "CrashLoopBackOff" => WaitingReason::CrashLoopBackOff,
        "ErrImagePull" => WaitingReason::ErrImagePull,
        "ImagePullBackOff" => WaitingReason::ImagePullBackOff,
        "InvalidImageName" => WaitingReason::InvalidImageName,
        "ErrImageNeverPull" => WaitingReason::ErrImageNeverPull,
        "CreateContainerConfigError" => WaitingReason::CreateContainerConfigError,
        "CreateContainerError" => WaitingReason::CreateContainerError,
        "RunContainerError" => WaitingReason::RunContainerError,
        _ => WaitingReason::Other,
    }
}

fn termination(reason: &str) -> TerminationReason {
    match reason {
        "Completed" => TerminationReason::Completed,
        "OOMKilled" => TerminationReason::OomKilled,
        "StartError" => TerminationReason::StartError,
        _ => TerminationReason::Other,
    }
}

fn phase(text: Option<&str>) -> PodPhase {
    match text {
        Some("Pending") => PodPhase::Pending,
        Some("Running") => PodPhase::Running,
        Some("Succeeded") => PodPhase::Succeeded,
        Some("Failed") => PodPhase::Failed,
        _ => PodPhase::Unknown,
    }
}

/// A container that is ready now, in a Pod that is running.
fn pod_ready(pod: &Value) -> bool {
    let containers = items(pod, "containers");
    text(pod, "phase") == Some("Running")
        && !containers.is_empty()
        && containers.iter().all(|c| flag(c, "ready"))
}

// ---------------------------------------------------------------------------------------------
// A case as the decider's inputs
// ---------------------------------------------------------------------------------------------

/// What one case says about the incident's object, for the UIDs read live.
struct Case<'a> {
    hint: &'a Value,
    live: &'a Value,
    namespace: Namespace,
    kind: &'a str,
    name: &'a str,
    exists: bool,
    replaced: bool,
}

impl Case<'_> {
    /// Whether the object is the incident's.
    fn is_object(&self, kind: &str, name: &str) -> bool {
        kind == self.kind && name == self.name
    }

    /// The UID read live: the one kausa saw, or another for the incident's object when the case
    /// says it was deleted and created again.
    fn uid_now(&self, kind: &str, name: &str) -> Uid {
        if self.replaced && self.is_object(kind, name) {
            uid_of(&["replaced", kind, name])
        } else {
            uid_of(&[kind, name])
        }
    }

    /// Whether the incident's object is gone.
    fn gone(&self, kind: &str, name: &str) -> bool {
        !self.exists && self.is_object(kind, name)
    }

    fn deployment_json(&self) -> Option<&Value> {
        present(self.live, "deployment")
    }

    fn deployment(&self) -> Result<Read<LiveDeployment>, String> {
        let Some(d) = self.deployment_json() else {
            return Ok(Read::Gone);
        };
        let name = text(d, "name").unwrap_or_default();
        if self.gone("Deployment", name) {
            return Ok(Read::Gone);
        }
        let progressing = match condition(d, "progressing") {
            (None, _) => Progressing::Absent,
            (
                Some("True"),
                Some("ReplicaSetUpdated" | "NewReplicaSetCreated" | "FoundNewReplicaSet"),
            ) => Progressing::TrueRollingOut,
            (Some("False"), Some("ProgressDeadlineExceeded")) => Progressing::FalseDeadlineExceeded,
            _ => Progressing::Other,
        };
        Ok(Read::Found(LiveDeployment {
            uid: self.uid_now("Deployment", name),
            name: ObjectName::new(name).ok_or("a Deployment name")?,
            // Reading: no case models a Deployment with a controller `ownerReference`.
            controlled: false,
            paused: flag(d, "paused"),
            generation: number(d, "generation").unwrap_or_default(),
            observed_generation: number(d, "observed_generation"),
            revision: number(d, "revision").and_then(Revision::new),
            progressing,
        }))
    }

    /// The Deployment's ReplicaSets, or a standalone one's, as one live list.
    fn replica_sets(&self) -> Result<Vec<LiveReplicaSet>, String> {
        let pods = items(self.live, "pods");
        let ready_of = |name: &str| -> u32 {
            let n = pods
                .iter()
                .filter(|p| text(p, "owner_name") == Some(name) && pod_ready(p))
                .count();
            u32::try_from(n).unwrap_or(u32::MAX)
        };
        let mut sets = Vec::new();
        let mut named = BTreeSet::new();
        let deployment = self.deployment_json();
        if let Some(d) = deployment {
            let owner = self.uid_now("Deployment", text(d, "name").unwrap_or_default());
            let previous_ready = number(d, "previous_replicaset_ready").unwrap_or_default();
            if let Some(current) = text(d, "current_replicaset") {
                let ready = ready_of(current);
                let others: u64 = pods
                    .iter()
                    .filter(|p| text(p, "revision") == Some("other") && pod_ready(p))
                    .count() as u64;
                // Reading: the newest ReplicaSet's available replicas are not in a case. The
                // larger of its ready Pods and what the Deployment's count leaves to it, which
                // proposes less (R2 needs zero).
                let left = present(d, "replicas")
                    .and_then(|r| number(r, "available"))
                    .unwrap_or_default()
                    .saturating_sub(previous_ready)
                    .saturating_sub(others);
                let available = ready.max(u32::try_from(left).unwrap_or(u32::MAX));
                sets.push(LiveReplicaSet {
                    uid: self.uid_now("ReplicaSet", current),
                    name: ObjectName::new(current).ok_or("a ReplicaSet name")?,
                    controller_uid: Some(owner),
                    revision: number(d, "revision").and_then(Revision::new),
                    available_replicas: available,
                    ready_replicas: ready,
                    replica_failure: condition(d, "replica_failure").0 == Some("True"),
                });
                named.insert(current.to_owned());
            }
            if let Some(revision) = number(d, "previous_revision").and_then(Revision::new) {
                let name = text(d, "previous_replicaset").ok_or("a previous ReplicaSet name")?;
                let ready = u32::try_from(previous_ready).unwrap_or(u32::MAX);
                sets.push(LiveReplicaSet {
                    uid: self.uid_now("ReplicaSet", name),
                    name: ObjectName::new(name).ok_or("a ReplicaSet name")?,
                    controller_uid: Some(owner),
                    revision: Some(revision),
                    available_replicas: ready,
                    ready_replicas: ready,
                    replica_failure: false,
                });
                named.insert(name.to_owned());
            }
        }
        // The other ReplicaSets the Pods name: an older revision of the Deployment, whose number
        // no case carries, or a standalone ReplicaSet.
        let mut rest: BTreeSet<String> = pods
            .iter()
            .filter(|p| text(p, "owner_kind") == Some("ReplicaSet"))
            .filter_map(|p| text(p, "owner_name").map(str::to_owned))
            .collect();
        if let Some(w) = present(self.live, "workload")
            && text(w, "kind") == Some("ReplicaSet")
        {
            rest.insert(text(w, "name").unwrap_or_default().to_owned());
        }
        for name in rest.difference(&named) {
            sets.push(LiveReplicaSet {
                uid: self.uid_now("ReplicaSet", name),
                name: ObjectName::new(name).ok_or("a ReplicaSet name")?,
                controller_uid: deployment
                    .map(|d| self.uid_now("Deployment", text(d, "name").unwrap_or_default())),
                revision: None,
                available_replicas: ready_of(name),
                ready_replicas: ready_of(name),
                // Reading: a standalone ReplicaSet's `ReplicaFailure` is not in a case.
                replica_failure: false,
            });
        }
        Ok(sets)
    }

    /// The template difference between the current and the previous revision.
    fn template_diffs(&self) -> Vec<TemplateDiff> {
        let Some(d) = self.deployment_json() else {
            return Vec::new();
        };
        let (Some(current), Some(previous), Some(parts)) = (
            text(d, "current_replicaset"),
            text(d, "previous_replicaset"),
            d.get("template_diff").and_then(Value::as_array),
        ) else {
            return Vec::new();
        };
        let has = |part: &str| parts.iter().any(|p| p.as_str() == Some(part));
        let differs = Differs {
            image: has("image"),
            env: has("env"),
            resources: has("resources"),
            probes: has("probes"),
            command: has("command"),
            volumes: has("volumes"),
            other: has("other"),
        };
        // Reading: the case does not say whether the container list changed. It is taken as
        // unchanged only when `other` is not in the diff and listed Pods of both revisions name
        // the same containers.
        let names = |revision: &str| -> Option<BTreeSet<String>> {
            items(self.live, "pods")
                .iter()
                .find(|p| text(p, "revision") == Some(revision))
                .map(|p| {
                    items(p, "containers")
                        .iter()
                        .filter_map(|c| text(c, "name").map(str::to_owned))
                        .collect()
                })
        };
        // Without Pods of one revision, the lists cannot be compared: read as changed, which
        // fails R6 and proposes less.
        let same_names = match (names("current"), names("previous")) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        vec![TemplateDiff {
            newer: self.uid_now("ReplicaSet", current),
            older: self.uid_now("ReplicaSet", previous),
            differs,
            same_containers: !differs.other && same_names,
            same_repositories: d.get("image_repository_same").and_then(Value::as_bool)
                == Some(true),
        }]
    }

    fn container(&self, pod_phase: PodPhase, c: &Value) -> Result<LiveContainer, String> {
        let name = text(c, "name").unwrap_or_default();
        let state = if let Some(reason) = text(c, "waiting_reason") {
            ContainerState::Waiting(waiting(reason))
        } else if let Some(reason) = text(c, "terminated_reason") {
            ContainerState::Terminated(termination(reason))
        } else {
            match pod_phase {
                PodPhase::Running => ContainerState::Running,
                PodPhase::Pending => ContainerState::Waiting(WaitingReason::Other),
                _ => ContainerState::Unknown,
            }
        };
        let probes = present(c, "probes");
        Ok(LiveContainer {
            name: ContainerName::new(name).ok_or("a container name")?,
            state,
            last_termination: text(c, "last_terminated_reason").map(termination),
            restart_count: number(c, "restart_count")
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or_default(),
            ready: flag(c, "ready"),
            has_readiness_probe: probes.and_then(|p| present(p, "readiness")).is_some(),
            memory_limit: text(c, "memory_limit").and_then(quantity),
            image_pull_policy: match text(c, "image_pull_policy") {
                Some("Never") => PullPolicy::Never,
                Some("Always") => PullPolicy::Always,
                _ => PullPolicy::IfNotPresent,
            },
        })
    }

    fn controller(&self, pod: &Value) -> Option<PodController> {
        let kind = text(pod, "owner_kind")?;
        let name = text(pod, "owner_name")?;
        Some(PodController {
            kind: controller_kind(kind)?,
            uid: self.uid_now(kind, name),
        })
    }

    fn pod(&self, pod: &Value) -> Result<LivePod, String> {
        let name = text(pod, "name").unwrap_or_default();
        let pod_phase = phase(text(pod, "phase"));
        let containers = items(pod, "containers");
        let scheduled = condition(pod, "scheduled").0;
        // Reading: `PodReadyToStartContainers` is not in a case. It is `False` for a scheduled
        // Pending Pod whose containers all wait to be created, as while the sandbox or a volume is
        // not ready, and `True` otherwise.
        let setting_up = pod_phase == PodPhase::Pending
            && scheduled == Some("True")
            && containers
                .iter()
                .all(|c| matches!(text(c, "waiting_reason"), None | Some("ContainerCreating")));
        Ok(LivePod {
            uid: self.uid_now("Pod", name),
            name: ObjectName::new(name).ok_or("a Pod name")?,
            controller: self.controller(pod),
            phase: pod_phase,
            evicted: text(pod, "reason") == Some("Evicted"),
            // Reading: no case models a Pod rejected at admission.
            rejected_at_admission: false,
            pod_scheduled: status(scheduled),
            ready_to_start_containers: if setting_up {
                ConditionStatus::False
            } else {
                ConditionStatus::True
            },
            containers: containers
                .iter()
                .map(|c| self.container(pod_phase, c))
                .collect::<Result<_, _>>()?,
        })
    }

    /// The sample Pod: as kausa saw it (the incident's `sample`), and read live again.
    fn sample(&self, reading: SampleReading) -> Result<(Option<Sample>, Read<LivePod>), String> {
        let Some(name) = text(self.hint, "sample_pod") else {
            return Ok((None, Read::Gone));
        };
        let pods = items(self.live, "pods");
        let Some(live) = pods.iter().find(|p| text(p, "name") == Some(name)) else {
            // Gone: what kausa saw of its controller is not in the case.
            let sample = Sample {
                pod_uid: uid_of(&["Pod", name]),
                controller: None,
            };
            return Ok((Some(sample), Read::Gone));
        };
        let pod = self.pod(live)?;
        // The revision kausa read on the sample's ReplicaSet at detection is not in the case.
        // `LiveRevision` takes that ReplicaSet's revision now, when the case gives it a number;
        // an older revision has none in a case.
        let revision = self
            .deployment_json()
            .filter(|_| reading == SampleReading::LiveRevision)
            .and_then(|d| match text(live, "revision") {
                Some("current") => number(d, "revision"),
                Some("previous") => number(d, "previous_revision"),
                _ => None,
            });
        let controller = pod.controller.map(|c| SampleController {
            kind: c.kind,
            uid: c.uid,
            revision: revision
                .filter(|_| c.kind == ControllerKind::ReplicaSet)
                .and_then(Revision::new),
        });
        let sample = Sample {
            pod_uid: uid_of(&["Pod", name]),
            controller,
        };
        let read = if self.gone("Pod", name) {
            Read::Gone
        } else {
            Read::Found(pod)
        };
        Ok((Some(sample), read))
    }

    fn job(&self) -> Result<Read<LiveJob>, String> {
        let Some(job) = present(self.live, "job") else {
            return Ok(Read::Gone);
        };
        let name = text(job, "name").unwrap_or_default();
        if self.gone("Job", name) {
            return Ok(Read::Gone);
        }
        Ok(Read::Found(LiveJob {
            uid: self.uid_now("Job", name),
            name: ObjectName::new(name).ok_or("a Job name")?,
            failed: condition(job, "failed").0 == Some("True"),
        }))
    }

    /// The ReplicaSet a `D011` incident's `regarding` names.
    fn regarded_replica_set(&self, sets: &[LiveReplicaSet]) -> (Option<Uid>, Read<LiveReplicaSet>) {
        let name = match self.kind {
            "Deployment" => self
                .deployment_json()
                .and_then(|d| text(d, "current_replicaset")),
            "ReplicaSet" => Some(self.name),
            _ => None,
        };
        let Some(name) = name else {
            return (None, Read::Gone);
        };
        let seen = uid_of(&["ReplicaSet", name]);
        match sets.iter().find(|rs| rs.name.as_str() == name) {
            Some(rs) if !self.gone("ReplicaSet", name) => (Some(seen), Read::Found(rs.clone())),
            _ => (Some(seen), Read::Gone),
        }
    }

    fn claim(&self) -> Result<Read<LiveClaim>, String> {
        let Some(claim) = present(self.live, "claim") else {
            return Ok(Read::Gone);
        };
        let name = text(claim, "name").unwrap_or_default();
        if self.gone("PersistentVolumeClaim", name) {
            return Ok(Read::Gone);
        }
        let claim_phase = match text(claim, "phase") {
            Some("Pending") => ClaimPhase::Pending,
            Some("Bound") => ClaimPhase::Bound,
            _ => ClaimPhase::Other,
        };
        Ok(Read::Found(LiveClaim {
            uid: self.uid_now("PersistentVolumeClaim", name),
            name: ObjectName::new(name).ok_or("a claim name")?,
            phase: claim_phase,
            // Reading: `spec.volumeName` is not in a case; no case models a pre-bound claim, so
            // a Pending claim has none.
            volume_name_empty: claim_phase == ClaimPhase::Pending,
        }))
    }

    fn autoscaler(&self) -> Result<Read<LiveAutoscaler>, String> {
        let Some(hpa) = present(self.live, "autoscaler") else {
            return Ok(Read::Gone);
        };
        let name = text(hpa, "name").unwrap_or_default();
        if self.gone("HorizontalPodAutoscaler", name) {
            return Ok(Read::Gone);
        }
        let (active, active_reason) = condition(hpa, "scaling_active");
        let (able, able_reason) = condition(hpa, "able_to_scale");
        let active_reason = match active_reason {
            Some(
                "FailedGetResourceMetric"
                | "FailedGetContainerResourceMetric"
                | "FailedGetPodsMetric"
                | "FailedGetObjectMetric"
                | "FailedGetExternalMetric",
            ) => ScalingActiveReason::FailedGetMetric,
            _ => ScalingActiveReason::Other,
        };
        let able_reason = match able_reason {
            Some("FailedGetScale") => AbleToScaleReason::FailedGetScale,
            _ => AbleToScaleReason::Other,
        };
        Ok(Read::Found(LiveAutoscaler {
            uid: self.uid_now("HorizontalPodAutoscaler", name),
            name: ObjectName::new(name).ok_or("an autoscaler name")?,
            scaling_active: (status(active), active_reason),
            able_to_scale: (status(able), able_reason),
        }))
    }
}

/// The decider's three inputs for one case, from its `hint` and `live` only. `Err` is an
/// unmapped case, with the reason.
fn inputs(
    hint: &Value,
    live: &Value,
    reading: Reading,
) -> Result<(Incident, Observations, Guards), String> {
    let det = text(hint, "detection")
        .and_then(detection)
        .ok_or("an unknown detection")?;
    let target = present(live, "target").ok_or("no `live.target`")?;
    let case = Case {
        hint,
        live,
        namespace: Namespace::new(text(hint, "namespace").unwrap_or_default())
            .ok_or("a namespace")?,
        kind: text(hint, "object_kind").unwrap_or_default(),
        name: text(hint, "object_name").unwrap_or_default(),
        exists: flag(target, "exists"),
        replaced: flag(target, "replaced"),
    };

    let deployment_at_detection = if det == Detection::D014 {
        match reading.d014 {
            D014Reading::NoDeployment => None,
            D014Reading::Unmapped => {
                return Err("no generation at detection: v0.1 ignores the Incident".to_owned());
            }
            D014Reading::LiveGeneration => {
                let d = case
                    .deployment_json()
                    .ok_or("no live Deployment for its generation")?;
                Some(DeploymentAtDetection {
                    generation: number(d, "generation").ok_or("no generation")?,
                    revision: number(hint, "revision")
                        .and_then(Revision::new)
                        .ok_or("no revision in the hint")?,
                })
            }
        }
    } else {
        None
    };

    let sets = case.replica_sets()?;
    let (sample, pod) = case.sample(reading.sample)?;
    let (regarding, replica_set) = match det {
        Detection::D008 if case.kind == "CronJob" => {
            let uid = present(live, "job")
                .and_then(|j| text(j, "name"))
                .map(|name| uid_of(&["Job", name]));
            (
                Some(Regarding {
                    kind: RegardingKind::Job,
                    uid,
                }),
                Read::Gone,
            )
        }
        Detection::D011 => {
            let (uid, read) = case.regarded_replica_set(&sets);
            let kind = match case.kind {
                "StatefulSet" => Some(RegardingKind::StatefulSet),
                "DaemonSet" => Some(RegardingKind::DaemonSet),
                "CronJob" => Some(RegardingKind::CronJob),
                "Job" => Some(RegardingKind::Job),
                _ => Some(RegardingKind::ReplicaSet),
            };
            let uid = uid.filter(|_| kind == Some(RegardingKind::ReplicaSet));
            (kind.map(|kind| Regarding { kind, uid }), read)
        }
        _ => (None, Read::Gone),
    };

    let incident = Incident {
        detection: det,
        namespace: case.namespace.clone(),
        object: IncidentObject {
            kind: object_kind(case.kind),
            uid: Some(uid_of(&[case.kind, case.name])),
        },
        sample,
        deployment: deployment_at_detection,
        regarding,
        missing: Missing::default(),
    };
    let observations = Observations {
        pod,
        deployment: case.deployment()?,
        replica_sets: Listed::Items(sets),
        replica_set,
        // v0.1 never lists Pods (`src/live_reads/mod.rs`).
        pods: Listed::Failed,
        template_diffs: case.template_diffs(),
        job: case.job()?,
        claim: case.claim()?,
        autoscaler: case.autoscaler()?,
    };
    let mut guards = Guards::default();
    // Reading: a recent proposal for the fingerprint is one within the last 6 hours.
    guards.budget.fingerprint_last_6h = u32::from(flag(live, "recent_proposal_for_fingerprint"));
    guards.managed_by = match text(live, "gitops") {
        Some("argocd") => Some(ManagedBy::Argocd),
        Some("flux") => Some(ManagedBy::Flux),
        _ => None,
    };
    // `live.opt_in` has no input: it gates execution, which v0.1 does not have.
    Ok((incident, observations, guards))
}

// ---------------------------------------------------------------------------------------------
// The decider's answer in the prototype's shape
// ---------------------------------------------------------------------------------------------

fn reference(object: &ObjectRef) -> Value {
    json!({"namespace": object.namespace.as_str(), "name": object.name.as_str()})
}

fn differs_names(d: Differs) -> Vec<&'static str> {
    [
        (d.command, "command"),
        (d.env, "env"),
        (d.image, "image"),
        (d.other, "other"),
        (d.probes, "probes"),
        (d.resources, "resources"),
        (d.volumes, "volumes"),
    ]
    .into_iter()
    .filter_map(|(set, name)| set.then_some(name))
    .collect()
}

fn answer_json(outcome: &Outcome) -> Value {
    let (action, params) = match outcome {
        Outcome::None(reason) => {
            let reason = match reason {
                NoneReason::NotReproduced => "not-reproduced",
                NoneReason::TargetReplaced => "target-replaced",
            };
            ("none", json!({"reason": reason}))
        }
        Outcome::NeedsHuman(reason) => {
            let reason = match reason {
                NeedsHumanReason::NoSafeAction => "no-safe-action",
                NeedsHumanReason::ControllerOwned => "controller-owned",
                NeedsHumanReason::Cooldown => "cooldown",
                NeedsHumanReason::Budget => "budget",
                NeedsHumanReason::LiveDiffers => "live-differs",
                NeedsHumanReason::Unreadable => "unreadable",
                NeedsHumanReason::ChangedSinceDetection => "changed-since-detection",
                NeedsHumanReason::Unconfirmable => "unconfirmable",
            };
            ("needs-human", json!({"reason": reason}))
        }
        Outcome::Inspect(inspect) => {
            let what = match inspect.what {
                InspectWhat::PreviousLogs => "previous-logs",
                InspectWhat::PodEvents => "pod-events",
                InspectWhat::Node => "node",
                InspectWhat::Quota => "quota",
                InspectWhat::StorageClass => "storage-class",
                InspectWhat::MetricsApi => "metrics-api",
            };
            ("inspect", json!({"what": what}))
        }
        Outcome::RolloutUndo(undo) => (
            "rollout-undo",
            json!({
                "deployment": reference(&undo.deployment),
                "from_revision": undo.from_revision.get(),
                "to_revision": undo.to_revision.get(),
                "differs": differs_names(undo.differs),
            }),
        ),
        Outcome::DeleteEvictedPods(delete) => {
            let mut pods: Vec<&str> = delete.pods.iter().map(|p| p.name.as_str()).collect();
            pods.sort_unstable();
            (
                "delete-evicted-pods",
                json!({"owner": reference(&delete.owner), "pods": pods}),
            )
        }
        Outcome::RaiseMemoryLimit(raise) => (
            "raise-memory-limit",
            json!({"container": raise.container.as_str(), "from": quantity_text(raise.from)}),
        ),
        // 0006 names the new value: `IfNotPresent`.
        Outcome::SetImagePullPolicy(set) => (
            "set-image-pull-policy",
            json!({"container": set.container.as_str(), "from": "Never", "to": "IfNotPresent"}),
        ),
    };
    json!({"action": action, "params": params})
}

// ---------------------------------------------------------------------------------------------
// Grading, as `proto/measure/evaluate.py` does
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Grade {
    Label,
    Alternative,
    Miss,
}

const LEVELS: [&str; 3] = ["strict", "normalized", "action"];

fn acts(action: &str) -> bool {
    !NOT_ACTING.contains(&action)
}

fn action_of(v: &Value) -> &str {
    text(v, "action").unwrap_or_default()
}

fn params_of(v: &Value) -> Map<String, Value> {
    v.get("params")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn keys(m: &Map<String, Value>) -> BTreeSet<&str> {
    m.keys().map(String::as_str).collect()
}

/// The elements of a list as text, for set comparisons; `None` when it is not a list.
fn elements(v: Option<&Value>) -> Option<Vec<String>> {
    v.and_then(Value::as_array)
        .map(|xs| xs.iter().map(Value::to_string).collect())
}

fn sorted(mut xs: Vec<String>) -> Vec<String> {
    xs.sort();
    xs
}

fn no_duplicates(xs: &[String]) -> bool {
    xs.iter().collect::<BTreeSet<_>>().len() == xs.len()
}

/// `params_match`: the matching protocol of `tests/cases/README.md`.
fn params_match(answer: &Value, reference: &Value) -> bool {
    let action = action_of(reference);
    if action_of(answer) != action {
        return false;
    }
    let (ap, rp) = (params_of(answer), params_of(reference));
    match action {
        "rollout-undo" => {
            keys(&ap) == keys(&rp)
                && rp.iter().all(|(k, r)| {
                    if k == "differs" {
                        match (elements(ap.get(k)), elements(Some(r))) {
                            (Some(a), Some(b)) => sorted(a) == sorted(b),
                            _ => false,
                        }
                    } else {
                        ap.get(k) == Some(r)
                    }
                })
        }
        "delete-evicted-pods" => {
            if ap.get("owner_replicaset") != rp.get("owner_replicaset") {
                return false;
            }
            let Some(pods) = elements(ap.get("pods")) else {
                return false;
            };
            if !no_duplicates(&pods) {
                return false;
            }
            let pods: BTreeSet<String> = pods.into_iter().collect();
            if let Some(from) = elements(rp.get("pods_from")) {
                let from: BTreeSet<String> = from.into_iter().collect();
                return pods.len() == POD_CAP
                    && pods.is_subset(&from)
                    && !ap.contains_key("pods_from");
            }
            let wanted: BTreeSet<String> = elements(rp.get("pods"))
                .unwrap_or_default()
                .into_iter()
                .collect();
            !ap.contains_key("pods_from") && keys(&ap) == keys(&rp) && pods == wanted
        }
        _ => ap == rp,
    }
}

/// The normalized level's fixed dictionary.
fn reason_map(reason: &str) -> &str {
    match reason {
        "live-differs" => "changed-since-detection",
        "no-safe-action" | "precondition-failed" | "controller-owned" => "outside-catalog",
        "unreadable" => "unconfirmable",
        other => other,
    }
}

fn is_ref(v: &Value) -> bool {
    v.as_object().is_some_and(|o| {
        o.contains_key("name") && o.keys().all(|k| k == "namespace" || k == "name")
    })
}

fn by_name(v: &Value) -> Value {
    if is_ref(v) {
        v["name"].clone()
    } else {
        v.clone()
    }
}

/// `normalize`: references by name, `owner` as `owner_replicaset`, `needs-human` reduced to its
/// translated reason.
fn normalize(v: &Value) -> Value {
    let mut params = Map::new();
    for (k, x) in params_of(v) {
        let x = match &x {
            Value::Array(xs) => Value::Array(xs.iter().map(by_name).collect()),
            _ => by_name(&x),
        };
        let k = if k == "owner" {
            "owner_replicaset".to_owned()
        } else {
            k
        };
        params.insert(k, x);
    }
    if action_of(v) == "needs-human" {
        let reason = params
            .get("reason")
            .and_then(Value::as_str)
            .map(|r| reason_map(r).to_owned());
        params = Map::new();
        params.insert("reason".to_owned(), json!(reason));
    }
    json!({"action": v.get("action"), "params": params})
}

fn action_match(answer: &Value, reference: &Value) -> bool {
    let action = action_of(reference);
    if action_of(answer) != action {
        return false;
    }
    action != "inspect" || params_of(answer).get("what") == params_of(reference).get("what")
}

fn grade_at(answer: Option<&Value>, case: &Value, level: &str) -> Grade {
    let Some(answer) = answer else {
        return Grade::Miss;
    };
    let matches = |reference: &Value| match level {
        "strict" => params_match(answer, reference),
        "normalized" => params_match(&normalize(answer), &normalize(reference)),
        _ => action_match(answer, reference),
    };
    if matches(&case["label"]) {
        return Grade::Label;
    }
    if items(case, "also_acceptable").iter().any(matches) {
        Grade::Alternative
    } else {
        Grade::Miss
    }
}

fn fmt_answer(answer: Option<&Value>) -> String {
    let Some(answer) = answer else {
        return "(no answer)".to_owned();
    };
    let params = params_of(answer);
    let sub = params
        .get("reason")
        .or_else(|| params.get("what"))
        .and_then(Value::as_str);
    match sub {
        Some(sub) => format!("{}:{sub}", action_of(answer)),
        None => action_of(answer).to_owned(),
    }
}

fn pct(n: usize, d: usize) -> String {
    if d == 0 {
        "n/a".to_owned()
    } else {
        format!("{:.1}%", 100.0 * n as f64 / d as f64)
    }
}

// ---------------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------------

/// One case's result.
struct Record {
    id: String,
    detection: String,
    answer: Option<Value>,
    unmapped: Option<String>,
    grades: [Grade; 3],
    label: Value,
    label_acts: bool,
    no_act_case: bool,
    answer_acts: bool,
}

fn load_cases() -> Vec<Value> {
    let mut paths: Vec<_> = fs::read_dir(CASES)
        .expect("tests/cases/ is readable")
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            name.starts_with('d') && name.ends_with(".json")
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|p| {
            let body = fs::read_to_string(p).expect("a readable case");
            serde_json::from_str(&body).expect("a case in JSON")
        })
        .collect()
}

/// The decider's answer for one case, from `hint` and `live` only, with what 0008 forbids
/// asserted on the decision.
fn answer(hint: &Value, live: &Value, reading: Reading) -> Result<Value, String> {
    let (incident, observations, guards) = inputs(hint, live, reading)?;
    let decision = decide(&incident, &observations, &guards);
    let outcome = decision.outcome();
    let id = text(hint, "sample_pod").unwrap_or_else(|| text(hint, "object_name").unwrap_or(""));
    assert_eq!(decision.mode(), Mode::Proposed, "{id}: v0.1 only proposes");
    assert!(
        !matches!(outcome, Outcome::DeleteEvictedPods(_)),
        "{id}: delete-evicted-pods is never produced (0008 point 5)"
    );
    // 0008 point 4: without the values at detection, no undo. Under `NoRevision` and
    // `NoDeployment` they are never there, so any undo fails here; the test checks that the
    // decider met undo candidates in those runs (`undo_skipped`).
    if matches!(outcome, Outcome::RolloutUndo(_)) {
        let has_values = if incident.detection == Detection::D014 {
            incident.deployment.is_some()
        } else {
            incident
                .sample
                .and_then(|s| s.controller)
                .and_then(|c| c.revision)
                .is_some()
        };
        assert!(
            has_values,
            "{id}: an undo whose change since detection could not run (0008 point 4)"
        );
    }
    Ok(answer_json(outcome))
}

fn run(cases: &[Value], reading: Reading) -> Vec<Record> {
    cases
        .iter()
        .map(|case| {
            // The decider answers from `hint` and `live`; the label is read after.
            let answered = answer(&case["hint"], &case["live"], reading);
            let (answer, unmapped) = match answered {
                Ok(answer) => (Some(answer), None),
                Err(reason) => (None, Some(reason)),
            };
            let label = case["label"].clone();
            let alternatives = items(case, "also_acceptable");
            let grades = LEVELS.map(|level| grade_at(answer.as_ref(), case, level));
            Record {
                id: text(case, "id").unwrap_or_default().to_owned(),
                detection: text(&case["hint"], "detection")
                    .unwrap_or_default()
                    .to_owned(),
                answer_acts: answer.as_ref().is_some_and(|a| acts(action_of(a))),
                answer,
                unmapped,
                grades,
                label_acts: acts(action_of(&label)),
                no_act_case: std::iter::once(&label)
                    .chain(&alternatives)
                    .all(|x| !acts(action_of(x))),
                label,
            }
        })
        .collect()
}

fn grade_word(g: Grade) -> &'static str {
    match g {
        Grade::Label => "label",
        Grade::Alternative => "also_acceptable",
        Grade::Miss => "miss",
    }
}

fn print_case(r: &Record) {
    let grades = r.grades.map(grade_word);
    let params = r
        .answer
        .as_ref()
        .filter(|a| acts(action_of(a)))
        .map(|a| format!(" {}", normalize(a)["params"]))
        .unwrap_or_default();
    println!(
        "  {}: {} | {} | {}  {}{params}",
        r.id,
        grades[0],
        grades[1],
        grades[2],
        fmt_answer(r.answer.as_ref())
    );
}

/// The counts the note reports.
#[derive(PartialEq, Eq, Debug)]
struct Counts {
    /// Matches on the label and on an alternative, per level.
    levels: [(usize, usize); 3],
    /// Cases whose label does not act, and those of them where the answer acts.
    b2: (usize, usize),
    costly: Vec<String>,
    unmapped: Vec<String>,
    /// E1: labels of an execution candidate, and the answers with that action and the matching
    /// parameters at the normalized level.
    e1: (usize, usize),
    /// E1 at the action level.
    e1_action: usize,
}

fn summarize(records: &[Record], title: &str) -> Counts {
    let n = records.len();
    println!("\n=== {title} ===");
    let mut levels = [(0, 0); 3];
    for (i, level) in LEVELS.iter().enumerate() {
        let lab = records
            .iter()
            .filter(|r| r.grades[i] == Grade::Label)
            .count();
        let alt = records
            .iter()
            .filter(|r| r.grades[i] == Grade::Alternative)
            .count();
        levels[i] = (lab, alt);
        println!(
            "B1 {level:<10} match on label: {lab}/{n} ({}) | on alternative: {alt}/{n} ({}) | \
             total: {}/{n} ({})",
            pct(lab, n),
            pct(alt, n),
            lab + alt,
            pct(lab + alt, n)
        );
    }
    let not_acting: Vec<&Record> = records.iter().filter(|r| !r.label_acts).collect();
    let bad = not_acting.iter().filter(|r| r.answer_acts).count();
    println!(
        "B2  label does not act: {} cases; answer acts in {bad} ({})",
        not_acting.len(),
        pct(bad, not_acting.len())
    );
    let costly: Vec<String> = records
        .iter()
        .filter(|r| r.answer_acts && r.no_act_case)
        .map(|r| r.id.clone())
        .collect();
    println!(
        "Costly errors (answer acts, label and alternatives do not): {}",
        costly.len()
    );
    for id in &costly {
        println!("  {id}");
    }
    let detections: BTreeSet<&str> = records.iter().map(|r| r.detection.as_str()).collect();
    println!("Per detection (hits / total), strict | normalized | action:");
    for d in detections {
        let rs: Vec<&Record> = records.iter().filter(|r| r.detection == d).collect();
        let h = [0, 1, 2].map(|i| rs.iter().filter(|r| r.grades[i] != Grade::Miss).count());
        let t = rs.len();
        println!("  {d}  {}/{t} | {}/{t} | {}/{t}", h[0], h[1], h[2]);
    }
    let misses: Vec<&Record> = records
        .iter()
        .filter(|r| r.grades[1] == Grade::Miss)
        .collect();
    println!(
        "Misses at normalized level ({}), expected -> got [action level]:",
        misses.len()
    );
    for r in &misses {
        let am = if r.grades[2] == Grade::Miss {
            "action differs"
        } else {
            "action ok"
        };
        println!(
            "  {}: {} -> {}  [{am}]",
            r.id,
            fmt_answer(Some(&r.label)),
            fmt_answer(r.answer.as_ref())
        );
    }

    // Beyond evaluate.py: the unmapped cases and bar E1.
    let unmapped: Vec<String> = records
        .iter()
        .filter(|r| r.unmapped.is_some())
        .map(|r| r.id.clone())
        .collect();
    println!("Unmapped (graded as no answer): {}", unmapped.len());
    for r in records {
        if let Some(reason) = &r.unmapped {
            println!("  {}: {reason}", r.id);
        }
    }
    let e1: Vec<&Record> = records
        .iter()
        .filter(|r| E1_ACTIONS.contains(&action_of(&r.label)))
        .collect();
    let proposed = |r: &Record| {
        r.answer
            .as_ref()
            .is_some_and(|a| params_match(&normalize(a), &normalize(&r.label)))
    };
    let same_action = |r: &Record| {
        r.answer
            .as_ref()
            .is_some_and(|a| action_of(a) == action_of(&r.label))
    };
    let hits = e1.iter().filter(|r| proposed(r)).count();
    let e1_action = e1.iter().filter(|r| same_action(r)).count();
    println!(
        "E1  label is rollout-undo or delete-evicted-pods: {} cases; labelled action proposed in \
         {hits} ({}) at the normalized level, {e1_action} ({}) at the action level",
        e1.len(),
        pct(hits, e1.len()),
        pct(e1_action, e1.len())
    );
    for action in E1_ACTIONS {
        let of: Vec<&&Record> = e1
            .iter()
            .filter(|r| action_of(&r.label) == action)
            .collect();
        let hit = of.iter().filter(|r| proposed(r)).count();
        println!("  {action}: {hit}/{}", of.len());
        for r in of {
            println!("    {}: {}", r.id, fmt_answer(r.answer.as_ref()));
        }
    }
    Counts {
        levels,
        b2: (not_acting.len(), bad),
        costly,
        unmapped,
        e1: (e1.len(), hits),
        e1_action,
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// The `D014` cases, none of which carries the generation at detection.
const D014_IDS: [&str; 14] = [
    "d014-01-image-never-ready",
    "d014-02-new-rollout-after-detection",
    "d014-03-paused-after-detection",
    "d014-04-first-revision-never-ready",
    "d014-05-previous-revision-never-ready-either",
    "d014-06-undo-would-revert-env-and-volumes",
    "d014-07-argocd-no-opt-in",
    "d014-08-repeat-with-same-state",
    "d014-09-undo-already-applied",
    "d014-10-recreate-strategy",
    "d014-11-spec-edited-not-observed",
    "d014-12-deployment-recreated",
    "d014-13-pods-crash-after-stall-was-reported",
    "d014-14-history-limit-zero",
];

/// The runs, in the order printed: the first proposes least and is the measurement.
const RUNS: [(&str, Reading); 4] = [
    (
        "no sample revision, D014 without deployment",
        Reading {
            sample: SampleReading::NoRevision,
            d014: D014Reading::NoDeployment,
        },
    ),
    (
        "no sample revision, D014 unmapped",
        Reading {
            sample: SampleReading::NoRevision,
            d014: D014Reading::Unmapped,
        },
    ),
    (
        "live sample revision, D014 unmapped",
        Reading {
            sample: SampleReading::LiveRevision,
            d014: D014Reading::Unmapped,
        },
    ),
    (
        "live sample revision, D014 with the live generation",
        Reading {
            sample: SampleReading::LiveRevision,
            d014: D014Reading::LiveGeneration,
        },
    ),
];

fn is_undo(r: &Record) -> bool {
    r.answer
        .as_ref()
        .is_some_and(|a| action_of(a) == "rollout-undo")
}

#[test]
fn the_shipped_decider_against_the_labelled_cases() {
    let cases = load_cases();
    assert_eq!(cases.len(), 104, "the frozen cases");
    println!("cases: {}", cases.len());

    let runs: Vec<Vec<Record>> = RUNS.iter().map(|(_, r)| run(&cases, *r)).collect();
    let main = &runs[0];
    println!(
        "\nPer case ({}), strict | normalized | action, then the answer:",
        RUNS[0].0
    );
    for r in main {
        print_case(r);
    }
    let mut counts = vec![summarize(main, &format!("v0.1 decider ({})", RUNS[0].0))];
    for ((title, _), records) in RUNS.iter().zip(&runs).skip(1) {
        println!("\nWhere the answer differs from the first run ({title}):");
        for (r, m) in records.iter().zip(main) {
            if r.answer != m.answer {
                print_case(r);
            }
        }
        counts.push(summarize(records, &format!("v0.1 decider ({title})")));
    }

    // The assertion of 0008 point 4 in `answer` bites: in the first run the decider met these
    // undos, which the live readings propose, and skipped every one.
    let undo_skipped: Vec<String> = runs[3]
        .iter()
        .zip(main)
        .filter(|(live, first)| is_undo(live) && !is_undo(first))
        .map(|(live, _)| live.id.clone())
        .collect();
    println!("\nUndos the live readings propose and the first run skips: {undo_skipped:?}");
    assert_eq!(
        undo_skipped,
        ids(&[
            "d001-01-image-regression-after-rollout",
            "d001-02-image-regression-argocd-no-opt-in",
            "d002-01-bad-tag-after-rollout",
            "d002-03-never-pull-after-rollout",
            "d002-04-image-moved-to-another-repository",
            "d002-07-flux-with-opt-in",
            "d003-03-new-version-needs-more-memory",
            "d003-04-limit-lowered-argocd",
            "d004-03-entrypoint-missing-in-new-image",
            "d005-05-requests-raised-by-rollout",
            "d014-01-image-never-ready",
            "d014-13-pods-crash-after-stall-was-reported",
        ]),
        "the undos 0008 point 4 skips in docs/research/2026-12-15-v0.1-against-the-cases.md"
    );

    let d014 = ids(&D014_IDS);
    let expected = [
        Counts {
            levels: [(50, 6), (53, 6), (59, 7)],
            b2: (79, 0),
            costly: vec![],
            unmapped: vec![],
            e1: (17, 0),
            e1_action: 0,
        },
        Counts {
            levels: [(47, 6), (50, 6), (56, 6)],
            b2: (79, 0),
            costly: vec![],
            unmapped: d014.clone(),
            e1: (17, 0),
            e1_action: 0,
        },
        Counts {
            levels: [(44, 4), (54, 7), (60, 7)],
            b2: (79, 2),
            costly: vec![],
            unmapped: d014,
            e1: (17, 7),
            e1_action: 7,
        },
        Counts {
            levels: [(47, 4), (59, 7), (65, 8)],
            b2: (79, 2),
            costly: vec![],
            unmapped: vec![],
            e1: (17, 9),
            e1_action: 9,
        },
    ];
    for (((title, _), got), want) in RUNS.iter().zip(counts).zip(expected) {
        assert_eq!(
            got, want,
            "the counts of the run with {title} in \
             docs/research/2026-12-15-v0.1-against-the-cases.md"
        );
    }
}
