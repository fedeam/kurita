//! The outcomes each detection may return, transcribed from 0006 §2 and §4, 0007 point 5 and
//! 0008 point 5 (`D009` proposes nothing), by hand and independently of the implementation: each row lists every id in full, with the
//! reason or `what` that identifies it. Nothing here calls the code under test except [`key`],
//! which only names an outcome.

use super::*;

/// The name of an outcome in the table: the id, and its reason or `what`.
pub(super) fn key(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::None(NoneReason::NotReproduced) => "none:not-reproduced",
        Outcome::None(NoneReason::TargetReplaced) => "none:target-replaced",
        Outcome::NeedsHuman(reason) => match reason {
            NeedsHumanReason::NoSafeAction => "needs-human:no-safe-action",
            NeedsHumanReason::ControllerOwned => "needs-human:controller-owned",
            NeedsHumanReason::Cooldown => "needs-human:cooldown",
            NeedsHumanReason::Budget => "needs-human:budget",
            NeedsHumanReason::LiveDiffers => "needs-human:live-differs",
            NeedsHumanReason::Unreadable => "needs-human:unreadable",
            NeedsHumanReason::ChangedSinceDetection => "needs-human:changed-since-detection",
            NeedsHumanReason::Unconfirmable => "needs-human:unconfirmable",
        },
        Outcome::Inspect(inspect) => match inspect.what {
            InspectWhat::PreviousLogs => "inspect:previous-logs",
            InspectWhat::PodEvents => "inspect:pod-events",
            InspectWhat::Node => "inspect:node",
            InspectWhat::Quota => "inspect:quota",
            InspectWhat::StorageClass => "inspect:storage-class",
            InspectWhat::MetricsApi => "inspect:metrics-api",
        },
        Outcome::RolloutUndo(_) => "rollout-undo",
        Outcome::DeleteEvictedPods(_) => "delete-evicted-pods",
        Outcome::RaiseMemoryLimit(_) => "raise-memory-limit",
        Outcome::SetImagePullPolicy(_) => "set-image-pull-policy",
    }
}

/// Every id of the vocabulary that v0.1 can record (0006 §2, without `policy-missing`).
pub(super) const VOCABULARY: [&str; 20] = [
    "none:not-reproduced",
    "none:target-replaced",
    "needs-human:no-safe-action",
    "needs-human:controller-owned",
    "needs-human:cooldown",
    "needs-human:budget",
    "needs-human:live-differs",
    "needs-human:unreadable",
    "needs-human:changed-since-detection",
    "needs-human:unconfirmable",
    "inspect:previous-logs",
    "inspect:pod-events",
    "inspect:node",
    "inspect:quota",
    "inspect:storage-class",
    "inspect:metrics-api",
    "rollout-undo",
    "delete-evicted-pods",
    "raise-memory-limit",
    "set-image-pull-policy",
];

/// The allowed outcomes of each detection.
///
/// Every row: the live check's `none` (both reasons), `needs-human` for `unreadable` and
/// `unconfirmable` (0006 §5), the budget's `cooldown` and `budget` (§9), and the final
/// `no-safe-action` (§4). `live-differs` only where the live check reads a Pod;
/// `changed-since-detection` only on the rows with a `rollout-undo` candidate; `controller-owned`
/// only on `D014`. Then the row's own candidates.
pub(super) const ALLOWED: [(Detection, &[&str]); 14] = [
    (
        Detection::D001,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
            "needs-human:changed-since-detection",
            "rollout-undo",
            "inspect:previous-logs",
        ],
    ),
    (
        Detection::D002,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
            "needs-human:changed-since-detection",
            "rollout-undo",
            "set-image-pull-policy",
            "inspect:pod-events",
        ],
    ),
    (
        Detection::D003,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
            "needs-human:changed-since-detection",
            "rollout-undo",
            "raise-memory-limit",
            "inspect:node",
        ],
    ),
    (
        Detection::D004,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
            "needs-human:changed-since-detection",
            "rollout-undo",
            "inspect:pod-events",
        ],
    ),
    (
        Detection::D005,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
            "needs-human:changed-since-detection",
            "rollout-undo",
            "inspect:pod-events",
        ],
    ),
    (
        Detection::D006,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
            "inspect:pod-events",
        ],
    ),
    (
        Detection::D007,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
            "inspect:pod-events",
        ],
    ),
    (
        Detection::D008,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "inspect:previous-logs",
        ],
    ),
    (
        Detection::D009,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
        ],
    ),
    (
        Detection::D010,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:live-differs",
            "inspect:node",
        ],
    ),
    (
        Detection::D011,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "inspect:quota",
        ],
    ),
    (
        Detection::D012,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "inspect:storage-class",
        ],
    ),
    (
        Detection::D013,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "inspect:metrics-api",
        ],
    ),
    (
        Detection::D014,
        &[
            "none:not-reproduced",
            "none:target-replaced",
            "needs-human:unreadable",
            "needs-human:unconfirmable",
            "needs-human:cooldown",
            "needs-human:budget",
            "needs-human:no-safe-action",
            "needs-human:changed-since-detection",
            "needs-human:controller-owned",
            "rollout-undo",
        ],
    ),
];

/// The rows on which a `rollout-undo` needs R, R5 and R6, so `differs` = {`image`}: `D001` and
/// `D014` (0006 §4) and `D004` (0007 point 5).
pub(super) const UNDO_NEEDS_R5_R6: [Detection; 3] =
    [Detection::D001, Detection::D004, Detection::D014];

/// The kind of object each `inspect` points to (0006 §4).
pub(super) fn inspect_target(detection: Detection) -> TargetKind {
    match detection {
        Detection::D008 => TargetKind::Job,
        Detection::D011 => TargetKind::ReplicaSet,
        Detection::D012 => TargetKind::PersistentVolumeClaim,
        Detection::D013 => TargetKind::HorizontalPodAutoscaler,
        _ => TargetKind::Pod,
    }
}

pub(super) fn allowed(detection: Detection) -> &'static [&'static str] {
    ALLOWED
        .iter()
        .find(|(d, _)| *d == detection)
        .map(|(_, ids)| *ids)
        .expect("every detection has a row")
}

#[test]
fn the_table_has_one_row_per_detection_and_only_vocabulary_ids() {
    for (i, detection) in Detection::ALL.iter().enumerate() {
        assert_eq!(ALLOWED[i].0, *detection);
        let ids = ALLOWED[i].1;
        for id in ids {
            assert!(VOCABULARY.contains(id), "{detection:?}: {id}");
        }
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len(), "{detection:?} lists an id twice");
    }
}

#[test]
fn acting_ids_are_allowed_only_on_their_rows() {
    let rows = |id: &str| -> Vec<Detection> {
        Detection::ALL
            .into_iter()
            .filter(|&d| allowed(d).contains(&id))
            .collect()
    };
    use Detection as D;
    assert_eq!(
        rows("rollout-undo"),
        vec![D::D001, D::D002, D::D003, D::D004, D::D005, D::D014]
    );
    // 0008 point 5: `delete-evicted-pods` stays in the vocabulary, a candidate for no detection.
    assert!(VOCABULARY.contains(&"delete-evicted-pods"));
    assert_eq!(rows("delete-evicted-pods"), Vec::<Detection>::new());
    assert_eq!(rows("raise-memory-limit"), vec![D::D003]);
    assert_eq!(rows("set-image-pull-policy"), vec![D::D002]);
    assert_eq!(rows("needs-human:controller-owned"), vec![D::D014]);
}
