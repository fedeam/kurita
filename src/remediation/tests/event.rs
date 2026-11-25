//! The `Proposed` Event: the exact bodies, written by hand; no Event without a proposal; the
//! name, the note's bound and its text; the commands' quoting. What the API server and `kubectl`
//! do with the body is not checked here: it waits for a cluster (kind).

use super::super::event::{event_body, fill};
use super::mapping::{decision, object};
use super::random::{MAX_UNIX_FOR_TESTS, Rng, name_length, object_name, random_uid, random_world};
use super::*;
use crate::decision::{
    Bytes, DeleteEvictedPods, Differs, Inspect, InspectWhat, MAX_EVICTED_PODS, ManagedBy,
    NeedsHumanReason, NoneReason, Outcome, PodRef, PreconditionId, PullPolicyFrom,
    RaiseMemoryLimit, RolloutUndo, SetImagePullPolicy, TargetKind,
};

/// 2026-11-24T00:00:05Z, the Event's time in the hand-written bodies.
const EVENT_AT: &str = "2026-11-24T00:00:05Z";

fn event_time() -> Time {
    at(T0 + 5)
}

/// The context of `shop/web`, the Deployment, for fingerprint 7.
fn web_context() -> RecordContext {
    context_with(
        ns("shop"),
        target("apps/v1", "Deployment", "web", Some(DEPLOYMENT)),
        7,
        at(T0),
    )
}

fn container() -> ContainerName {
    ContainerName::new("app").expect("a valid container name")
}

/// The Event of `body`, which must have one.
fn event_of(body: &Value) -> Value {
    proposed_event(body, event_time()).expect("an Event")
}

/// The body around `message` for the Deployment `shop/web` of fingerprint 7, written by hand.
fn web_event(message: &str) -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "Event",
        "metadata": {
            "name": "kurita.0000000000000007.1795478400.proposed",
            "namespace": "shop",
        },
        "involvedObject": {
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "name": "web",
            "namespace": "shop",
            "uid": "01010101-0101-0101-0101-010101010101",
        },
        "reason": "Proposed",
        "message": message,
        "type": "Normal",
        "source": {"component": "kurita"},
        "firstTimestamp": EVENT_AT,
        "lastTimestamp": EVENT_AT,
        "count": 1,
    })
}

/// The record of the reference page's body: an `inspect{node}` of the Pod `web-1`, for `D003`.
fn inspect_example() -> Value {
    let d = decision(
        Detection::D003,
        Outcome::Inspect(Inspect {
            what: InspectWhat::Node,
            target: object(TargetKind::Pod, "shop", "web-1", POD),
        }),
    );
    record(&d, &web_context()).expect("a record")
}

#[test]
fn the_body_of_an_inspect() {
    let body = inspect_example();
    assert_eq!(
        event_of(&body),
        json!({
            "apiVersion": "v1",
            "kind": "Event",
            "metadata": {
                "name": "kurita.0000000000000007.1795478400.proposed",
                "namespace": "shop",
            },
            "involvedObject": {
                "apiVersion": "apps/v1",
                "kind": "Deployment",
                "name": "web",
                "namespace": "shop",
                "uid": "01010101-0101-0101-0101-010101010101",
            },
            "reason": "Proposed",
            "message": "Proposed, not run: inspect node of Pod uid \
                0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a. Detection D003 (Out of memory), \
                fingerprint 0000000000000007. Preconditions passed: none; failed: none. \
                Decider: table. Managed by: no marker found. Source of truth: the Remediation \
                kurita.0000000000000007.1795478400. To look, run: kubectl get -n 'shop' \
                'pod/web-1' -o 'jsonpath={.metadata.uid} {.spec.nodeName}' | { read -r u n; \
                [ \"$u\" = '0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a' ] && [ -n \"$n\" ] && \
                kubectl describe node \"$n\"; }",
            "type": "Normal",
            "source": {"component": "kurita"},
            "firstTimestamp": "2026-11-24T00:00:05Z",
            "lastTimestamp": "2026-11-24T00:00:05Z",
            "count": 1,
        })
    );
}

/// The record of the reference page's example of `rollout-undo`.
fn rollout_undo_example() -> Value {
    let mut d = decision(
        Detection::D001,
        Outcome::RolloutUndo(RolloutUndo {
            deployment: object(TargetKind::Deployment, "shop", "web", DEPLOYMENT),
            from_revision: revision(3),
            to_revision: revision(2),
            differs: Differs {
                image: true,
                env: true,
                ..Differs::default()
            },
        }),
    );
    for id in [
        PreconditionId::R1,
        PreconditionId::R2,
        PreconditionId::R3,
        PreconditionId::R4,
    ] {
        d.preconditions.record(id, true);
    }
    d.preconditions.record(PreconditionId::R5, false);
    d.managed_by = Some(ManagedBy::Argocd);
    record(&d, &web_context()).expect("a record")
}

#[test]
fn the_body_of_a_rollout_undo() {
    let body = rollout_undo_example();
    assert_eq!(
        event_of(&body),
        web_event(
            "Proposed, not run: rollout-undo of this Deployment from revision 3 to revision 2; \
             the two Pod templates differ in: image, env. Detection D001 (Crash loop), \
             fingerprint 0000000000000007. Preconditions passed: R1, R2, R3, R4; failed: R5. \
             Decider: table. Managed by: argocd. Source of truth: the Remediation \
             kurita.0000000000000007.1795478400."
        )
    );
}

/// The decision of the reference page's example of `delete-evicted-pods`, and the body `record`
/// would make of it were the schema to allow the action: the `spec` before the mirror.
fn delete_evicted_pods_example() -> (Decision, Value) {
    let mut d = decision(
        Detection::D009,
        Outcome::DeleteEvictedPods(DeleteEvictedPods {
            owner: object(TargetKind::ReplicaSet, "shop", "web-6d4f", RS_OLD),
            pods: vec![
                PodRef {
                    name: name("web-6d4f-a"),
                    uid: Uid::from_bytes([11; 16]),
                },
                PodRef {
                    name: name("web-6d4f-b"),
                    uid: Uid::from_bytes([12; 16]),
                },
            ],
        }),
    );
    for id in [
        PreconditionId::E1,
        PreconditionId::E2,
        PreconditionId::E3,
        PreconditionId::E4,
    ] {
        d.preconditions.record(id, true);
    }
    d.managed_by = Some(ManagedBy::Flux);
    let context = web_context();
    let body = json!({
        "apiVersion": API_VERSION,
        "kind": KIND,
        "metadata": {"name": context.record_name().as_str(), "namespace": "shop"},
        "spec": super::record::spec(&d, &context),
    });
    (d, body)
}

/// The schema refuses `delete-evicted-pods` for every detection, so `record` makes no such body
/// and `proposed_event` gives no Event for one; the note is shown on the `spec` `record` would
/// write, through the body without the mirror.
#[test]
fn the_body_of_a_delete_evicted_pods() {
    let (d, body) = delete_evicted_pods_example();
    assert_eq!(
        record(&d, &web_context()),
        Err(Refused::Rule(Rule::NoDeleteEvictedPods))
    );
    assert_eq!(proposed_event(&body, event_time()), None);
    assert_eq!(
        event_body(&body, event_time()),
        Some(web_event(
            "Proposed, not run: delete-evicted-pods, 2 evicted Pods of the ReplicaSet web-6d4f \
             (uid 03030303-0303-0303-0303-030303030303), listed in the record. This cleans up \
             and does not address the cause. Detection D009 (Pod evicted), fingerprint \
             0000000000000007. Preconditions passed: E1, E2, E3, E4; failed: none. Decider: \
             table. Managed by: flux. Source of truth: the Remediation \
             kurita.0000000000000007.1795478400."
        ))
    );
}

/// The record of the reference page's example of `raise-memory-limit`.
fn raise_memory_limit_example() -> Value {
    let mut d = decision(
        Detection::D003,
        Outcome::RaiseMemoryLimit(RaiseMemoryLimit {
            container: container(),
            from: Bytes::new(128 << 20).expect("a valid size"),
        }),
    );
    d.managed_by = Some(ManagedBy::Unknown);
    record(&d, &web_context()).expect("a record")
}

#[test]
fn the_body_of_a_raise_memory_limit() {
    let body = raise_memory_limit_example();
    assert_eq!(
        event_of(&body),
        web_event(
            "Proposed, not run: raise-memory-limit of container app of this Deployment, in the \
             manifest; its limit is 134217728 bytes. Detection D003 (Out of memory), \
             fingerprint 0000000000000007. Preconditions passed: none; failed: none. Decider: \
             table. Managed by: unknown. Source of truth: the Remediation \
             kurita.0000000000000007.1795478400."
        )
    );
}

/// The record of the reference page's example of `set-image-pull-policy`.
fn set_image_pull_policy_example() -> Value {
    let d = decision(
        Detection::D002,
        Outcome::SetImagePullPolicy(SetImagePullPolicy {
            container: container(),
            from: PullPolicyFrom::Never,
        }),
    );
    record(&d, &web_context()).expect("a record")
}

#[test]
fn the_body_of_a_set_image_pull_policy() {
    let body = set_image_pull_policy_example();
    assert_eq!(
        event_of(&body),
        web_event(
            "Proposed, not run: set-image-pull-policy of container app of this Deployment, in \
             the manifest, from Never. Detection D002 (Image cannot be pulled), fingerprint \
             0000000000000007. Preconditions passed: none; failed: none. Decider: table. \
             Managed by: no marker found. Source of truth: the Remediation \
             kurita.0000000000000007.1795478400."
        )
    );
}

/// The command each `inspect` pair ends its note with, for `shop`, the object `obj-1` and the
/// Pod UID; and the detection with the pair, its first allowed one.
#[test]
fn the_note_of_every_inspect() {
    let pod = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";
    let cases: [(Detection, InspectWhat, TargetKind, &str, &str); 7] = [
        (
            Detection::D001,
            InspectWhat::PreviousLogs,
            TargetKind::Pod,
            "previous-logs of Pod",
            "kubectl logs --previous --all-containers --ignore-errors -n 'shop' 'pod/obj-1'",
        ),
        (
            Detection::D008,
            InspectWhat::PreviousLogs,
            TargetKind::Job,
            "previous-logs of Job",
            "kubectl logs --all-containers --ignore-errors -n 'shop' 'job/obj-1'",
        ),
        (
            Detection::D002,
            InspectWhat::PodEvents,
            TargetKind::Pod,
            "pod-events of Pod",
            "kubectl get events -n 'shop' --field-selector \
             'involvedObject.name=obj-1,involvedObject.uid=0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a'",
        ),
        (
            Detection::D010,
            InspectWhat::Node,
            TargetKind::Pod,
            "node of Pod",
            "kubectl get -n 'shop' 'pod/obj-1' -o 'jsonpath={.metadata.uid} {.spec.nodeName}' \
             | { read -r u n; [ \"$u\" = '0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a' ] && \
             [ -n \"$n\" ] && kubectl describe node \"$n\"; }",
        ),
        (
            Detection::D011,
            InspectWhat::Quota,
            TargetKind::ReplicaSet,
            "quota of ReplicaSet",
            "kubectl describe -n 'shop' 'replicaset/obj-1'; \
             kubectl describe resourcequota -n 'shop'",
        ),
        (
            Detection::D012,
            InspectWhat::StorageClass,
            TargetKind::PersistentVolumeClaim,
            "storage-class of PersistentVolumeClaim",
            "kubectl describe -n 'shop' 'persistentvolumeclaim/obj-1'",
        ),
        (
            Detection::D013,
            InspectWhat::MetricsApi,
            TargetKind::HorizontalPodAutoscaler,
            "metrics-api of HorizontalPodAutoscaler",
            "kubectl describe -n 'shop' 'horizontalpodautoscaler/obj-1'",
        ),
    ];
    for (detection, what, kind, head, command) in cases {
        let d = decision(
            detection,
            Outcome::Inspect(Inspect {
                what,
                target: object(kind, "shop", "obj-1", POD),
            }),
        );
        let body = record(&d, &web_context()).expect("a record");
        let name = DETECTION_NAMES
            .iter()
            .find(|(d, _)| *d == detection)
            .expect("every detection is named")
            .1;
        let id = &body["spec"]["incident"]["detection"];
        let id = id.as_str().expect("a detection");
        assert_eq!(
            event_of(&body)["message"],
            format!(
                "Proposed, not run: inspect {head} uid {pod}. Detection {id} ({name}), \
                 fingerprint 0000000000000007. Preconditions passed: none; failed: none. \
                 Decider: table. Managed by: no marker found. Source of truth: the Remediation \
                 kurita.0000000000000007.1795478400. To look, run: {command}"
            )
        );
    }
}

/// A target without a UID, which an Event incident's owner may have: `involvedObject` has none
/// either, and `kubectl describe` of the live object does not show the Event (the reference
/// page says why).
#[test]
fn a_target_without_uid_gives_an_involved_object_without_uid() {
    let context = context_with(
        ns("shop"),
        target("apps/v1", "Deployment", "web", None),
        7,
        at(T0),
    );
    let d = decision(
        Detection::D004,
        Outcome::Inspect(Inspect {
            what: InspectWhat::PodEvents,
            target: object(TargetKind::Pod, "shop", "web-1", POD),
        }),
    );
    let event = event_of(&record(&d, &context).expect("a record"));
    assert_eq!(
        event["involvedObject"],
        json!({"apiVersion": "apps/v1", "kind": "Deployment", "name": "web", "namespace": "shop"})
    );
}

/// No Event for `none` or `needs-human`, for every reason, with or without a UID on the target.
#[test]
fn no_event_without_a_proposal() {
    let outcomes = [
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
    ];
    let mut reasons = Vec::new();
    for outcome in outcomes {
        reasons.push(Reason::of(&outcome).expect("a reason"));
        for uid in [Some(DEPLOYMENT), None] {
            let context = context_with(
                ns("shop"),
                target("apps/v1", "Deployment", "web", uid),
                7,
                at(T0),
            );
            for detection in Detection::ALL {
                let body =
                    record(&decision(detection, outcome.clone()), &context).expect("a record");
                assert!(!Action::of(&outcome).spends_budget());
                assert_eq!(proposed_event(&body, event_time()), None);
                assert_eq!(event_body(&body, event_time()), None);
            }
        }
    }
    assert_eq!(reasons, Reason::ALL);
}

/// Checks every Event: `involvedObject` is the target, the name is a DNS subdomain within its
/// bound and derived from the record's, and the note is within its bound, one line of printable
/// ASCII.
fn assert_event(event: &Value, body: &Value) {
    let spec = &body["spec"];
    let mut involved = spec["target"].clone();
    involved["namespace"] = body["metadata"]["namespace"].clone();
    assert_eq!(event["involvedObject"], involved);
    assert_eq!(
        event["metadata"]["namespace"],
        body["metadata"]["namespace"]
    );
    let event_name = event["metadata"]["name"].as_str().expect("a name");
    assert!(ObjectName::new(event_name).is_some(), "{event_name}");
    assert!(event_name.len() <= MAX_EVENT_NAME, "{event_name}");
    let record_name = body["metadata"]["name"].as_str().expect("a name");
    assert_eq!(event_name, format!("{record_name}{EVENT_NAME_SUFFIX}"));
    assert_note(event["message"].as_str().expect("a note"));
}

fn assert_note(note: &str) {
    assert!(note.len() <= NOTE_BYTES, "{} bytes: {note}", note.len());
    assert!(
        note.bytes().all(|b| (b' '..=b'~').contains(&b)),
        "not one line of printable ASCII: {note}"
    );
}

/// No fixed text says that anything is fixed (0006 point 8): kausa checks the outcome. Only the
/// fixed texts are checked, since a name the schema admits may hold any of these letters.
#[test]
fn no_text_says_fixed() {
    let texts = NOTES
        .iter()
        .map(|(_, t)| *t)
        .chain([NOTE_COMMON, EMPTY_TEXT, NO_MARKER_TEXT])
        .chain(INSPECT_COMMANDS.iter().map(|(_, _, c)| *c))
        .chain(DETECTION_NAMES.iter().map(|(_, n)| *n));
    for text in texts {
        let lower = text.to_ascii_lowercase();
        for word in [
            "fix", "resolve", "repair", "heal", "solve", "remedied", "succe",
        ] {
            assert!(!lower.contains(word), "{word}: {text}");
        }
    }
}

/// What a note says for an empty list and for a record with no `managedBy`, as the reference
/// page shows them.
const EMPTY_TEXT: &str = "none";
const NO_MARKER_TEXT: &str = "no marker found";

/// Every record the decision core's random worlds produce gives an Event exactly when its action
/// spends the budget, and every Event passes [`assert_event`]. The core's `inspect` pairs are
/// exactly those of [`INSPECT_COMMANDS`]: a pair added to a row without its command has a record
/// and no Event, and one whose command no row reaches fails the count of pairs.
#[test]
fn every_random_world_gives_an_event_or_none() {
    let mut rng = Rng(0x6b75_7269_7461_0011);
    let mut seen = std::collections::BTreeSet::new();
    let mut pairs = std::collections::BTreeSet::new();
    for _ in 0..20_000 {
        let world = random_world(&mut rng);
        let decision = world.decide();
        let context = consistent(
            &world.incident,
            rng.next(),
            at(rng.below(MAX_UNIX_FOR_TESTS)),
        );
        let body = record(&decision, &context).expect("a record");
        let time = at(rng.below(MAX_UNIX_FOR_TESTS));
        let event = proposed_event(&body, time);
        let action = Action::of(decision.outcome());
        assert_eq!(event.is_some(), action.spends_budget(), "{body}");
        if let Outcome::Inspect(inspect) = decision.outcome() {
            pairs.insert((
                super::record::inspect_what_id(inspect.what),
                super::record::target_kind_id(inspect.target.kind),
            ));
        }
        if let Some(event) = event {
            assert_event(&event, &body);
            assert_eq!(event["firstTimestamp"], time.to_string());
            assert_eq!(event["lastTimestamp"], time.to_string());
            seen.insert(action.id());
        }
    }
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        [
            "inspect",
            "raise-memory-limit",
            "rollout-undo",
            "set-image-pull-policy"
        ]
    );
    let commands: std::collections::BTreeSet<(&str, &str)> = INSPECT_COMMANDS
        .iter()
        .map(|(w, k, _)| {
            (
                super::record::inspect_what_id(*w),
                super::record::target_kind_id(*k),
            )
        })
        .collect();
    assert_eq!(pairs, commands);
}

/// A namespace of `length` characters, a DNS label.
fn label(rng: &mut Rng, length: usize) -> Namespace {
    const ALNUM: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let text: String = (0..length)
        .map(|i| {
            if i > 0 && i + 1 < length && rng.chance(6) {
                '-'
            } else {
                char::from(rng.pick(ALNUM))
            }
        })
        .collect();
    Namespace::new(&text).unwrap_or_else(|| panic!("{text}"))
}

/// An outcome of `action` built by hand with names at random lengths, up to the bounds, about
/// the target `deployment` (name, UID) in `namespace`.
fn random_outcome(
    rng: &mut Rng,
    action: Action,
    namespace: &Namespace,
    deployment: (&ObjectName, Uid),
) -> Option<Outcome> {
    let kinds = [
        TargetKind::Pod,
        TargetKind::Job,
        TargetKind::ReplicaSet,
        TargetKind::Deployment,
        TargetKind::PersistentVolumeClaim,
        TargetKind::HorizontalPodAutoscaler,
    ];
    let whats = [
        InspectWhat::PreviousLogs,
        InspectWhat::PodEvents,
        InspectWhat::Node,
        InspectWhat::Quota,
        InspectWhat::StorageClass,
        InspectWhat::MetricsApi,
    ];
    let random_object = |rng: &mut Rng, kind| {
        let length = name_length(rng);
        crate::decision::ObjectRef {
            kind,
            namespace: namespace.clone(),
            name: object_name(rng, length),
            uid: random_uid(rng),
        }
    };
    let container = |rng: &mut Rng| {
        let length = 1 + rng.below(63) as usize;
        ContainerName::new(label(rng, length).as_str()).expect("a label is a container name")
    };
    let bounded = |rng: &mut Rng, low: u64| {
        if rng.chance(3) {
            crate::decision::MAX_RECORD_INTEGER
        } else {
            low + rng.below(crate::decision::MAX_RECORD_INTEGER - low)
        }
    };
    Some(match action {
        Action::None | Action::NeedsHuman => return None,
        Action::Inspect => {
            // Mostly a pair the decision core makes, and one in four any pair the schema admits.
            let (what, kind) = if rng.chance(4) {
                (rng.pick(&whats), rng.pick(&kinds))
            } else {
                let (what, kind, _) = rng.pick(&INSPECT_COMMANDS);
                (what, kind)
            };
            Outcome::Inspect(Inspect {
                what,
                target: random_object(rng, kind),
            })
        }
        Action::RolloutUndo => {
            let from = bounded(rng, 2);
            let to = 1 + rng.below(from - 1);
            Outcome::RolloutUndo(RolloutUndo {
                deployment: crate::decision::ObjectRef {
                    kind: TargetKind::Deployment,
                    namespace: namespace.clone(),
                    name: deployment.0.clone(),
                    uid: deployment.1,
                },
                from_revision: revision(from),
                to_revision: revision(to),
                differs: Differs {
                    image: rng.chance(2),
                    env: rng.chance(2),
                    resources: rng.chance(2),
                    probes: rng.chance(2),
                    command: rng.chance(2),
                    volumes: rng.chance(2),
                    other: rng.chance(2),
                },
            })
        }
        Action::DeleteEvictedPods => {
            let count = rng.below(MAX_EVICTED_PODS as u64 + 1) as usize;
            let pods = (0..count)
                .map(|_| {
                    let length = name_length(rng);
                    PodRef {
                        name: object_name(rng, length),
                        uid: random_uid(rng),
                    }
                })
                .collect();
            Outcome::DeleteEvictedPods(DeleteEvictedPods {
                owner: random_object(rng, TargetKind::ReplicaSet),
                pods,
            })
        }
        Action::RaiseMemoryLimit => Outcome::RaiseMemoryLimit(RaiseMemoryLimit {
            container: container(rng),
            from: Bytes::new(bounded(rng, 1)).expect("a valid size"),
        }),
        Action::SetImagePullPolicy => Outcome::SetImagePullPolicy(SetImagePullPolicy {
            container: container(rng),
            from: PullPolicyFrom::Never,
        }),
    })
}

/// Whether `outcome` is not an `inspect`, or is one of a pair with a fixed command: the schema
/// admits any object kind with every `what` but `node`, and the decision core makes only the
/// pairs of [`INSPECT_COMMANDS`].
fn has_command(outcome: &Outcome) -> bool {
    match outcome {
        Outcome::Inspect(i) => INSPECT_COMMANDS
            .iter()
            .any(|(what, kind, _)| *what == i.what && *kind == i.target.kind),
        _ => true,
    }
}

/// Outcomes of every acting id and `inspect` built by hand, with names, namespaces, revisions,
/// sizes, preconditions and `managedBy` at random up to their bounds, for every detection: each
/// record `record` makes gives an Event that passes [`assert_event`], each spec it refuses gives
/// none, and the same body always gives the same Event.
#[test]
fn hand_built_records_at_the_bounds_give_an_event_or_none() {
    let mut rng = Rng(0x6b75_7269_7461_0012);
    let mut seen = std::collections::BTreeSet::new();
    let acting = [
        Action::Inspect,
        Action::RolloutUndo,
        Action::DeleteEvictedPods,
        Action::RaiseMemoryLimit,
        Action::SetImagePullPolicy,
    ];
    for _ in 0..20_000 {
        let length = 1 + rng.below(63) as usize;
        let namespace = label(&mut rng, length);
        let length = name_length(&mut rng);
        let deployment = object_name(&mut rng, length);
        let uid = random_uid(&mut rng);
        let action = rng.pick(&acting);
        let outcome =
            random_outcome(&mut rng, action, &namespace, (&deployment, uid)).expect("an outcome");
        let mut d = decision(rng.pick(&Detection::ALL), outcome);
        for id in PreconditionId::ALL {
            if rng.chance(2) {
                d.preconditions.record(id, rng.chance(2));
            }
        }
        d.managed_by = rng.pick(&[
            None,
            Some(ManagedBy::Argocd),
            Some(ManagedBy::Flux),
            Some(ManagedBy::Unknown),
        ]);
        let target = Target {
            name: deployment,
            ..target("apps/v1", "Deployment", "web", Some(uid))
        };
        let fingerprint = rng.next();
        let context = context_with(namespace.clone(), target, fingerprint, at(T0));
        let time = at(rng.below(MAX_UNIX_FOR_TESTS));
        match record(&d, &context) {
            Ok(body) if !has_command(d.outcome()) => {
                assert_eq!(proposed_event(&body, time), None, "{body}");
            }
            Ok(body) => {
                let event = proposed_event(&body, time).unwrap_or_else(|| panic!("{body}"));
                assert_event(&event, &body);
                assert_eq!(proposed_event(&body, time), Some(event));
                seen.insert(action.id());
            }
            Err(refused) => {
                assert!(matches!(refused, Refused::Rule(_)), "{refused:?}");
                let body = json!({
                    "apiVersion": API_VERSION,
                    "kind": KIND,
                    "metadata": {
                        "name": context.record_name().as_str(),
                        "namespace": namespace.as_str(),
                    },
                    "spec": super::record::spec(&d, &context),
                });
                assert_eq!(proposed_event(&body, time), None);
                // Without the mirror, a spec of a pair with a command still gives a note within
                // the bound: `delete-evicted-pods` above all.
                if let Some(event) = event_body(&body, time) {
                    assert_event(&event, &body);
                }
            }
        }
    }
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        [
            "inspect",
            "raise-memory-limit",
            "rollout-undo",
            "set-image-pull-policy"
        ]
    );
}

/// Different records never share an Event name, and the name is the record's with the suffix.
#[test]
fn event_names_are_one_per_record() {
    let mut rng = Rng(0x6b75_7269_7461_0013);
    let mut names = std::collections::BTreeMap::new();
    let longest = IncidentName::parse("kausa.ffffffffffffffff.9999999999").expect("a valid name");
    assert_eq!(event_name(&longest).len(), MAX_EVENT_NAME);
    assert_eq!(MAX_EVENT_NAME, 43);
    for _ in 0..20_000 {
        let digits = 1 + rng.below(10) as u32;
        let first_seen = rng.below(10u64.pow(digits));
        let text = format!("kausa.{:016x}.{first_seen}", rng.next());
        let Some(incident) = IncidentName::parse(&text) else {
            panic!("{text}");
        };
        let event = event_name(&incident);
        assert!(ObjectName::new(&event).is_some(), "{event}");
        assert!(event.len() <= MAX_EVENT_NAME, "{event}");
        assert_eq!(
            event.strip_suffix(EVENT_NAME_SUFFIX),
            Some(incident.record_name().as_str())
        );
        if let Some(other) = names.insert(event.clone(), text.clone()) {
            assert_eq!(other, text, "{event}");
        }
    }
}

/// The length of the longest note of each action, by action id, at the schema's longest values:
/// a 63-character namespace, 253-character names, a 63-character container, revisions and sizes
/// of 2^53, every `differs` id, 20 Pods, all 12 preconditions on either side, the longest
/// `managed-by` text, and every detection the mirror allows with the action, the longest name
/// among them. Each Event on the way passes [`assert_event`].
fn longest_notes() -> Vec<(&'static str, usize)> {
    let namespace = "n".repeat(63);
    let long = |c: &str| c.repeat(253);
    let uid = "ffffffff-ffff-ffff-ffff-ffffffffffff";
    let max = crate::decision::MAX_RECORD_INTEGER;
    let blocks: Vec<(&str, Value)> = {
        let mut blocks = Vec::new();
        for (what, kind, _) in INSPECT_COMMANDS {
            blocks.push((
                "inspect",
                json!({"what": super::record::inspect_what_id(what), "object": {
                    "kind": super::record::target_kind_id(kind), "name": long("p"), "uid": uid,
                }}),
            ));
        }
        blocks.push((
            "rolloutUndo",
            json!({"fromRevision": max, "toRevision": max - 1, "differs": [
                "image", "env", "resources", "probes", "command", "volumes", "other",
            ]}),
        ));
        let pods: Vec<Value> = (0..MAX_EVICTED_PODS)
            .map(|_| json!({"name": long("q"), "uid": uid}))
            .collect();
        blocks.push((
            "deleteEvictedPods",
            json!({"owner": {"name": long("o"), "uid": uid}, "pods": pods}),
        ));
        blocks.push((
            "raiseMemoryLimit",
            json!({"container": "c".repeat(63), "fromBytes": max}),
        ));
        blocks.push((
            "setImagePullPolicy",
            json!({"container": "c".repeat(63), "from": "Never"}),
        ));
        blocks
    };
    let actions = [
        ("inspect", "inspect"),
        ("rolloutUndo", "rollout-undo"),
        ("deleteEvictedPods", "delete-evicted-pods"),
        ("raiseMemoryLimit", "raise-memory-limit"),
        ("setImagePullPolicy", "set-image-pull-policy"),
    ];
    let preconditions: Vec<Vec<Value>> = [Some(true), Some(false), None]
        .into_iter()
        .map(|held| {
            PreconditionId::ALL
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    let held = held.unwrap_or(i % 2 == 0);
                    json!({"id": super::record::precondition_id(*id), "held": held})
                })
                .collect()
        })
        .collect();
    let mut longest = std::collections::BTreeMap::new();
    for (key, block) in &blocks {
        let action = actions.iter().find(|(k, _)| k == key).expect("listed").1;
        for detection in Detection::ALL {
            for list in &preconditions {
                for managed_by in [None, Some("unknown"), Some("argocd")] {
                    let mut spec = json!({
                        "incident": {
                            "name": "kausa.ffffffffffffffff.9999999999",
                            "uid": uid,
                            "detection": super::record::detection_id(detection),
                            "fingerprint": "ffffffffffffffff",
                        },
                        "target": {
                            "apiVersion": format!("{}/v1", "g".repeat(250)),
                            "kind": format!("K{}", "k".repeat(62)),
                            "name": long("t"),
                            "uid": uid,
                        },
                        "action": action,
                        "mode": "proposed",
                        "proposedAt": "9999-12-31T23:59:59Z",
                        "preconditions": list,
                        "decider": "table",
                    });
                    spec[*key] = block.clone();
                    if *key != "inspect" {
                        spec["target"]["apiVersion"] = json!("apps/v1");
                        spec["target"]["kind"] = json!("Deployment");
                    }
                    if let Some(m) = managed_by {
                        spec["managedBy"] = json!(m);
                    }
                    let mirror = check(&spec);
                    let body = json!({
                        "apiVersion": API_VERSION,
                        "kind": KIND,
                        "metadata": {
                            "name": "kurita.ffffffffffffffff.9999999999",
                            "namespace": namespace,
                        },
                        "spec": spec,
                    });
                    // Every rule but `delete-evicted-pods`' own holds where the mirror allows
                    // the detection; that one is shown through the body without the mirror.
                    if mirror.is_ok() || mirror == Err(Rule::NoDeleteEvictedPods) {
                        let event = event_body(&body, event_time()).expect("an Event");
                        assert_event(&event, &body);
                        assert_eq!(
                            proposed_event(&body, event_time()).is_some(),
                            mirror.is_ok()
                        );
                        let note = event["message"].as_str().expect("a note").len();
                        let entry = longest.entry(action).or_insert(0);
                        *entry = (*entry).max(note);
                    } else {
                        assert_eq!(proposed_event(&body, event_time()), None);
                    }
                }
            }
        }
    }
    longest.into_iter().collect()
}

/// The longest note of each action fits [`NOTE_BYTES`]; the lengths are the reference page's
/// (`the_reference_page_shows_the_same_text`).
#[test]
fn the_longest_note_of_each_action_fits() {
    let longest = longest_notes();
    for (action, length) in &longest {
        assert!(*length <= NOTE_BYTES, "{action}");
    }
    assert_eq!(
        longest,
        [
            ("delete-evicted-pods", 725),
            ("inspect", 873),
            ("raise-memory-limit", 448),
            ("rollout-undo", 485),
            ("set-image-pull-policy", 435),
        ]
    );
}

/// The text tables, word for word: a changed word fails here, and the reference page shows each
/// text as the code has it.
#[test]
fn the_text_tables_are_pinned() {
    assert_eq!(
        NOTE_COMMON,
        "Detection <detection> (<detection-name>), fingerprint <fingerprint>. Preconditions \
         passed: <passed>; failed: <failed>. Decider: <decider>. Managed by: <managed-by>. \
         Source of truth: the Remediation <record>."
    );
    let notes: Vec<(&str, &str)> = NOTES.iter().map(|(a, t)| (a.id(), *t)).collect();
    assert_eq!(
        notes,
        [
            (
                "inspect",
                "Proposed, not run: inspect <what> of <object-kind> uid <object-uid>. <common> \
                 To look, run: <command>"
            ),
            (
                "rollout-undo",
                "Proposed, not run: rollout-undo of this Deployment from revision \
                 <from-revision> to revision <to-revision>; the two Pod templates differ in: \
                 <differs>. <common>"
            ),
            (
                "delete-evicted-pods",
                "Proposed, not run: delete-evicted-pods, <pod-count> evicted Pods of the \
                 ReplicaSet <owner-name> (uid <owner-uid>), listed in the record. This cleans \
                 up and does not address the cause. <common>"
            ),
            (
                "raise-memory-limit",
                "Proposed, not run: raise-memory-limit of container <container> of this \
                 Deployment, in the manifest; its limit is <from-bytes> bytes. <common>"
            ),
            (
                "set-image-pull-policy",
                "Proposed, not run: set-image-pull-policy of container <container> of this \
                 Deployment, in the manifest, from <from>. <common>"
            ),
        ]
    );
    // One note for each action that spends the budget, and none for the others.
    let spending: Vec<Action> = Action::ALL
        .into_iter()
        .filter(|a| a.spends_budget())
        .collect();
    assert_eq!(NOTES.map(|(a, _)| a).to_vec(), spending);
    let commands: Vec<(&str, &str, &str)> = INSPECT_COMMANDS
        .iter()
        .map(|(w, k, c)| {
            (
                super::record::inspect_what_id(*w),
                super::record::target_kind_id(*k),
                *c,
            )
        })
        .collect();
    assert_eq!(
        commands,
        [
            (
                "previous-logs",
                "Pod",
                "kubectl logs --previous --all-containers --ignore-errors -n '<namespace>' \
                 'pod/<name>'"
            ),
            (
                "previous-logs",
                "Job",
                "kubectl logs --all-containers --ignore-errors -n '<namespace>' 'job/<name>'"
            ),
            (
                "pod-events",
                "Pod",
                "kubectl get events -n '<namespace>' --field-selector \
                 'involvedObject.name=<name>,involvedObject.uid=<uid>'"
            ),
            (
                "node",
                "Pod",
                "kubectl get -n '<namespace>' 'pod/<name>' -o 'jsonpath={.metadata.uid} \
                 {.spec.nodeName}' | { read -r u n; [ \"$u\" = '<uid>' ] && [ -n \"$n\" ] && \
                 kubectl describe node \"$n\"; }"
            ),
            (
                "quota",
                "ReplicaSet",
                "kubectl describe -n '<namespace>' 'replicaset/<name>'; kubectl describe \
                 resourcequota -n '<namespace>'"
            ),
            (
                "storage-class",
                "PersistentVolumeClaim",
                "kubectl describe -n '<namespace>' 'persistentvolumeclaim/<name>'"
            ),
            (
                "metrics-api",
                "HorizontalPodAutoscaler",
                "kubectl describe -n '<namespace>' 'horizontalpodautoscaler/<name>'"
            ),
        ]
    );
    // The detections' names are 0006 point 4's, word for word.
    let adr = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/adr/0006-security-model-and-action-catalog.md"
    ));
    let named: Vec<Detection> = DETECTION_NAMES.iter().map(|(d, _)| *d).collect();
    assert_eq!(named, Detection::ALL);
    for (detection, name) in DETECTION_NAMES {
        let row = format!("| `{}` {name} |", super::record::detection_id(detection));
        assert!(adr.contains(&row), "{row}");
    }
}

/// The reference page shows each command and each note as the code has them: a fenced block may
/// break a line with ` \` and indent the next, which the shell and Rust's string continuation
/// both join with the space before the backslash.
#[test]
fn the_reference_page_shows_the_same_text() {
    let page = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/reference/proposed-event.md"
    ));
    let mut joined = String::new();
    let mut lines = page.lines().peekable();
    while let Some(line) = lines.next() {
        match line.strip_suffix('\\') {
            Some(start) if lines.peek().is_some() => {
                joined.push_str(start);
                let next = lines.next().expect("peeked").trim_start();
                joined.push_str(next);
                // A continuation may itself continue.
                let mut tail = joined.pop();
                while tail == Some('\\') && lines.peek().is_some() {
                    joined.push_str(lines.next().expect("peeked").trim_start());
                    tail = joined.pop();
                }
                if let Some(c) = tail {
                    joined.push(c);
                }
                joined.push('\n');
            }
            _ => {
                joined.push_str(line);
                joined.push('\n');
            }
        }
    }
    for (_, _, command) in INSPECT_COMMANDS {
        assert!(joined.contains(command), "{command}");
    }
    for (_, note) in NOTES {
        assert!(joined.contains(note), "{note}");
    }
    assert!(joined.contains(NOTE_COMMON), "{NOTE_COMMON}");
    assert!(joined.contains(&format!("`{NOTE_BYTES}`")));
    assert!(joined.contains(&format!("`{MAX_EVENT_NAME}`")));

    // The body is the Event of the page's `inspect` record, its note cut where the page shows
    // `...`.
    let event = event_of(&inspect_example());
    let body = joined
        .split_once("## The body\n")
        .and_then(|(_, rest)| rest.split_once("```json\n"))
        .and_then(|(_, rest)| rest.split_once("```"))
        .expect("the body's block")
        .0;
    let mut shown: Value = serde_json::from_str(body).expect("the body is JSON");
    let message = shown["message"].as_str().expect("a note").to_owned();
    let start = message.strip_suffix("...").expect("a cut note");
    let note = event["message"].as_str().expect("a note");
    assert!(note.starts_with(start), "{message}");
    shown["message"] = event["message"].clone();
    assert_eq!(shown, event);

    // Each action's section gives the length of its longest note as the code computes it, and,
    // as its example, the note of the record built here.
    let (_, delete) = delete_evicted_pods_example();
    let examples = [
        ("inspect", event),
        ("rollout-undo", event_of(&rollout_undo_example())),
        (
            "delete-evicted-pods",
            event_body(&delete, event_time()).expect("an Event"),
        ),
        (
            "raise-memory-limit",
            event_of(&raise_memory_limit_example()),
        ),
        (
            "set-image-pull-policy",
            event_of(&set_image_pull_policy_example()),
        ),
    ];
    let longest = longest_notes();
    assert_eq!(longest.len(), examples.len());
    for (action, event) in examples {
        let heading = format!("### `{action}`\n");
        let (_, section) = joined.split_once(&heading).expect("a section per action");
        let section = section.split("\n#").next().expect("a section");
        let note = event["message"].as_str().expect("a note");
        assert!(section.contains(note), "{action}: {note}");
        let length = longest
            .iter()
            .find(|(a, _)| *a == action)
            .expect("a length per action")
            .1;
        let flat = section.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(flat.matches("Longest:").count(), 1, "{action}");
        assert!(
            flat.contains(&format!("Longest: {length} bytes")),
            "{action}: {length}"
        );
    }
}

/// Every placeholder of every template has a value, and a template with an unknown one gives no
/// note.
#[test]
fn every_placeholder_is_known() {
    let value = |keys: &[&'static str]| -> Vec<(&'static str, String)> {
        keys.iter().map(|k| (*k, String::from("x"))).collect()
    };
    let common = [
        "detection",
        "detection-name",
        "fingerprint",
        "passed",
        "failed",
        "decider",
        "managed-by",
        "record",
    ];
    assert!(fill(NOTE_COMMON, &value(&common)).is_some());
    for (action, template) in NOTES {
        let own: &[&'static str] = match action {
            Action::Inspect => &["what", "object-kind", "object-uid", "command", "common"],
            Action::RolloutUndo => &["from-revision", "to-revision", "differs", "common"],
            Action::DeleteEvictedPods => &["pod-count", "owner-name", "owner-uid", "common"],
            Action::RaiseMemoryLimit => &["container", "from-bytes", "common"],
            Action::SetImagePullPolicy => &["container", "from", "common"],
            Action::None | Action::NeedsHuman => panic!("no note for {}", action.id()),
        };
        assert!(fill(template, &value(own)).is_some(), "{template}");
        // Each value is used: a template without one of its keys would drop a parameter.
        for key in own {
            assert!(template.contains(&format!("<{key}>")), "{key}: {template}");
        }
    }
    for (_, _, command) in INSPECT_COMMANDS {
        assert!(fill(command, &value(&["namespace", "name", "uid"])).is_some());
    }
    assert_eq!(fill("a <b> c", &value(&["d"])), None);
    assert_eq!(fill("a <b c", &value(&["b"])), None);
    assert_eq!(
        fill("<a><b>", &[("a", "<b>".into()), ("b", "x".into())]),
        Some(String::from("<b>x"))
    );
}

/// The words of a command as a POSIX shell splits them, quotes kept: blanks outside quotes
/// separate words, and single and double quotes run to the next quote of the same kind.
fn words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for c in command.chars() {
        match (quote, c) {
            (None, ' ') => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            (None, '\'' | '"') => {
                quote = Some(c);
                word.push(c);
            }
            (Some(q), _) if q == c => {
                quote = None;
                word.push(c);
            }
            _ => word.push(c),
        }
    }
    assert_eq!(quote, None, "an unclosed quote: {command}");
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Every placeholder of a command is inside single quotes, where the shell reads nothing in the
/// value; the commands run only `kubectl get`, `logs` and `describe`, besides `read` and `[`
/// inside one `{ ...; }` group.
#[test]
fn every_value_of_a_command_is_single_quoted_and_every_command_reads() {
    for (_, _, command) in INSPECT_COMMANDS {
        let mut quote = None;
        for c in command.chars() {
            match (quote, c) {
                (None, '\'' | '"') => quote = Some(c),
                (Some(q), _) if q == c => quote = None,
                (_, '<') => assert_eq!(quote, Some('\''), "{command}"),
                _ => {}
            }
        }
        let words = words(command);
        let mut programs = 0;
        for (i, word) in words.iter().enumerate() {
            let starts = i == 0
                || matches!(words[i - 1].as_str(), "|" | "{" | "&&" | ";")
                || words[i - 1].ends_with(';');
            if starts {
                programs += 1;
                assert!(
                    matches!(word.as_str(), "kubectl" | "read" | "[" | "{" | "}"),
                    "{word}: {command}"
                );
            }
            if word == "kubectl" {
                assert!(
                    matches!(words[i + 1].as_str(), "get" | "logs" | "describe"),
                    "{command}"
                );
            }
        }
        assert!(programs >= 1);
    }
}

/// The values the name patterns admit that look the most like shell or flags, and those they
/// refuse. Each admitted value fills a command into the same words as the template's, the value
/// inside one single-quoted word, never at its start where a `-` would read as a flag.
#[test]
fn hostile_looking_names_stay_inside_their_words() {
    for refused in [
        "a'b", "a b", "-n", "-a", "a;b", "a|b", "$(id)", "`id`", "a\"b", "a\\b", "a\nb", "a..b",
        ".a", "a.", "A", "a/b", "a=b", "a,b", "*", "",
    ] {
        assert_eq!(ObjectName::new(refused), None, "{refused:?}");
        assert_eq!(Namespace::new(refused), None, "{refused:?}");
    }
    assert_eq!(Uid::parse("'0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a"), None);
    let names = [
        "0".to_owned(),
        "9-9".to_owned(),
        "e1".to_owned(),
        "a--b".to_owned(),
        "x.y.z".to_owned(),
        "n-1.n-2".to_owned(),
        "kube-system".to_owned(),
        "default".to_owned(),
        "a".repeat(253),
        format!("{}.{}", "a".repeat(126), "b".repeat(126)),
    ];
    let namespaces = [
        "0".to_owned(),
        "a--b".to_owned(),
        "kube-system".to_owned(),
        "z".repeat(63),
    ];
    let uid = Uid::from_bytes([0xab; 16]).to_string();
    for (_, _, command) in INSPECT_COMMANDS {
        let template = words(command);
        for name in &names {
            assert!(ObjectName::new(name).is_some(), "{name}");
            for namespace in &namespaces {
                assert!(Namespace::new(namespace).is_some(), "{namespace}");
                let values = [
                    ("namespace", namespace.clone()),
                    ("name", name.clone()),
                    ("uid", uid.clone()),
                ];
                let filled = fill(command, &values).expect("a command");
                let filled_words = words(&filled);
                assert_eq!(filled_words.len(), template.len(), "{filled}");
                for (word, want) in filled_words.iter().zip(&template) {
                    assert_eq!(*word, fill(want, &values).expect("a word"), "{filled}");
                    if want.contains('<') {
                        assert!(word.starts_with('\''), "{word}");
                        assert!(!word[1..].starts_with('-'), "{word}");
                    }
                }
            }
        }
    }
}

/// One change to a body, which the case names.
type Tamper = fn(&mut Value);

/// A body `record` does not make gives no Event: another kind, a key the record has not, a name
/// or fingerprint that is not the Incident's, a value past a pattern, an `inspect` pair with no
/// command, preconditions out of order.
#[test]
fn a_body_record_does_not_make_gives_no_event() {
    let d = decision(
        Detection::D003,
        Outcome::Inspect(Inspect {
            what: InspectWhat::Node,
            target: object(TargetKind::Pod, "shop", "web-1", POD),
        }),
    );
    let mut good = record(&d, &web_context()).expect("a record");
    good["spec"]["preconditions"] =
        json!([{"id": "R1", "held": true}, {"id": "R3", "held": false}]);
    assert!(proposed_event(&good, event_time()).is_some());
    let changes: [(&str, Tamper); 16] = [
        ("apiVersion", |b| b["apiVersion"] = json!("v1")),
        ("kind", |b| b["kind"] = json!("Event")),
        ("root key", |b| b["status"] = json!({})),
        ("metadata key", |b| b["metadata"]["labels"] = json!({})),
        ("record name", |b| {
            b["metadata"]["name"] = json!("kurita.0000000000000008.1795478400")
        }),
        ("fingerprint", |b| {
            b["spec"]["incident"]["fingerprint"] = json!("0000000000000008")
        }),
        ("namespace", |b| b["metadata"]["namespace"] = json!("Shop")),
        ("target name", |b| {
            b["spec"]["target"]["name"] = json!("web'")
        }),
        ("object name", |b| {
            b["spec"]["inspect"]["object"]["name"] = json!("-web")
        }),
        ("object uid", |b| {
            b["spec"]["inspect"]["object"]["uid"] = json!("x")
        }),
        ("pair", |b| {
            b["spec"]["inspect"]["object"]["kind"] = json!("Job")
        }),
        ("mode", |b| b["spec"]["mode"] = json!("executed")),
        ("decider", |b| b["spec"]["decider"] = json!("model")),
        ("managedBy", |b| b["spec"]["managedBy"] = json!("helm")),
        (
            "preconditions",
            |b| {
                b["spec"]["preconditions"] =
                    json!([{"id": "R3", "held": false}, {"id": "R1", "held": true}])
            },
        ),
        ("spec key", |b| b["spec"]["note"] = json!("fixed")),
    ];
    for (what, change) in changes {
        let mut body = good.clone();
        change(&mut body);
        assert_eq!(proposed_event(&body, event_time()), None, "{what}");
        assert_eq!(event_body(&body, event_time()), None, "{what}");
    }
}

/// `body` gives no Event, with the mirror or without it.
fn assert_no_event(body: &Value, what: &str) {
    assert_eq!(proposed_event(body, event_time()), None, "{what}");
    assert_eq!(event_body(body, event_time()), None, "{what}");
}

/// `body` with `change`, which the mirror lets through, so that what refuses it is the parse.
fn changed(body: &Value, change: impl FnOnce(&mut Value)) -> Value {
    let mut body = body.clone();
    change(&mut body);
    body
}

/// The mirror lets `body`'s spec through, or refuses it only for `delete-evicted-pods`, which it
/// refuses for every detection.
fn assert_mirror_allows(body: &Value, what: &str) {
    let mirror = check(&body["spec"]);
    assert!(
        mirror.is_ok() || mirror == Err(Rule::NoDeleteEvictedPods),
        "{what}: {mirror:?}"
    );
}

/// An `inspect` of the target itself, by kind and name, with another UID than the target's is
/// refused by `record` (`TargetDiffers`) and gets no Event; the schema has no rule for it.
#[test]
fn an_inspect_of_the_target_with_another_uid_gives_no_event() {
    let d = decision(
        Detection::D003,
        Outcome::Inspect(Inspect {
            what: InspectWhat::Node,
            target: object(TargetKind::Pod, "shop", "web-1", POD),
        }),
    );
    let pod =
        |uid: Option<Uid>| context_with(ns("shop"), target("v1", "Pod", "web-1", uid), 7, at(T0));
    let other = ELSEWHERE;
    assert_eq!(record(&d, &pod(Some(other))), Err(Refused::TargetDiffers));
    // The same object with the same UID, or a target without one, is a record and an Event.
    for uid in [Some(POD), None] {
        let body = record(&d, &pod(uid)).expect("a record");
        let event = event_of(&body);
        assert_event(&event, &body);
    }
    let body = record(&d, &pod(Some(POD))).expect("a record");
    let forged = changed(&body, |b| {
        b["spec"]["target"]["uid"] = json!(other.to_string());
    });
    assert_mirror_allows(&forged, "another UID");
    assert_no_event(&forged, "another UID");
    // Another name or kind is another object: the target may be its owner.
    for (key, value) in [("name", "web-2"), ("kind", "Job")] {
        let body = changed(&forged, |b| b["spec"]["target"][key] = json!(value));
        assert!(proposed_event(&body, event_time()).is_some(), "{key}");
    }
}

/// An acting id is about the target Deployment with its UID, as `record` requires: a target of
/// another kind, or a Deployment without a UID, gives no Event for any of the four acting ids.
#[test]
fn an_acting_id_about_another_object_gives_no_event() {
    let (_, delete) = delete_evicted_pods_example();
    let bodies = [
        ("rollout-undo", rollout_undo_example()),
        ("delete-evicted-pods", delete),
        ("raise-memory-limit", raise_memory_limit_example()),
        ("set-image-pull-policy", set_image_pull_policy_example()),
    ];
    let pod = json!({
        "apiVersion": "v1",
        "kind": "Pod",
        "name": "web",
        "uid": POD.to_string(),
    });
    let stateful_set = json!({
        "apiVersion": "apps/v1",
        "kind": "StatefulSet",
        "name": "web",
        "uid": DEPLOYMENT.to_string(),
    });
    let old_group = json!({
        "apiVersion": "extensions/v1beta1",
        "kind": "Deployment",
        "name": "web",
        "uid": DEPLOYMENT.to_string(),
    });
    let without_uid = json!({"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"});
    for (action, body) in bodies {
        assert!(event_body(&body, event_time()).is_some(), "{action}");
        for (what, target) in [
            ("a Pod", &pod),
            ("a StatefulSet", &stateful_set),
            ("another group", &old_group),
            ("no UID", &without_uid),
        ] {
            let body = changed(&body, |b| b["spec"]["target"] = target.clone());
            let what = format!("{action}, {what}");
            assert_mirror_allows(&body, &what);
            assert_no_event(&body, &what);
        }
    }
}

/// `differs` lists each id once, in the record's order.
#[test]
fn differs_out_of_order_or_twice_gives_no_event() {
    let body = rollout_undo_example();
    for differs in [
        json!(["env", "image"]),
        json!(["image", "image"]),
        json!(["image", "env", "env"]),
        json!(["other", "volumes"]),
    ] {
        let what = differs.to_string();
        let body = changed(&body, |b| b["spec"]["rolloutUndo"]["differs"] = differs);
        assert_mirror_allows(&body, &what);
        assert_no_event(&body, &what);
    }
}

/// At most [`MAX_EVICTED_PODS`] Pods, each a valid name and UID with no other key.
#[test]
fn too_many_pods_or_a_bad_pod_gives_no_event() {
    let (_, body) = delete_evicted_pods_example();
    let pod = |i: usize| json!({"name": format!("web-6d4f-{i}"), "uid": POD.to_string()});
    let at_the_cap: Vec<Value> = (0..MAX_EVICTED_PODS).map(pod).collect();
    let at_the_cap = changed(&body, |b| {
        b["spec"]["deleteEvictedPods"]["pods"] = json!(at_the_cap)
    });
    assert!(event_body(&at_the_cap, event_time()).is_some());
    let past: Vec<Value> = (0..=MAX_EVICTED_PODS).map(pod).collect();
    let past = changed(&body, |b| {
        b["spec"]["deleteEvictedPods"]["pods"] = json!(past)
    });
    assert_no_event(&past, "past the cap");
    for (what, bad) in [
        (
            "a line break",
            json!({"name": "web\n1", "uid": POD.to_string()}),
        ),
        ("a quote", json!({"name": "web'1", "uid": POD.to_string()})),
        ("a bad UID", json!({"name": "web-1", "uid": "x"})),
        ("no UID", json!({"name": "web-1"})),
        (
            "another key",
            json!({"name": "web-1", "uid": POD.to_string(), "node": "n"}),
        ),
    ] {
        let body = changed(&body, |b| b["spec"]["deleteEvictedPods"]["pods"][1] = bad);
        assert_mirror_allows(&body, what);
        assert_no_event(&body, what);
    }
}

/// A name the mirror lets through but the schema's pattern refuses never reaches the note: the
/// container's and the owner's, with a line break or a quote.
#[test]
fn a_name_past_its_pattern_gives_no_event() {
    let (_, delete) = delete_evicted_pods_example();
    let cases: [(&str, Value, &[&str]); 3] = [
        (
            "raise-memory-limit",
            raise_memory_limit_example(),
            &["raiseMemoryLimit", "container"],
        ),
        (
            "set-image-pull-policy",
            set_image_pull_policy_example(),
            &["setImagePullPolicy", "container"],
        ),
        (
            "delete-evicted-pods",
            delete,
            &["deleteEvictedPods", "owner"],
        ),
    ];
    for (action, body, path) in cases {
        for bad in ["app\n1", "app'1", "app\n"] {
            let body = changed(&body, |b| {
                let mut place = &mut b["spec"];
                for key in path {
                    place = &mut place[*key];
                }
                if path[1] == "owner" {
                    place = &mut place["name"];
                }
                *place = json!(bad);
            });
            let what = format!("{action}, {bad:?}");
            assert_mirror_allows(&body, &what);
            assert_no_event(&body, &what);
        }
    }
}

/// `setImagePullPolicy.from` is only ever `Never`.
#[test]
fn a_pull_policy_from_other_than_never_gives_no_event() {
    let body = set_image_pull_policy_example();
    for from in ["IfNotPresent", "Always", "never"] {
        let body = changed(&body, |b| {
            b["spec"]["setImagePullPolicy"]["from"] = json!(from)
        });
        assert_mirror_allows(&body, from);
        assert_no_event(&body, from);
    }
}

/// `proposedAt` and `incident.uid` parse back, though the note shows neither.
#[test]
fn a_bad_proposed_at_or_incident_uid_gives_no_event() {
    let body = inspect_example();
    for at in ["2026-11-24", "2026-13-01T00:00:00Z", "yesterday"] {
        let body = changed(&body, |b| b["spec"]["proposedAt"] = json!(at));
        assert_mirror_allows(&body, at);
        assert_no_event(&body, at);
    }
    for uid in ["x", "0a0a0a0a", "0A0A0A0A-0A0A-0A0A-0A0A-0A0A0A0A0A0A\n"] {
        let body = changed(&body, |b| b["spec"]["incident"]["uid"] = json!(uid));
        assert_mirror_allows(&body, uid);
        assert_no_event(&body, uid);
    }
}

/// A `reason` belongs to `none` and `needs-human` only: a proposal with one gives no Event, even
/// without the mirror.
#[test]
fn a_proposal_with_a_reason_gives_no_event() {
    let body = changed(&inspect_example(), |b| {
        b["spec"]["reason"] = json!("not-reproduced");
    });
    assert_eq!(check(&body["spec"]), Err(Rule::ReasonOnlyWithoutProposal));
    assert_no_event(&body, "reason");
}

/// The input is the body kurita sent: the same Remediation read back from the API server, with
/// the fields the server adds, gives no Event, so the caller passes the body it sent.
#[test]
fn a_remediation_read_back_from_the_api_server_gives_no_event() {
    let sent = inspect_example();
    assert!(proposed_event(&sent, event_time()).is_some());
    let server: [(&str, Tamper); 6] = [
        ("uid", |b| {
            b["metadata"]["uid"] = json!("0b0b0b0b-0b0b-0b0b-0b0b-0b0b0b0b0b0b");
        }),
        ("resourceVersion", |b| {
            b["metadata"]["resourceVersion"] = json!("12345")
        }),
        ("generation", |b| b["metadata"]["generation"] = json!(1)),
        ("creationTimestamp", |b| {
            b["metadata"]["creationTimestamp"] = json!("2026-11-24T00:00:05Z");
        }),
        ("managedFields", |b| {
            b["metadata"]["managedFields"] = json!([{"manager": "kurita", "operation": "Update"}]);
        }),
        ("status", |b| b["status"] = json!({})),
    ];
    let mut read_back = sent.clone();
    for (what, add) in server {
        add(&mut read_back);
        assert_no_event(&changed(&sent, add), what);
    }
    assert_no_event(&read_back, "every field");
}
