//! The mapping from a decision to the create body.

use super::schema::{fits, schema};
use super::*;
use crate::decision::{
    DeleteEvictedPods, Inspect, InspectWhat, MAX_EVICTED_PODS, ManagedBy, NeedsHumanReason,
    NoneReason, ObjectRef, Outcome, PodRef, PreconditionId, Preconditions, PullPolicyFrom,
    RaiseMemoryLimit, RolloutUndo, SetImagePullPolicy, TargetKind,
};

/// The records 0006 §4 and 0008 point 5 allow besides `none` and `needs-human`, which every
/// detection allows: (detection, action, `inspect.what`). Written by hand, independently of
/// [`Rule`]: `delete-evicted-pods` is allowed for no detection, and `D009` proposes nothing.
const ALLOWED: &[(&str, &str, Option<&str>)] = &[
    ("D001", "rollout-undo", None),
    ("D001", "inspect", Some("previous-logs")),
    ("D002", "rollout-undo", None),
    ("D002", "set-image-pull-policy", None),
    ("D002", "inspect", Some("pod-events")),
    ("D003", "rollout-undo", None),
    ("D003", "raise-memory-limit", None),
    ("D003", "inspect", Some("node")),
    ("D004", "rollout-undo", None),
    ("D004", "inspect", Some("pod-events")),
    ("D005", "rollout-undo", None),
    ("D005", "inspect", Some("pod-events")),
    ("D006", "inspect", Some("pod-events")),
    ("D007", "inspect", Some("pod-events")),
    ("D008", "inspect", Some("previous-logs")),
    ("D010", "inspect", Some("node")),
    ("D011", "inspect", Some("quota")),
    ("D012", "inspect", Some("storage-class")),
    ("D013", "inspect", Some("metrics-api")),
    ("D014", "rollout-undo", None),
];

const WHAT: [InspectWhat; 6] = [
    InspectWhat::PreviousLogs,
    InspectWhat::PodEvents,
    InspectWhat::Node,
    InspectWhat::Quota,
    InspectWhat::StorageClass,
    InspectWhat::MetricsApi,
];

/// A decision written by hand: the core's fields are visible inside the crate.
pub(super) fn decision(detection: Detection, outcome: Outcome) -> Decision {
    Decision {
        detection,
        outcome,
        preconditions: Preconditions::default(),
        managed_by: None,
    }
}

pub(super) fn object(kind: TargetKind, namespace: &str, object: &str, uid: Uid) -> ObjectRef {
    ObjectRef {
        kind,
        namespace: ns(namespace),
        name: name(object),
        uid,
    }
}

fn web() -> ObjectRef {
    object(TargetKind::Deployment, "shop", "web", DEPLOYMENT)
}

fn sample_pod() -> ObjectRef {
    object(TargetKind::Pod, "shop", "web-1", POD)
}

fn container() -> ContainerName {
    ContainerName::new("app").expect("a valid container name")
}

fn rollout_undo(from: u64, to: u64) -> Outcome {
    Outcome::RolloutUndo(RolloutUndo {
        deployment: web(),
        from_revision: revision(from),
        to_revision: revision(to),
        differs: Differs {
            image: true,
            env: true,
            ..Differs::default()
        },
    })
}

fn delete_evicted(pods: usize) -> Outcome {
    Outcome::DeleteEvictedPods(DeleteEvictedPods {
        owner: web(),
        pods: (0..pods)
            .map(|i| PodRef {
                name: name(&format!("web-{i}")),
                uid: Uid::from_bytes([i as u8; 16]),
            })
            .collect(),
    })
}

/// One outcome for each action id and `inspect.what`, about the Deployment `shop/web`.
fn outcomes() -> Vec<Outcome> {
    let mut all = vec![
        Outcome::None(NoneReason::NotReproduced),
        Outcome::NeedsHuman(NeedsHumanReason::NoSafeAction),
        rollout_undo(3, 2),
        delete_evicted(1),
        Outcome::RaiseMemoryLimit(RaiseMemoryLimit {
            container: container(),
            from: crate::decision::Bytes::new(128 << 20).expect("a valid size"),
        }),
        Outcome::SetImagePullPolicy(SetImagePullPolicy {
            container: container(),
            from: PullPolicyFrom::Never,
        }),
    ];
    all.extend(WHAT.map(|what| {
        Outcome::Inspect(Inspect {
            what,
            target: sample_pod(),
        })
    }));
    all
}

/// The context of `shop/web`, the Deployment.
fn web_context() -> RecordContext {
    context_with(
        ns("shop"),
        target("apps/v1", "Deployment", "web", Some(DEPLOYMENT)),
        7,
        at(T0),
    )
}

pub(super) fn assert_only_allowed_keys(body: &Value) {
    let keys: Vec<&String> = body.as_object().expect("an object").keys().collect();
    assert_eq!(keys, ["apiVersion", "kind", "metadata", "spec"]);
    let metadata: Vec<&String> = body["metadata"]
        .as_object()
        .expect("an object")
        .keys()
        .collect();
    assert_eq!(metadata, ["name", "namespace"]);
    assert_eq!(body["apiVersion"], API_VERSION);
    assert_eq!(body["kind"], KIND);
    let schema = schema();
    assert_eq!(
        fits(&body["spec"], &schema["properties"]["spec"], "spec"),
        Ok(())
    );
    assert_eq!(check(&body["spec"]), Ok(()));
}

#[test]
fn the_mapping_allows_exactly_the_hand_written_table() {
    let context = web_context();
    for detection in Detection::ALL {
        for outcome in outcomes() {
            let action = Action::of(&outcome).id();
            let what = match &outcome {
                Outcome::Inspect(inspect) => Some(record::inspect_what_id(inspect.what)),
                _ => None,
            };
            let id = record::detection_id(detection);
            let allowed =
                matches!(action, "none" | "needs-human") || ALLOWED.contains(&(id, action, what));
            let result = record(&decision(detection, outcome.clone()), &context);
            match result {
                Ok(body) => {
                    assert!(allowed, "{id} {action} {what:?} was mapped");
                    assert_only_allowed_keys(&body);
                }
                Err(Refused::Rule(_)) => assert!(!allowed, "{id} {action} {what:?} was refused"),
                Err(other) => panic!("{id} {action} {what:?}: {other:?}"),
            }
        }
    }
}

#[test]
fn every_reason_maps_and_none_counts_nowhere() {
    let context = web_context();
    let mut reasons = Vec::new();
    for outcome in [
        Outcome::None(NoneReason::NotReproduced),
        Outcome::None(NoneReason::TargetReplaced),
        Outcome::NeedsHuman(NeedsHumanReason::NoSafeAction),
        Outcome::NeedsHuman(NeedsHumanReason::ControllerOwned),
        Outcome::NeedsHuman(NeedsHumanReason::Cooldown),
        Outcome::NeedsHuman(NeedsHumanReason::Budget),
        Outcome::NeedsHuman(NeedsHumanReason::LiveDiffers),
        Outcome::NeedsHuman(NeedsHumanReason::Unreadable),
        Outcome::NeedsHuman(NeedsHumanReason::ChangedSinceDetection),
        Outcome::NeedsHuman(NeedsHumanReason::Unconfirmable),
    ] {
        assert!(!Action::of(&outcome).spends_budget());
        let body = record(&decision(Detection::D001, outcome), &context).expect("a body");
        assert_only_allowed_keys(&body);
        reasons.push(
            body["spec"]["reason"]
                .as_str()
                .expect("a reason")
                .to_owned(),
        );
    }
    assert_eq!(reasons, Reason::ALL.map(|r| r.id().to_owned()));
}

#[test]
fn the_body_of_a_rollout_undo() {
    let world = World::new(Detection::D001);
    let mut decision = world.decide();
    decision.managed_by = Some(ManagedBy::Argocd);
    let body = record(&decision, &consistent(&world.incident, 0xab, at(T0 + 61))).expect("a body");
    let expected = json!({
        "apiVersion": "kurita.fedeam.com/v1alpha1",
        "kind": "Remediation",
        "metadata": {
            "name": "kurita.00000000000000ab.1795478400",
            "namespace": "shop",
        },
        "spec": {
            "incident": {
                "name": "kausa.00000000000000ab.1795478400",
                "uid": "32323232-3232-3232-3232-323232323232",
                "detection": "D001",
                "fingerprint": "00000000000000ab",
            },
            "target": {
                "apiVersion": "apps/v1",
                "kind": "Deployment",
                "name": "web",
                "uid": "01010101-0101-0101-0101-010101010101",
            },
            "action": "rollout-undo",
            "mode": "proposed",
            "proposedAt": "2026-11-24T00:01:01Z",
            "rolloutUndo": {"fromRevision": 3, "toRevision": 2, "differs": ["image"]},
            "preconditions": [
                {"id": "R1", "held": true},
                {"id": "R2", "held": true},
                {"id": "R3", "held": true},
                {"id": "R4", "held": true},
                {"id": "R5", "held": true},
                {"id": "R6", "held": true},
            ],
            "decider": "table",
            "managedBy": "argocd",
        },
    });
    assert_eq!(body, expected);
}

#[test]
fn every_detections_first_candidate_maps() {
    for detection in Detection::ALL {
        let world = World::new(detection);
        let body = record(&world.decide(), &consistent(&world.incident, 1, at(T0)))
            .unwrap_or_else(|refused| panic!("{detection:?}: {refused:?}"));
        assert_only_allowed_keys(&body);
    }
}

#[test]
fn the_other_blocks_and_a_target_without_uid() {
    let context = web_context();
    let raise = &outcomes()[4];
    let body = record(&decision(Detection::D003, raise.clone()), &context).expect("a body");
    assert_eq!(
        body["spec"]["raiseMemoryLimit"],
        json!({"container": "app", "fromBytes": 134_217_728})
    );
    let set = &outcomes()[5];
    let body = record(&decision(Detection::D002, set.clone()), &context).expect("a body");
    assert_eq!(
        body["spec"]["setImagePullPolicy"],
        json!({"container": "app", "from": "Never"})
    );
    let body = record(&decision(Detection::D001, rollout_undo(9, 4)), &context).expect("a body");
    assert_eq!(
        body["spec"]["rolloutUndo"]["differs"],
        json!(["image", "env"])
    );
    // A target with no UID is written without one; only the acting ids need it.
    let no_uid = context_with(
        ns("shop"),
        target("apps/v1", "Deployment", "web", None),
        7,
        at(T0),
    );
    let inspect = Outcome::Inspect(Inspect {
        what: InspectWhat::PreviousLogs,
        target: sample_pod(),
    });
    let body = record(&decision(Detection::D001, inspect), &no_uid).expect("a body");
    assert!(body["spec"]["target"].get("uid").is_none());
    assert_only_allowed_keys(&body);
}

#[test]
fn every_refusal() {
    let context = web_context();
    let elsewhere = Outcome::Inspect(Inspect {
        what: InspectWhat::PreviousLogs,
        target: object(TargetKind::Pod, "other", "web-1", POD),
    });
    assert_eq!(
        record(&decision(Detection::D001, elsewhere), &context),
        Err(Refused::NamespaceDiffers)
    );
    let mut undo_elsewhere = rollout_undo(3, 2);
    if let Outcome::RolloutUndo(undo) = &mut undo_elsewhere {
        undo.deployment.namespace = ns("other");
    }
    assert_eq!(
        record(&decision(Detection::D001, undo_elsewhere), &context),
        Err(Refused::NamespaceDiffers)
    );

    // The same object as the target with another UID.
    let same_other_uid = Outcome::Inspect(Inspect {
        what: InspectWhat::PreviousLogs,
        target: object(TargetKind::Deployment, "shop", "web", ELSEWHERE),
    });
    assert_eq!(
        record(&decision(Detection::D001, same_other_uid), &context),
        Err(Refused::TargetDiffers)
    );
    // A rollout-undo of another Deployment, by UID and by name.
    let mut other_uid = rollout_undo(3, 2);
    if let Outcome::RolloutUndo(undo) = &mut other_uid {
        undo.deployment.uid = ELSEWHERE;
    }
    assert_eq!(
        record(&decision(Detection::D001, other_uid), &context),
        Err(Refused::TargetDiffers)
    );
    let mut other_name = rollout_undo(3, 2);
    if let Outcome::RolloutUndo(undo) = &mut other_name {
        undo.deployment.name = name("api");
    }
    assert_eq!(
        record(&decision(Detection::D001, other_name), &context),
        Err(Refused::TargetDiffers)
    );
    // An acting id about a target that is not a Deployment of apps/v1.
    for (api_version, kind) in [("batch/v1", "Job"), ("apps/v1beta1", "Deployment")] {
        let not_deployment = context_with(
            ns("shop"),
            target(api_version, kind, "web", Some(DEPLOYMENT)),
            7,
            at(T0),
        );
        for (detection, outcome) in [
            (Detection::D001, rollout_undo(3, 2)),
            (Detection::D003, outcomes()[4].clone()),
            (Detection::D002, outcomes()[5].clone()),
            (Detection::D009, delete_evicted(1)),
        ] {
            assert_eq!(
                record(&decision(detection, outcome), &not_deployment),
                Err(Refused::TargetDiffers),
                "{api_version} {kind}"
            );
        }
    }

    // An acting id with no target UID.
    let no_uid = context_with(
        ns("shop"),
        target("apps/v1", "Deployment", "web", None),
        7,
        at(T0),
    );
    for (detection, outcome) in [
        (Detection::D001, rollout_undo(3, 2)),
        (Detection::D003, outcomes()[4].clone()),
        (Detection::D002, outcomes()[5].clone()),
        (Detection::D009, delete_evicted(1)),
    ] {
        assert_eq!(
            record(&decision(detection, outcome), &no_uid),
            Err(Refused::TargetWithoutUid)
        );
    }

    // More Pods than the schema's maxItems; the core never returns them.
    assert_eq!(
        record(
            &decision(Detection::D009, delete_evicted(MAX_EVICTED_PODS + 1)),
            &context
        ),
        Err(Refused::OutOfBounds)
    );
    // At the bound, the id itself is refused by its rule (0008 point 5).
    assert_eq!(
        record(
            &decision(Detection::D009, delete_evicted(MAX_EVICTED_PODS)),
            &context
        ),
        Err(Refused::Rule(Rule::NoDeleteEvictedPods))
    );

    // Each rule that a decision can reach.
    let node_on_deployment = Outcome::Inspect(Inspect {
        what: InspectWhat::Node,
        target: web(),
    });
    for (detection, outcome, rule) in [
        (
            Detection::D006,
            rollout_undo(3, 2),
            Rule::RolloutUndoDetections,
        ),
        (
            Detection::D001,
            outcomes()[4].clone(),
            Rule::RaiseMemoryLimitDetection,
        ),
        (
            Detection::D001,
            outcomes()[5].clone(),
            Rule::SetImagePullPolicyDetection,
        ),
        (
            Detection::D001,
            outcomes()[9].clone(),
            Rule::InspectWhatByDetection,
        ),
        (Detection::D003, node_on_deployment, Rule::NodeNamesAPod),
        (Detection::D001, rollout_undo(3, 3), Rule::RevisionsDescend),
        (Detection::D001, rollout_undo(2, 3), Rule::RevisionsDescend),
    ] {
        assert_eq!(
            record(&decision(detection, outcome), &context),
            Err(Refused::Rule(rule)),
            "{rule:?}"
        );
    }
}

/// A `spec` that each rule fails first, written by hand: the mirror refuses it with that rule.
#[test]
fn the_mirror_names_each_rule() {
    let world = World::new(Detection::D001);
    let body = record(&world.decide(), &consistent(&world.incident, 1, at(T0))).expect("a body");
    let base = body["spec"].clone();
    let edit = |change: &dyn Fn(&mut Value)| {
        let mut spec = base.clone();
        change(&mut spec);
        check(&spec)
    };
    let remove = |spec: &mut Value, key: &str| {
        spec.as_object_mut().expect("an object").remove(key);
    };
    let inspect =
        json!({"what": "previous-logs", "object": {"kind": "Pod", "name": "p", "uid": "u"}});
    assert_eq!(
        edit(&|s| s["inspect"] = inspect.clone()),
        Err(Rule::InspectBlock)
    );
    assert_eq!(
        edit(&|s| {
            s["action"] = json!("inspect");
            remove(s, "rolloutUndo");
        }),
        Err(Rule::InspectBlock)
    );
    assert_eq!(
        edit(&|s| remove(s, "rolloutUndo")),
        Err(Rule::RolloutUndoBlock)
    );
    assert_eq!(
        edit(&|s| s["deleteEvictedPods"] = json!({})),
        Err(Rule::DeleteEvictedPodsBlock)
    );
    assert_eq!(
        edit(&|s| s["raiseMemoryLimit"] = json!({})),
        Err(Rule::RaiseMemoryLimitBlock)
    );
    assert_eq!(
        edit(&|s| s["setImagePullPolicy"] = json!({})),
        Err(Rule::SetImagePullPolicyBlock)
    );
    assert_eq!(
        edit(&|s| s["reason"] = json!("budget")),
        Err(Rule::ReasonOnlyWithoutProposal)
    );
    let without_proposal = |action: &str, reason: Option<&str>| {
        let mut spec = base.clone();
        remove(&mut spec, "rolloutUndo");
        spec["action"] = json!(action);
        if let Some(reason) = reason {
            spec["reason"] = json!(reason);
        }
        check(&spec)
    };
    assert_eq!(without_proposal("none", None), Err(Rule::NoneReason));
    assert_eq!(
        without_proposal("none", Some("budget")),
        Err(Rule::NoneReason)
    );
    assert_eq!(without_proposal("none", Some("target-replaced")), Ok(()));
    assert_eq!(
        without_proposal("needs-human", None),
        Err(Rule::NeedsHumanReason)
    );
    assert_eq!(
        without_proposal("needs-human", Some("not-reproduced")),
        Err(Rule::NeedsHumanReason)
    );
    assert_eq!(without_proposal("needs-human", Some("cooldown")), Ok(()));
    assert_eq!(
        edit(&|s| s["incident"]["detection"] = json!("D006")),
        Err(Rule::RolloutUndoDetections)
    );
    assert_eq!(
        edit(&|s| {
            remove(s, "rolloutUndo");
            s["action"] = json!("delete-evicted-pods");
            s["deleteEvictedPods"] = json!({});
        }),
        Err(Rule::NoDeleteEvictedPods)
    );
    assert_eq!(
        edit(&|s| {
            remove(s, "rolloutUndo");
            s["action"] = json!("raise-memory-limit");
            s["raiseMemoryLimit"] = json!({});
        }),
        Err(Rule::RaiseMemoryLimitDetection)
    );
    assert_eq!(
        edit(&|s| {
            remove(s, "rolloutUndo");
            s["action"] = json!("set-image-pull-policy");
            s["setImagePullPolicy"] = json!({});
        }),
        Err(Rule::SetImagePullPolicyDetection)
    );
    let inspecting = |what: &str, kind: &str, detection: &str| {
        let mut spec = base.clone();
        remove(&mut spec, "rolloutUndo");
        spec["action"] = json!("inspect");
        spec["incident"]["detection"] = json!(detection);
        spec["inspect"] = json!({"what": what, "object": {"kind": kind, "name": "p", "uid": "u"}});
        check(&spec)
    };
    assert_eq!(
        inspecting("quota", "Pod", "D001"),
        Err(Rule::InspectWhatByDetection)
    );
    assert_eq!(
        inspecting("unknown", "Pod", "D001"),
        Err(Rule::InspectWhatByDetection)
    );
    assert_eq!(
        inspecting("node", "ReplicaSet", "D010"),
        Err(Rule::NodeNamesAPod)
    );
    assert_eq!(inspecting("node", "Pod", "D010"), Ok(()));
    assert_eq!(inspecting("quota", "ReplicaSet", "D011"), Ok(()));
    assert_eq!(
        edit(&|s| s["rolloutUndo"]["toRevision"] = json!(3)),
        Err(Rule::RevisionsDescend)
    );
    assert_eq!(
        edit(&|s| remove(&mut s["rolloutUndo"], "toRevision")),
        Err(Rule::RevisionsDescend)
    );
    // The transition rule has no old value on a create.
    assert!(Rule::Immutable.holds(&base));
    assert_eq!(check(&base), Ok(()));
}

#[test]
fn the_preconditions_are_written_in_order_with_their_value() {
    let context = web_context();
    let mut d = decision(Detection::D001, rollout_undo(3, 2));
    d.preconditions.record(PreconditionId::R3, false);
    d.preconditions.record(PreconditionId::R1, true);
    let body = record(&d, &context).expect("a body");
    assert_eq!(
        body["spec"]["preconditions"],
        json!([{"id": "R1", "held": true}, {"id": "R3", "held": false}])
    );
}
