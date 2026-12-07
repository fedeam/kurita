//! The closed vocabularies of the Incident's `spec`, as tables from the text kausa writes to the
//! core's enums. A value outside a table ignores the Incident with
//! [`Reason::Vocabulary`](super::Reason::Vocabulary).

use crate::decision::{ControllerKind, Detection, RegardingKind};

/// `detection` (kausa's ADR 0028, point 2: `D001..D014`).
pub(super) const DETECTIONS: [(&str, Detection); 14] = [
    ("D001", Detection::D001),
    ("D002", Detection::D002),
    ("D003", Detection::D003),
    ("D004", Detection::D004),
    ("D005", Detection::D005),
    ("D006", Detection::D006),
    ("D007", Detection::D007),
    ("D008", Detection::D008),
    ("D009", Detection::D009),
    ("D010", Detection::D010),
    ("D011", Detection::D011),
    ("D012", Detection::D012),
    ("D013", Detection::D013),
    ("D014", Detection::D014),
];

/// `sample.controller.kind` (kausa's ADR 0028, point 2).
pub(super) const CONTROLLER_KINDS: [(&str, ControllerKind); 5] = [
    ("ReplicaSet", ControllerKind::ReplicaSet),
    ("Job", ControllerKind::Job),
    ("StatefulSet", ControllerKind::StatefulSet),
    ("DaemonSet", ControllerKind::DaemonSet),
    ("Other", ControllerKind::Other),
];

/// `regarding.kind` (kausa's ADR 0028, point 2).
pub(super) const REGARDING_KINDS: [(&str, RegardingKind); 7] = [
    ("Job", RegardingKind::Job),
    ("ReplicaSet", RegardingKind::ReplicaSet),
    ("StatefulSet", RegardingKind::StatefulSet),
    ("DaemonSet", RegardingKind::DaemonSet),
    ("CronJob", RegardingKind::CronJob),
    (
        "PersistentVolumeClaim",
        RegardingKind::PersistentVolumeClaim,
    ),
    (
        "HorizontalPodAutoscaler",
        RegardingKind::HorizontalPodAutoscaler,
    ),
];

/// A code of `missing` (kausa's ADR 0028, point 2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum MissingCode {
    /// `owner-lookup-failed`.
    OwnerLookupFailed,
    /// `revision-lookup-failed`.
    RevisionLookupFailed,
}

/// `missing`'s codes.
pub(super) const MISSING_CODES: [(&str, MissingCode); 2] = [
    ("owner-lookup-failed", MissingCode::OwnerLookupFailed),
    ("revision-lookup-failed", MissingCode::RevisionLookupFailed),
];

/// `facts.reason`: the union of the lists compiled in kausa's `src/fact.rs` (`fn reasons`,
/// lines 28-68 at kausa's commit `25e048d`, the same at `62cfcce`), which kausa's ADR 0028 point 2
/// makes the schema's enum. A copy, pinned to those commits: recheck it when kausa ships the
/// Incident. The parse checks the value against this table and keeps none of it.
pub const FACT_REASONS: [&str; 32] = [
    "CrashLoopBackOff",
    "Error",
    "ErrImagePull",
    "ImagePullBackOff",
    "InvalidImageName",
    "ErrImageNeverPull",
    "OOMKilled",
    "CreateContainerConfigError",
    "CreateContainerError",
    "RunContainerError",
    "Unschedulable",
    "SchedulerError",
    "Unhealthy",
    "FailedMount",
    "FailedAttachVolume",
    "BackoffLimitExceeded",
    "DeadlineExceeded",
    "PodFailurePolicy",
    "MaxFailedIndexesExceeded",
    "FailedIndexes",
    "Evicted",
    "FailedCreatePodSandBox",
    "FailedCreate",
    "ProvisioningFailed",
    "FailedGetResourceMetric",
    "FailedGetContainerResourceMetric",
    "FailedGetPodsMetric",
    "FailedGetObjectMetric",
    "FailedGetExternalMetric",
    "FailedComputeMetricsReplicas",
    "FailedGetScale",
    "ProgressDeadlineExceeded",
];

/// The value `text` stands for in `table`.
pub(super) fn lookup<T: Copy>(table: &[(&str, T)], text: &str) -> Option<T> {
    table
        .iter()
        .find(|(id, _)| *id == text)
        .map(|&(_, value)| value)
}
