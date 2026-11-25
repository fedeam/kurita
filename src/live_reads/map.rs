//! The objects read, as JSON, mapped field by field to the core's types. Each string becomes an
//! enum, a flag or a validated name here; no text of the object is kept.
//!
//! A field the core needs that is missing or of the wrong shape makes the whole object malformed
//! (`None`, a failed read): its UID and name, a Pod's containers' names and pull policies, a
//! Deployment's generation, a count that is not a non-negative 32-bit integer. A field that is
//! optional in the API maps to its documented absence: no condition is [`ConditionStatus::Absent`],
//! no count is 0, no flag is `false`. A string outside the enum's known values maps to the enum's
//! "other" value, never to a known one.

use serde_json::Value;

use super::MAX_CONTAINERS;
use crate::decision::{
    AbleToScaleReason, Bytes, ClaimPhase, ConditionStatus, ContainerName, ContainerState,
    ControllerKind, LiveAutoscaler, LiveClaim, LiveContainer, LiveDeployment, LiveJob, LivePod,
    LiveReplicaSet, MAX_RECORD_INTEGER, ObjectName, PodController, PodPhase, Progressing,
    PullPolicy, Revision, ScalingActiveReason, TerminationReason, Uid, WaitingReason,
};

/// The annotation that carries a Deployment's and a ReplicaSet's revision.
const REVISION: &str = "deployment.kubernetes.io/revision";

/// A Pod.
pub(super) fn pod(value: &Value) -> Option<LivePod> {
    let status = value.get("status");
    let status_text = |key: &str| status.and_then(|s| s.get(key)).and_then(Value::as_str);
    let phase = match optional_str(status, "phase")? {
        Some("Pending") => PodPhase::Pending,
        Some("Running") => PodPhase::Running,
        Some("Succeeded") => PodPhase::Succeeded,
        Some("Failed") => PodPhase::Failed,
        _ => PodPhase::Unknown,
    };
    Some(LivePod {
        uid: uid(value)?,
        name: name(value)?,
        controller: pod_controller(value)?,
        phase,
        evicted: status_text("reason") == Some("Evicted"),
        rejected_at_admission: status_text("message")
            .is_some_and(|m| m.starts_with("Pod was rejected:")),
        pod_scheduled: condition(value, "PodScheduled")?.0,
        ready_to_start_containers: condition(value, "PodReadyToStartContainers")?.0,
        containers: containers(value)?,
    })
}

/// A Deployment.
pub(super) fn deployment(value: &Value) -> Option<LiveDeployment> {
    let progressing = match condition(value, "Progressing")? {
        (ConditionStatus::Absent, _) => Progressing::Absent,
        (
            ConditionStatus::True,
            Some("NewReplicaSetCreated" | "FoundNewReplicaSet" | "ReplicaSetUpdated"),
        ) => Progressing::TrueRollingOut,
        (ConditionStatus::False, Some("ProgressDeadlineExceeded")) => {
            Progressing::FalseDeadlineExceeded
        }
        _ => Progressing::Other,
    };
    let generation = value
        .pointer("/metadata/generation")
        .and_then(Value::as_u64)?;
    let observed_generation = match value.pointer("/status/observedGeneration") {
        None | Some(Value::Null) => None,
        Some(observed) => Some(observed.as_u64()?),
    };
    Some(LiveDeployment {
        uid: uid(value)?,
        name: name(value)?,
        controlled: controller_ref(value)?.is_some(),
        paused: flag(value.get("spec"), "paused")?,
        generation,
        observed_generation,
        revision: revision_of(value)?,
        progressing,
    })
}

/// A ReplicaSet.
pub(super) fn replica_set(value: &Value) -> Option<LiveReplicaSet> {
    let status = value.get("status");
    Some(LiveReplicaSet {
        uid: uid(value)?,
        name: name(value)?,
        controller_uid: controller_ref(value)?.map(|c| c.uid),
        revision: revision_of(value)?,
        available_replicas: count(status, "availableReplicas")?,
        ready_replicas: count(status, "readyReplicas")?,
        replica_failure: condition(value, "ReplicaFailure")?.0 == ConditionStatus::True,
    })
}

/// A Job.
pub(super) fn job(value: &Value) -> Option<LiveJob> {
    Some(LiveJob {
        uid: uid(value)?,
        name: name(value)?,
        failed: condition(value, "Failed")?.0 == ConditionStatus::True,
    })
}

/// A PersistentVolumeClaim.
pub(super) fn claim(value: &Value) -> Option<LiveClaim> {
    let phase = match optional_str(value.get("status"), "phase")? {
        Some("Pending") => ClaimPhase::Pending,
        Some("Bound") => ClaimPhase::Bound,
        _ => ClaimPhase::Other,
    };
    Some(LiveClaim {
        uid: uid(value)?,
        name: name(value)?,
        phase,
        volume_name_empty: optional_str(value.get("spec"), "volumeName")?.is_none_or(str::is_empty),
    })
}

/// A HorizontalPodAutoscaler (`autoscaling/v2`).
pub(super) fn autoscaler(value: &Value) -> Option<LiveAutoscaler> {
    let (active, reason) = condition(value, "ScalingActive")?;
    let scaling_active = (
        active,
        match reason {
            Some(
                "FailedGetResourceMetric"
                | "FailedGetContainerResourceMetric"
                | "FailedGetPodsMetric"
                | "FailedGetObjectMetric"
                | "FailedGetExternalMetric",
            ) => ScalingActiveReason::FailedGetMetric,
            _ => ScalingActiveReason::Other,
        },
    );
    let (able, reason) = condition(value, "AbleToScale")?;
    let able_to_scale = (
        able,
        match reason {
            Some("FailedGetScale") => AbleToScaleReason::FailedGetScale,
            _ => AbleToScaleReason::Other,
        },
    );
    Some(LiveAutoscaler {
        uid: uid(value)?,
        name: name(value)?,
        scaling_active,
        able_to_scale,
    })
}

/// `metadata.uid`.
pub(super) fn uid(value: &Value) -> Option<Uid> {
    value
        .pointer("/metadata/uid")
        .and_then(Value::as_str)
        .and_then(Uid::parse)
}

/// `metadata.name`.
fn name(value: &Value) -> Option<ObjectName> {
    value
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .and_then(ObjectName::new)
}

/// A string field of an object that may be absent: `Some(None)` when absent or `null`, `None`
/// (malformed) when it is not a string.
fn optional_str<'v>(object: Option<&'v Value>, key: &str) -> Option<Option<&'v str>> {
    match object.and_then(|o| o.get(key)) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(text)) => Some(Some(text)),
        Some(_) => None,
    }
}

/// A boolean that may be absent (`false`); `None` when it is not a boolean.
fn flag(object: Option<&Value>, key: &str) -> Option<bool> {
    match object.and_then(|o| o.get(key)) {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => None,
    }
}

/// A count that may be absent (0); `None` when it is not an integer from 0 to `u32::MAX`.
fn count(object: Option<&Value>, key: &str) -> Option<u32> {
    match object.and_then(|o| o.get(key)) {
        None | Some(Value::Null) => Some(0),
        Some(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
    }
}

/// A list that may be absent (empty); `None` when it is not an array.
fn list<'v>(object: Option<&'v Value>, key: &str) -> Option<&'v [Value]> {
    match object.and_then(|o| o.get(key)) {
        None | Some(Value::Null) => Some(&[]),
        Some(Value::Array(items)) => Some(items),
        Some(_) => None,
    }
}

/// The first condition of `kind` in `status.conditions`: its status and its reason, if any.
/// `None` when the conditions are malformed.
fn condition<'v>(value: &'v Value, kind: &str) -> Option<(ConditionStatus, Option<&'v str>)> {
    for item in list(value.get("status"), "conditions")? {
        if item.get("type").and_then(Value::as_str) != Some(kind) {
            continue;
        }
        let status = match item.get("status").and_then(Value::as_str)? {
            "True" => ConditionStatus::True,
            "False" => ConditionStatus::False,
            // `Unknown`, and anything else.
            _ => ConditionStatus::Unknown,
        };
        return Some((status, optional_str(Some(item), "reason")?));
    }
    Some((ConditionStatus::Absent, None))
}

/// An object's controller `ownerReference`: at most one has `controller: true`.
pub(super) struct ControllerRef {
    pub(super) kind: ControllerKind,
    pub(super) uid: Uid,
}

/// `Some(None)` without a controller; `None` when the references are malformed or name two
/// controllers.
fn controller_ref(value: &Value) -> Option<Option<ControllerRef>> {
    let mut found = None;
    for owner in list(value.get("metadata"), "ownerReferences")? {
        if !flag(Some(owner), "controller")? {
            continue;
        }
        if found.is_some() {
            return None;
        }
        let text = |key: &str| owner.get(key).and_then(Value::as_str);
        let kind = match (text("apiVersion"), text("kind")) {
            (Some("apps/v1"), Some("ReplicaSet")) => ControllerKind::ReplicaSet,
            (Some("batch/v1"), Some("Job")) => ControllerKind::Job,
            (Some("apps/v1"), Some("StatefulSet")) => ControllerKind::StatefulSet,
            (Some("apps/v1"), Some("DaemonSet")) => ControllerKind::DaemonSet,
            _ => ControllerKind::Other,
        };
        found = Some(ControllerRef {
            kind,
            uid: text("uid").and_then(Uid::parse)?,
        });
    }
    Some(found)
}

fn pod_controller(value: &Value) -> Option<Option<PodController>> {
    Some(controller_ref(value)?.map(|c| PodController {
        kind: c.kind,
        uid: c.uid,
    }))
}

/// The revision annotation: `Some(None)` when absent or not an integer from 1 to 2^53, as the
/// core reads it; `None` when the annotations are malformed.
fn revision_of(value: &Value) -> Option<Option<Revision>> {
    match value.pointer("/metadata/annotations") {
        None | Some(Value::Null) => Some(None),
        Some(Value::Object(annotations)) => Some(
            annotations
                .get(REVISION)
                .and_then(Value::as_str)
                .and_then(revision),
        ),
        Some(_) => None,
    }
}

/// A decimal revision from 1 to 2^53, else none.
pub(super) fn revision(text: &str) -> Option<Revision> {
    if text.is_empty() || text.len() > 16 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().and_then(Revision::new)
}

/// The Pod's init containers then its containers, each joined by name with its status.
fn containers(value: &Value) -> Option<Vec<LiveContainer>> {
    let spec = value.get("spec");
    let status = value.get("status");
    let init = list(spec, "initContainers")?;
    let main = list(spec, "containers")?;
    if init.len() + main.len() > MAX_CONTAINERS {
        return None;
    }
    let init_status = list(status, "initContainerStatuses")?;
    let main_status = list(status, "containerStatuses")?;
    let mut out = Vec::with_capacity(init.len() + main.len());
    for (specs, statuses) in [(init, init_status), (main, main_status)] {
        for spec in specs {
            out.push(container(spec, statuses)?);
        }
    }
    Some(out)
}

fn container(spec: &Value, statuses: &[Value]) -> Option<LiveContainer> {
    let name_text = spec.get("name").and_then(Value::as_str)?;
    let name = ContainerName::new(name_text)?;
    // The API server defaults the policy, so a Pod read from it always has one.
    let image_pull_policy = match spec.get("imagePullPolicy").and_then(Value::as_str)? {
        "Always" => PullPolicy::Always,
        "IfNotPresent" => PullPolicy::IfNotPresent,
        "Never" => PullPolicy::Never,
        _ => return None,
    };
    let has_readiness_probe = !matches!(spec.get("readinessProbe"), None | Some(Value::Null));
    let memory_limit = match spec.pointer("/resources/limits/memory") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => quantity(text)?,
        Some(_) => return None,
    };
    let status = statuses
        .iter()
        .find(|s| s.get("name").and_then(Value::as_str) == Some(name_text));
    let (state, last_termination, restart_count, ready) = match status {
        None => (ContainerState::Unknown, None, 0, false),
        Some(status) => (
            state(status.get("state"))?,
            last_termination(status.get("lastState"))?,
            count(Some(status), "restartCount")?,
            flag(Some(status), "ready")?,
        ),
    };
    Some(LiveContainer {
        name,
        state,
        last_termination,
        restart_count,
        ready,
        has_readiness_probe,
        memory_limit,
        image_pull_policy,
    })
}

/// A container's `state`: exactly one of `waiting`, `running`, `terminated`, else `Unknown`; two
/// at once is malformed.
fn state(state: Option<&Value>) -> Option<ContainerState> {
    let Some(state) = state.filter(|s| !s.is_null()) else {
        return Some(ContainerState::Unknown);
    };
    let present = |key: &str| state.get(key).filter(|v| !v.is_null());
    let (waiting, running, terminated) = (
        present("waiting"),
        present("running"),
        present("terminated"),
    );
    match (waiting, running, terminated) {
        (None, None, None) => Some(ContainerState::Unknown),
        (Some(w), None, None) => Some(ContainerState::Waiting(waiting_reason(optional_str(
            Some(w),
            "reason",
        )?))),
        (None, Some(_), None) => Some(ContainerState::Running),
        (None, None, Some(t)) => Some(ContainerState::Terminated(termination_reason(
            optional_str(Some(t), "reason")?,
        ))),
        _ => None,
    }
}

/// `lastState.terminated.reason`, when `lastState.terminated` is there.
fn last_termination(last: Option<&Value>) -> Option<Option<TerminationReason>> {
    match last.and_then(|l| l.get("terminated")) {
        None | Some(Value::Null) => Some(None),
        Some(t) => Some(Some(termination_reason(optional_str(Some(t), "reason")?))),
    }
}

fn waiting_reason(reason: Option<&str>) -> WaitingReason {
    match reason {
        Some("CrashLoopBackOff") => WaitingReason::CrashLoopBackOff,
        Some("ErrImagePull") => WaitingReason::ErrImagePull,
        Some("ImagePullBackOff") => WaitingReason::ImagePullBackOff,
        Some("InvalidImageName") => WaitingReason::InvalidImageName,
        Some("ErrImageNeverPull") => WaitingReason::ErrImageNeverPull,
        Some("CreateContainerConfigError") => WaitingReason::CreateContainerConfigError,
        Some("CreateContainerError") => WaitingReason::CreateContainerError,
        Some("RunContainerError") => WaitingReason::RunContainerError,
        _ => WaitingReason::Other,
    }
}

fn termination_reason(reason: Option<&str>) -> TerminationReason {
    match reason {
        None => TerminationReason::Absent,
        Some("Completed") => TerminationReason::Completed,
        Some("OOMKilled") => TerminationReason::OomKilled,
        Some("StartError") => TerminationReason::StartError,
        Some(_) => TerminationReason::Other,
    }
}

/// A memory quantity in bytes, rounded up: `Some(None)` for zero (no limit), `None` when it is
/// malformed, negative, or above 2^53 bytes.
///
/// The grammar is Kubernetes' `resource.Quantity`: a decimal number with an optional fraction,
/// then a binary suffix (`Ki` to `Ei`), a decimal suffix (`n`, `u`, `m`, `k`, `M`, `G`, `T`, `P`,
/// `E`), or a decimal exponent (`e3`, `E-2`). The value is computed exactly in 128-bit integers.
pub(super) fn quantity(text: &str) -> Option<Option<Bytes>> {
    if text.is_empty() || text.len() > 64 {
        return None;
    }
    let text = text.strip_prefix('+').unwrap_or(text);
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, suffix) = text.split_at(end);
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if (whole.is_empty() && fraction.is_empty()) || fraction.contains('.') {
        return None;
    }
    // (binary exponent, decimal exponent) of the suffix.
    let (binary, decimal): (u32, i32) = match suffix {
        "" => (0, 0),
        "Ki" => (10, 0),
        "Mi" => (20, 0),
        "Gi" => (30, 0),
        "Ti" => (40, 0),
        "Pi" => (50, 0),
        "Ei" => (60, 0),
        "n" => (0, -9),
        "u" => (0, -6),
        "m" => (0, -3),
        "k" => (0, 3),
        "M" => (0, 6),
        "G" => (0, 9),
        "T" => (0, 12),
        "P" => (0, 15),
        "E" => (0, 18),
        _ => {
            let exponent = suffix
                .strip_prefix('e')
                .or_else(|| suffix.strip_prefix('E'))?;
            let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            (0, exponent.parse().ok()?)
        }
    };
    // value = digits × 2^binary × 10^(decimal − fraction digits), rounded up.
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        // Zero, whatever the suffix or exponent: `0e999` is zero, not a power that overflows.
        return Some(None);
    }
    if digits.len() > 38 {
        return None;
    }
    let mantissa: u128 = digits.parse().ok()?;
    let scale = decimal - i32::try_from(fraction.len()).ok()?;
    let mut value = mantissa.checked_mul(1u128.checked_shl(binary)?)?;
    if scale >= 0 {
        value = value.checked_mul(10u128.checked_pow(scale.unsigned_abs())?)?;
    } else {
        // Dividing by more than 10^38 leaves at most 1 of any value that fits.
        let divisor = 10u128
            .checked_pow(scale.unsigned_abs())
            .unwrap_or(u128::MAX);
        value = value.div_ceil(divisor);
    }
    if value == 0 {
        return Some(None);
    }
    if value > u128::from(MAX_RECORD_INTEGER) {
        return None;
    }
    Some(Bytes::new(u64::try_from(value).ok()?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const POD_UID: &str = "11111111-1111-4111-8111-111111111111";
    const RS_UID: &str = "22222222-2222-4222-8222-222222222222";

    fn uid_of(text: &str) -> Uid {
        Uid::parse(text).unwrap()
    }

    fn base_pod() -> Value {
        json!({
            "apiVersion": "v1",
            "kind": "Pod",
            "metadata": {
                "name": "web-7d4b9c-abcde",
                "namespace": "shop",
                "uid": POD_UID,
                "ownerReferences": [{
                    "apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "web-7d4b9c",
                    "uid": RS_UID, "controller": true
                }]
            },
            "spec": {
                "initContainers": [{"name": "init", "image": "registry.example.com/init:1", "imagePullPolicy": "IfNotPresent"}],
                "containers": [{
                    "name": "app", "image": "registry.example.com/app:2", "imagePullPolicy": "Always",
                    "readinessProbe": {"httpGet": {"path": "/ready", "port": 8080}},
                    "resources": {"limits": {"memory": "256Mi"}}
                }]
            },
            "status": {
                "phase": "Running",
                "conditions": [
                    {"type": "PodScheduled", "status": "True"},
                    {"type": "PodReadyToStartContainers", "status": "True"}
                ],
                "initContainerStatuses": [{
                    "name": "init", "ready": true, "restartCount": 0,
                    "state": {"terminated": {"reason": "Completed", "exitCode": 0}}
                }],
                "containerStatuses": [{
                    "name": "app", "ready": false, "restartCount": 4,
                    "state": {"waiting": {"reason": "CrashLoopBackOff", "message": "back-off"}},
                    "lastState": {"terminated": {"reason": "OOMKilled", "exitCode": 137}}
                }]
            }
        })
    }

    #[test]
    fn a_pod_maps_every_field() {
        let pod = pod(&base_pod()).unwrap();
        assert_eq!(pod.uid, uid_of(POD_UID));
        assert_eq!(pod.name.as_str(), "web-7d4b9c-abcde");
        assert_eq!(
            pod.controller,
            Some(PodController {
                kind: ControllerKind::ReplicaSet,
                uid: uid_of(RS_UID)
            })
        );
        assert_eq!(pod.phase, PodPhase::Running);
        assert!(!pod.evicted && !pod.rejected_at_admission);
        assert_eq!(pod.pod_scheduled, ConditionStatus::True);
        assert_eq!(pod.ready_to_start_containers, ConditionStatus::True);
        assert_eq!(pod.containers.len(), 2);
        let init = &pod.containers[0];
        assert_eq!(init.name.as_str(), "init");
        assert_eq!(
            init.state,
            ContainerState::Terminated(TerminationReason::Completed)
        );
        assert_eq!(init.image_pull_policy, PullPolicy::IfNotPresent);
        assert!(init.ready && !init.has_readiness_probe);
        assert_eq!(init.memory_limit, None);
        let app = &pod.containers[1];
        assert_eq!(
            app.state,
            ContainerState::Waiting(WaitingReason::CrashLoopBackOff)
        );
        assert_eq!(app.last_termination, Some(TerminationReason::OomKilled));
        assert_eq!(app.restart_count, 4);
        assert!(!app.ready && app.has_readiness_probe);
        assert_eq!(app.memory_limit, Bytes::new(256 << 20));
        assert_eq!(app.image_pull_policy, PullPolicy::Always);
    }

    #[test]
    fn a_pod_without_status_has_absent_values() {
        let mut value = base_pod();
        value.as_object_mut().unwrap().remove("status");
        let pod = pod(&value).unwrap();
        assert_eq!(pod.phase, PodPhase::Unknown);
        assert_eq!(pod.pod_scheduled, ConditionStatus::Absent);
        assert_eq!(pod.ready_to_start_containers, ConditionStatus::Absent);
        for c in &pod.containers {
            assert_eq!(c.state, ContainerState::Unknown);
            assert_eq!(
                (c.last_termination, c.restart_count, c.ready),
                (None, 0, false)
            );
        }
    }

    #[test]
    fn evicted_and_rejected_pods() {
        let mut value = base_pod();
        value["status"]["phase"] = json!("Failed");
        value["status"]["reason"] = json!("Evicted");
        value["status"]["message"] = json!("The node was low on resource: memory.");
        let p = pod(&value).unwrap();
        assert!(p.evicted && !p.rejected_at_admission);
        value["status"]["reason"] = json!("OutOfmemory");
        value["status"]["message"] = json!("Pod was rejected: Node didn't have enough resource");
        let p = pod(&value).unwrap();
        assert!(!p.evicted && p.rejected_at_admission);
        // The prefix only, case and all.
        value["status"]["message"] = json!("pod was rejected: lowercase");
        assert!(!pod(&value).unwrap().rejected_at_admission);
    }

    #[test]
    fn unknown_strings_map_to_the_other_values() {
        let mut value = base_pod();
        value["status"]["phase"] = json!("Exploded");
        value["status"]["conditions"][0]["status"] = json!("Maybe");
        value["status"]["containerStatuses"][0]["state"] =
            json!({"waiting": {"reason": "ContainerCreating"}});
        value["status"]["containerStatuses"][0]["lastState"] =
            json!({"terminated": {"reason": "Error"}});
        let p = pod(&value).unwrap();
        assert_eq!(p.phase, PodPhase::Unknown);
        assert_eq!(p.pod_scheduled, ConditionStatus::Unknown);
        assert_eq!(
            p.containers[1].state,
            ContainerState::Waiting(WaitingReason::Other)
        );
        assert_eq!(
            p.containers[1].last_termination,
            Some(TerminationReason::Other)
        );
    }

    #[test]
    fn container_states() {
        let cases = [
            (json!(null), Some(ContainerState::Unknown)),
            (json!({}), Some(ContainerState::Unknown)),
            (
                json!({"running": {"startedAt": "2026-11-24T00:00:00Z"}}),
                Some(ContainerState::Running),
            ),
            (
                json!({"waiting": {}}),
                Some(ContainerState::Waiting(WaitingReason::Other)),
            ),
            (
                json!({"terminated": {}}),
                Some(ContainerState::Terminated(TerminationReason::Absent)),
            ),
            (
                json!({"terminated": {"reason": ""}}),
                Some(ContainerState::Terminated(TerminationReason::Other)),
            ),
            (
                json!({"terminated": {"reason": "StartError"}}),
                Some(ContainerState::Terminated(TerminationReason::StartError)),
            ),
            (
                json!({"waiting": {"reason": "ErrImageNeverPull"}}),
                Some(ContainerState::Waiting(WaitingReason::ErrImageNeverPull)),
            ),
            // Two states at once, or a reason that is not text: malformed.
            (json!({"waiting": {}, "running": {}}), None),
            (json!({"waiting": {"reason": 7}}), None),
        ];
        for (state_value, expected) in cases {
            assert_eq!(state(Some(&state_value)), expected, "{state_value}");
        }
    }

    #[test]
    fn a_pod_with_a_missing_or_malformed_required_field_is_malformed() {
        let breaks: [fn(&mut Value); 13] = [
            |v| v["metadata"].as_object_mut().unwrap().clear(),
            |v| v["metadata"]["uid"] = json!("not-a-uid"),
            |v| v["metadata"]["name"] = json!("Upper_Case"),
            |v| {
                v["spec"]["containers"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("imagePullPolicy")
                    .map(drop)
                    .unwrap()
            },
            |v| v["spec"]["containers"][0]["imagePullPolicy"] = json!("Sometimes"),
            |v| v["spec"]["containers"][0]["name"] = json!(""),
            |v| v["spec"]["containers"][0]["resources"]["limits"]["memory"] = json!("-1Gi"),
            |v| v["spec"]["containers"][0]["resources"]["limits"]["memory"] = json!(512),
            |v| v["spec"]["containers"] = json!({"name": "app"}),
            |v| v["status"]["conditions"] = json!("PodScheduled"),
            |v| v["status"]["containerStatuses"][0]["restartCount"] = json!(-1),
            |v| v["status"]["containerStatuses"][0]["ready"] = json!("yes"),
            |v| {
                let second = v["metadata"]["ownerReferences"][0].clone();
                v["metadata"]["ownerReferences"]
                    .as_array_mut()
                    .unwrap()
                    .push(second);
            },
        ];
        for (i, broken) in breaks.iter().enumerate() {
            let mut value = base_pod();
            broken(&mut value);
            assert_eq!(pod(&value), None, "break {i}");
        }
    }

    #[test]
    fn too_many_containers_is_malformed() {
        let mut value = base_pod();
        let many: Vec<Value> = (0..MAX_CONTAINERS)
            .map(|i| json!({"name": format!("c{i}"), "imagePullPolicy": "Always"}))
            .collect();
        value["spec"]["containers"] = json!(many);
        assert_eq!(pod(&value), None);
        value["spec"]["initContainers"] = json!([]);
        assert_eq!(pod(&value).unwrap().containers.len(), MAX_CONTAINERS);
    }

    #[test]
    fn controller_kinds() {
        let cases = [
            ("apps/v1", "ReplicaSet", ControllerKind::ReplicaSet),
            ("batch/v1", "Job", ControllerKind::Job),
            ("apps/v1", "StatefulSet", ControllerKind::StatefulSet),
            ("apps/v1", "DaemonSet", ControllerKind::DaemonSet),
            ("apps/v1beta2", "ReplicaSet", ControllerKind::Other),
            ("example.com/v1", "Job", ControllerKind::Other),
        ];
        for (api_version, kind, expected) in cases {
            let mut value = base_pod();
            value["metadata"]["ownerReferences"][0]["apiVersion"] = json!(api_version);
            value["metadata"]["ownerReferences"][0]["kind"] = json!(kind);
            assert_eq!(pod(&value).unwrap().controller.unwrap().kind, expected);
        }
        // An owner that is not the controller is not the controller.
        let mut value = base_pod();
        value["metadata"]["ownerReferences"][0]["controller"] = json!(false);
        assert_eq!(pod(&value).unwrap().controller, None);
    }

    fn base_deployment() -> Value {
        json!({
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "metadata": {
                "name": "web", "namespace": "shop", "uid": RS_UID, "generation": 7,
                "annotations": {"deployment.kubernetes.io/revision": "12"}
            },
            "spec": {"paused": false},
            "status": {
                "observedGeneration": 7,
                "conditions": [{"type": "Progressing", "status": "False", "reason": "ProgressDeadlineExceeded"}]
            }
        })
    }

    #[test]
    fn a_deployment_maps_every_field() {
        let d = deployment(&base_deployment()).unwrap();
        assert_eq!(d.name.as_str(), "web");
        assert!(!d.controlled && !d.paused);
        assert_eq!((d.generation, d.observed_generation), (7, Some(7)));
        assert_eq!(d.revision, Revision::new(12));
        assert_eq!(d.progressing, Progressing::FalseDeadlineExceeded);
    }

    #[test]
    fn progressing_by_status_and_reason() {
        let cases = [
            (json!([]), Progressing::Absent),
            (
                json!([{"type": "Progressing", "status": "True", "reason": "NewReplicaSetCreated"}]),
                Progressing::TrueRollingOut,
            ),
            (
                json!([{"type": "Progressing", "status": "True", "reason": "FoundNewReplicaSet"}]),
                Progressing::TrueRollingOut,
            ),
            (
                json!([{"type": "Progressing", "status": "True", "reason": "ReplicaSetUpdated"}]),
                Progressing::TrueRollingOut,
            ),
            (
                json!([{"type": "Progressing", "status": "True", "reason": "NewReplicaSetAvailable"}]),
                Progressing::Other,
            ),
            (
                json!([{"type": "Progressing", "status": "True", "reason": "ProgressDeadlineExceeded"}]),
                Progressing::Other,
            ),
            (
                json!([{"type": "Progressing", "status": "False", "reason": "ReplicaSetUpdated"}]),
                Progressing::Other,
            ),
            (
                json!([{"type": "Progressing", "status": "Unknown"}]),
                Progressing::Other,
            ),
            (
                json!([{"type": "Available", "status": "False", "reason": "ProgressDeadlineExceeded"}]),
                Progressing::Absent,
            ),
        ];
        for (conditions, expected) in cases {
            let mut value = base_deployment();
            value["status"]["conditions"] = conditions.clone();
            assert_eq!(
                deployment(&value).unwrap().progressing,
                expected,
                "{conditions}"
            );
        }
    }

    #[test]
    fn deployment_absent_and_malformed_fields() {
        let mut value = base_deployment();
        value["metadata"]
            .as_object_mut()
            .unwrap()
            .remove("annotations");
        value["status"]
            .as_object_mut()
            .unwrap()
            .remove("observedGeneration");
        value["spec"].as_object_mut().unwrap().remove("paused");
        value["metadata"]["ownerReferences"] = json!([{
            "apiVersion": "example.com/v1", "kind": "Rollout", "name": "web", "uid": POD_UID, "controller": true
        }]);
        let d = deployment(&value).unwrap();
        assert_eq!(
            (d.revision, d.observed_generation, d.paused),
            (None, None, false)
        );
        assert!(d.controlled);

        let breaks: [fn(&mut Value); 4] = [
            |v| drop(v["metadata"].as_object_mut().unwrap().remove("generation")),
            |v| v["metadata"]["generation"] = json!(-3),
            |v| v["status"]["observedGeneration"] = json!("7"),
            |v| v["spec"]["paused"] = json!("true"),
        ];
        for (i, broken) in breaks.iter().enumerate() {
            let mut value = base_deployment();
            broken(&mut value);
            assert_eq!(deployment(&value), None, "break {i}");
        }
    }

    #[test]
    fn revisions() {
        assert_eq!(revision("1"), Revision::new(1));
        assert_eq!(revision("9007199254740992"), Revision::new(1 << 53));
        for bad in [
            "",
            "0",
            "-1",
            "+1",
            " 1",
            "1.0",
            "0x10",
            "9007199254740993",
            "99999999999999999",
        ] {
            assert_eq!(revision(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_replica_set_maps_every_field() {
        let value = json!({
            "metadata": {
                "name": "web-7d4b9c", "uid": RS_UID,
                "annotations": {"deployment.kubernetes.io/revision": "3"},
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment", "name": "web", "uid": POD_UID, "controller": true}]
            },
            "status": {
                "availableReplicas": 2, "readyReplicas": 3,
                "conditions": [{"type": "ReplicaFailure", "status": "True", "reason": "FailedCreate"}]
            }
        });
        let rs = replica_set(&value).unwrap();
        assert_eq!(rs.controller_uid, Some(uid_of(POD_UID)));
        assert_eq!(rs.revision, Revision::new(3));
        assert_eq!((rs.available_replicas, rs.ready_replicas), (2, 3));
        assert!(rs.replica_failure);

        let bare = json!({"metadata": {"name": "lone", "uid": RS_UID}});
        let rs = replica_set(&bare).unwrap();
        assert_eq!((rs.controller_uid, rs.revision), (None, None));
        assert_eq!(
            (rs.available_replicas, rs.ready_replicas, rs.replica_failure),
            (0, 0, false)
        );

        let mut huge = bare.clone();
        huge["status"] = json!({"availableReplicas": 4294967296u64});
        assert_eq!(replica_set(&huge), None);
        let mut bad_owner = bare;
        bad_owner["metadata"]["ownerReferences"] = json!([{"controller": true, "uid": "x"}]);
        assert_eq!(replica_set(&bad_owner), None);
    }

    #[test]
    fn jobs_claims_and_autoscalers() {
        let job_value = json!({"metadata": {"name": "nightly", "uid": RS_UID},
            "status": {"conditions": [{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]}});
        assert!(job(&job_value).unwrap().failed);
        let running = json!({"metadata": {"name": "nightly", "uid": RS_UID}, "status": {}});
        assert!(!job(&running).unwrap().failed);

        for (phase, volume, expected) in [
            (json!("Pending"), json!(null), (ClaimPhase::Pending, true)),
            (json!("Pending"), json!(""), (ClaimPhase::Pending, true)),
            (json!("Bound"), json!("pv-1"), (ClaimPhase::Bound, false)),
            (json!("Lost"), json!("pv-1"), (ClaimPhase::Other, false)),
            (json!(null), json!(null), (ClaimPhase::Other, true)),
        ] {
            let value = json!({"metadata": {"name": "data", "uid": RS_UID},
                "spec": {"volumeName": volume}, "status": {"phase": phase}});
            let c = claim(&value).unwrap();
            assert_eq!((c.phase, c.volume_name_empty), expected);
        }
        let bad = json!({"metadata": {"name": "data", "uid": RS_UID}, "spec": {"volumeName": 3}});
        assert_eq!(claim(&bad), None);

        let hpa = json!({"metadata": {"name": "web", "uid": RS_UID}, "status": {"conditions": [
            {"type": "AbleToScale", "status": "False", "reason": "FailedGetScale"},
            {"type": "ScalingActive", "status": "False", "reason": "FailedGetExternalMetric"}
        ]}});
        let a = autoscaler(&hpa).unwrap();
        assert_eq!(
            a.scaling_active,
            (ConditionStatus::False, ScalingActiveReason::FailedGetMetric)
        );
        assert_eq!(
            a.able_to_scale,
            (ConditionStatus::False, AbleToScaleReason::FailedGetScale)
        );
        let other = json!({"metadata": {"name": "web", "uid": RS_UID}, "status": {"conditions": [
            {"type": "ScalingActive", "status": "False", "reason": "FailedComputeMetricsReplicas"}
        ]}});
        let a = autoscaler(&other).unwrap();
        assert_eq!(
            a.scaling_active,
            (ConditionStatus::False, ScalingActiveReason::Other)
        );
        assert_eq!(
            a.able_to_scale,
            (ConditionStatus::Absent, AbleToScaleReason::Other)
        );
    }

    #[test]
    fn quantities() {
        let ok = [
            ("1", 1),
            ("128974848", 128_974_848),
            ("129e6", 129_000_000),
            ("129M", 129_000_000),
            ("123Mi", 123 << 20),
            ("1Gi", 1 << 30),
            ("1.5Gi", 3 << 29),
            ("0.5Ki", 512),
            ("1k", 1000),
            ("1500m", 2),
            ("1m", 1),
            ("1n", 1),
            ("+2Ki", 2048),
            ("1E-2", 1),
            ("2e+3", 2000),
            ("8Pi", 1 << 53),
            (".5k", 500),
            ("5.", 5),
        ];
        for (text, bytes) in ok {
            assert_eq!(quantity(text), Some(Bytes::new(bytes)), "{text}");
        }
        assert_eq!(quantity("0"), Some(None));
        assert_eq!(quantity("0Gi"), Some(None));
        assert_eq!(quantity("0.000"), Some(None));
        // A zero mantissa is zero before any power is computed; a non-zero one that overflows is
        // malformed.
        for zero in ["0e999", "0E999", "0.0e999", "0e-999"] {
            assert_eq!(quantity(zero), quantity("0"), "{zero}");
        }
        assert_eq!(quantity("1e999"), None);
        for bad in [
            "",
            "-1",
            "-1Gi",
            "1GB",
            "1gi",
            "Gi",
            ".",
            "1..2",
            "1e",
            "1e1000",
            "8.1Pi",
            "1Ei",
            "1 Gi",
            "0x10",
            "1e-",
            "999999999999999999999999999999999999999999",
        ] {
            assert_eq!(quantity(bad), None, "{bad}");
        }
    }
}
