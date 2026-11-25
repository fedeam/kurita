//! The ledger: 0008 point 8's cases, the cap, the claimed names, the create results, the list's
//! bounds and the sweep.

use super::*;
use crate::decision::{NeedsHumanReason, Outcome, PER_NAMESPACE_PER_HOUR};

const SHOP: &str = "shop";

fn budget(ledger: &Ledger, namespace: &str, fingerprint: u64, now: Time) -> BudgetUse {
    ledger.budget_for(&ns(namespace), Fingerprint::from_u64(fingerprint), now)
}

fn use_of(fingerprint: u32, namespace: u32, cluster: u32) -> BudgetUse {
    BudgetUse {
        fingerprint_last_6h: fingerprint,
        namespace_last_hour: namespace,
        cluster_last_hour: cluster,
    }
}

const NONE: BudgetUse = BudgetUse {
    fingerprint_last_6h: 0,
    namespace_last_hour: 0,
    cluster_last_hour: 0,
};

/// A listed record with its `reason`.
fn with_reason(namespace: &str, fingerprint: u64, action: &str, reason: &str, at: Time) -> Value {
    let mut item = item(namespace, fingerprint, action, at);
    item["spec"]["reason"] = json!(reason);
    item
}

/// The object the API server returns for a create of `body` at `created`.
fn created(body: &Value, created: Time, uid: Uid) -> Value {
    let mut object = body.clone();
    object["metadata"]["creationTimestamp"] = json!(created.to_string());
    object["metadata"]["uid"] = json!(uid.to_string());
    object["metadata"]["resourceVersion"] = json!("777");
    object
}

/// Decides `world`'s Incident through `slot`.
fn decide<'a>(slot: Slot<'a>, world: &World) -> Result<Create<'a>, Refused> {
    slot.decide(&world.incident, &world.live, world.guards.managed_by)
}

/// `count` records of the inspect action in `shop`, with distinct fingerprints from `first`,
/// created `age` seconds before `now`.
fn inspects(first: u64, count: u64, age: u64, now: Time) -> Vec<Value> {
    (first..first + count)
        .map(|fp| item(SHOP, fp, "inspect", at(now.unix() - age)))
        .collect()
}

#[test]
fn none_and_needs_human_count_nowhere_and_inspect_everywhere() {
    let now = at(T0 + 3 * HOUR);
    let mut items = Vec::new();
    for (index, reason) in Reason::ALL.into_iter().enumerate() {
        let action = if index < 2 { "none" } else { "needs-human" };
        items.push(with_reason(
            SHOP,
            1,
            action,
            reason.id(),
            at(now.unix() - 60 - index as u64),
        ));
    }
    let ledger = ledger_of(&items, now);
    assert_eq!(ledger.count(), 10);
    assert_eq!(budget(&ledger, SHOP, 1, now), NONE);

    let mut items = items.clone();
    items.push(item(SHOP, 1, "inspect", at(now.unix() - 30)));
    let ledger = ledger_of(&items, now);
    assert_eq!(budget(&ledger, SHOP, 1, now), use_of(1, 1, 1));
    // Every acting id counts too.
    for action in [
        "rollout-undo",
        "delete-evicted-pods",
        "raise-memory-limit",
        "set-image-pull-policy",
    ] {
        let ledger = ledger_of(&[item(SHOP, 1, action, now)], now);
        assert_eq!(budget(&ledger, SHOP, 1, now), use_of(1, 1, 1), "{action}");
    }
}

#[test]
fn ten_needs_human_budget_leave_the_namespace_at_zero() {
    // The cluster spent its hour in another namespace: each Incident in `shop` is held for the
    // budget.
    let start = at(T0 + 3 * HOUR);
    let world = World::new(Detection::D008);
    let other: Vec<Value> = (100..160)
        .map(|fp| item("other", fp, "inspect", at(start.unix() - 60)))
        .collect();
    let mut ledger = ledger_of(&other, start);
    for fp in 0..10 {
        let now = at(start.unix() + fp * 60);
        let context = consistent(&world.incident, fp, now);
        assert_eq!(budget(&ledger, SHOP, fp, now), use_of(0, 0, 60));
        let slot = ledger.reserve(&context, now, now).expect("a slot");
        let create = decide(slot, &world).expect("a body");
        assert_eq!(
            create.decision().outcome(),
            &Outcome::NeedsHuman(NeedsHumanReason::Budget)
        );
        let object = created(create.body(), now, Uid::from_bytes([fp as u8; 16]));
        create.commit(CreateResult::Created(&object));
    }
    assert_eq!(ledger.count(), 70);
    assert_eq!(
        budget(&ledger, SHOP, 30, at(start.unix() + 600)),
        use_of(0, 0, 60)
    );
    assert_eq!(budget(&ledger, SHOP, 30, at(start.unix() + HOUR)), NONE);
}

#[test]
fn cooldown_records_do_not_extend_the_cooldown() {
    let t = T0;
    let mut items = vec![item(SHOP, 5, "rollout-undo", at(t))];
    for hour in 1..=6 {
        items.push(with_reason(
            SHOP,
            5,
            "needs-human",
            "cooldown",
            at(t + hour * HOUR),
        ));
    }
    let ledger = ledger_of(&items, at(t + 6 * HOUR));
    assert_eq!(
        budget(&ledger, SHOP, 5, at(t + 6 * HOUR - 1)).fingerprint_last_6h,
        1
    );
    assert_eq!(budget(&ledger, SHOP, 5, at(t + 6 * HOUR)), NONE);
}

#[test]
fn a_fingerprint_counts_only_in_its_namespace() {
    let now = at(T0);
    let ledger = ledger_of(&[item("other", 5, "inspect", now)], now);
    assert_eq!(budget(&ledger, SHOP, 5, now), use_of(0, 0, 1));
    assert_eq!(budget(&ledger, "other", 5, now), use_of(1, 1, 1));
    assert_eq!(budget(&ledger, "other", 6, now), use_of(0, 1, 1));
}

#[test]
fn records_drop_out_at_exactly_one_and_six_hours() {
    let now = at(T0 + 7 * HOUR);
    let ledger = ledger_of(
        &[
            item(SHOP, 1, "inspect", at(now.unix() - HOUR + 1)),
            item(SHOP, 2, "inspect", at(now.unix() - HOUR)),
            item(SHOP, 3, "inspect", at(now.unix() - SIX_HOURS + 1)),
            item(SHOP, 4, "inspect", at(now.unix() - SIX_HOURS)),
        ],
        now,
    );
    // Only the first is younger than an hour: the namespace and the cluster count 1.
    assert_eq!(budget(&ledger, SHOP, 1, now), use_of(1, 1, 1));
    assert_eq!(budget(&ledger, SHOP, 2, now), use_of(1, 1, 1));
    assert_eq!(budget(&ledger, SHOP, 3, now), use_of(1, 1, 1));
    assert_eq!(budget(&ledger, SHOP, 4, now), use_of(0, 1, 1));
    let without_first = ledger_of(&[item(SHOP, 2, "inspect", at(now.unix() - HOUR))], now);
    assert_eq!(budget(&without_first, SHOP, 2, now), use_of(1, 0, 0));
}

#[test]
fn an_unknown_or_unreadable_action_counts() {
    let now = at(T0);
    let mut unknown = item(SHOP, 1, "delete-namespace", now);
    let mut missing = item(SHOP, 2, "inspect", now);
    missing["spec"]
        .as_object_mut()
        .expect("an object")
        .remove("action");
    let mut number = item(SHOP, 3, "inspect", now);
    number["spec"]["action"] = json!(5);
    let mut no_spec = item(SHOP, 4, "inspect", now);
    no_spec.as_object_mut().expect("an object").remove("spec");
    for (fp, record) in [(1, &unknown), (2, &missing), (3, &number), (4, &no_spec)] {
        let ledger = ledger_of(std::slice::from_ref(record), now);
        let expected_fingerprint = u32::from(fp != 4);
        assert_eq!(
            budget(&ledger, SHOP, fp, now),
            use_of(expected_fingerprint, 1, 1),
            "{fp}"
        );
    }
    // Without a readable fingerprint it counts in the namespace and the cluster only.
    unknown["spec"]["incident"]["fingerprint"] = json!("NOT-HEX");
    let ledger = ledger_of(&[unknown], now);
    assert_eq!(budget(&ledger, SHOP, 1, now), use_of(0, 1, 1));
}

#[test]
fn a_hundred_incidents_in_an_hour_give_ten_proposals() {
    let world = World::new(Detection::D008);
    let mut ledger = ledger_of(&[], at(T0));
    let (mut inspect, mut budget_held) = (0, 0);
    for fp in 0..100u64 {
        let now = at(T0 + fp * 30);
        let context = consistent(&world.incident, fp, now);
        let slot = ledger.reserve(&context, now, now).expect("a slot");
        let create = decide(slot, &world).expect("a body");
        match create.decision().outcome() {
            Outcome::Inspect(_) => inspect += 1,
            Outcome::NeedsHuman(NeedsHumanReason::Budget) => budget_held += 1,
            other => panic!("{other:?}"),
        }
        let object = created(create.body(), now, Uid::from_bytes([fp as u8; 16]));
        create.commit(CreateResult::Created(&object));
    }
    assert_eq!((inspect, budget_held), (10, 90));
    let end = at(T0 + 99 * 30);
    assert_eq!(budget(&ledger, SHOP, 1000, end), use_of(0, 10, 10));
    assert_eq!(ledger.count(), 100);
    assert_eq!(PER_NAMESPACE_PER_HOUR, 10);
}

#[test]
fn deleting_records_that_count_nowhere_changes_no_count() {
    let now = at(T0 + 8 * HOUR);
    let mut items = inspects(1, 3, 60, now);
    items.push(with_reason(
        SHOP,
        1,
        "none",
        "not-reproduced",
        at(now.unix() - 7 * HOUR),
    ));
    items.push(with_reason(
        SHOP,
        2,
        "needs-human",
        "budget",
        at(now.unix() - 7 * HOUR),
    ));
    let mut ledger = ledger_of(&items, now);
    let before = budget(&ledger, SHOP, 1, now);
    assert_eq!(before, use_of(1, 3, 3));
    let selected = ledger.sweep(RetentionDays::new(1).expect("days"), now);
    assert!(selected.is_empty());
    for record in &items[3..] {
        let deletion = Deletion {
            namespace: ns(SHOP),
            name: name(record["metadata"]["name"].as_str().expect("a name")),
            uid: Uid::parse(record["metadata"]["uid"].as_str().expect("a uid")).expect("a uid"),
            resource_version: ResourceVersion::new("12345").expect("a version"),
        };
        ledger.deleted(&deletion);
    }
    assert_eq!(ledger.count(), 3);
    assert_eq!(budget(&ledger, SHOP, 1, now), before);
}

#[test]
fn the_cap_at_499_500_and_501() {
    let now = at(T0 + 8 * HOUR);
    let world = World::new(Detection::D008);
    let context = consistent(&world.incident, 9999, now);
    for (listed, expected) in [
        (499, Ok(())),
        (500, Err(Skip::AtCap)),
        (501, Err(Skip::AtCap)),
    ] {
        let mut ledger = ledger_of(&inspects(0, listed, 7 * HOUR, now), now);
        let result = ledger.reserve(&context, now, now).map(|_| ());
        assert_eq!(result, expected, "{listed}");
    }
    // At 499, one create reaches the cap; the next Incident is skipped.
    let mut ledger = ledger_of(&inspects(0, 499, 7 * HOUR, now), now);
    let slot = ledger.reserve(&context, now, now).expect("a slot");
    decide(slot, &world)
        .expect("a body")
        .commit(CreateResult::Unknown);
    assert_eq!(ledger.count(), CAP);
    let next = consistent(&world.incident, 10_000, now);
    assert_eq!(
        ledger.reserve(&next, now, now).map(|_| ()),
        Err(Skip::AtCap)
    );
    // A delete brings it below.
    let deletions = ledger.sweep(RetentionDays::new(30).expect("days"), now);
    assert_eq!(deletions.len(), 1);
    ledger.deleted(&deletions[0]);
    assert_eq!(ledger.count(), CAP - 1);
    assert!(ledger.reserve(&next, now, now).is_ok());
}

#[test]
fn a_claimed_name_is_skipped_without_a_create() {
    let now = at(T0 + 10);
    let world = World::new(Detection::D008);
    let context = consistent(&world.incident, 42, now);
    // Listed: the name the Incident's record would take.
    let mut listed = item(SHOP, 42, "none", now);
    listed["metadata"]["name"] = json!(context.record_name().as_str());
    let mut ledger = ledger_of(&[listed], now);
    assert!(ledger.is_claimed(&ns(SHOP), context.record_name()));
    assert_eq!(
        ledger.reserve(&context, now, now).map(|_| ()),
        Err(Skip::Claimed)
    );
    // The same name in another namespace is another record.
    let elsewhere = context_with(ns("other"), consistent_target(&world.incident), 42, now);
    assert!(ledger.reserve(&elsewhere, now, now).is_ok());
}

#[test]
fn the_three_create_results() {
    let world = World::new(Detection::D008);
    let start = at(T0);
    let now = at(T0 + 60);
    let mut ledger = ledger_of(&[], start);

    // Created: the entry takes the response's UID and resourceVersion, and its time when it is
    // not before the slot's `now`.
    let first = consistent(&world.incident, 1, now);
    let slot = ledger.reserve(&first, now, now).expect("a slot");
    let create = decide(slot, &world).expect("a body");
    let object = created(create.body(), at(T0 + 70), Uid::from_bytes([7; 16]));
    create.commit(CreateResult::Created(&object));
    assert_eq!(ledger.count(), 1);
    assert_eq!(budget(&ledger, SHOP, 1, now), use_of(1, 1, 1));
    assert_eq!(
        budget(&ledger, SHOP, 1, at(T0 + 70 + HOUR - 1)),
        use_of(1, 1, 1)
    );
    assert_eq!(
        budget(&ledger, SHOP, 1, at(T0 + 70 + HOUR)),
        use_of(1, 0, 0)
    );
    assert_eq!(
        ledger.reserve(&first, now, now).map(|_| ()),
        Err(Skip::Claimed)
    );
    let later = at(T0 + 70 + 6 * HOUR + 1);
    let deletions = ledger.sweep(RetentionDays::new(1).expect("days"), at(T0 + 70 + DAY));
    assert_eq!(deletions.len(), 1);
    assert_eq!(deletions[0].uid, Uid::from_bytes([7; 16]));
    assert_eq!(deletions[0].resource_version.as_str(), "777");
    assert!(
        ledger
            .sweep(RetentionDays::new(1).expect("days"), later)
            .is_empty()
    );

    // Unknown: counted at now, with no UID, so the sweep never selects it.
    let second = consistent(&world.incident, 2, now);
    let slot = ledger.reserve(&second, now, now).expect("a slot");
    decide(slot, &world)
        .expect("a body")
        .commit(CreateResult::Unknown);
    assert_eq!(ledger.count(), 2);
    assert_eq!(budget(&ledger, SHOP, 2, now), use_of(1, 2, 2));
    assert_eq!(
        ledger.reserve(&second, now, now).map(|_| ()),
        Err(Skip::Claimed)
    );
    let deletions = ledger.sweep(RetentionDays::new(1).expect("days"), at(T0 + 70 + DAY));
    assert_eq!(deletions.len(), 1, "only the created record has its UID");

    // AlreadyExists: claimed, not counted.
    let third = consistent(&world.incident, 3, now);
    let slot = ledger.reserve(&third, now, now).expect("a slot");
    decide(slot, &world)
        .expect("a body")
        .commit(CreateResult::AlreadyExists);
    assert_eq!(ledger.count(), 2);
    assert_eq!(budget(&ledger, SHOP, 3, now), use_of(0, 2, 2));
    assert!(ledger.is_claimed(&ns(SHOP), third.record_name()));
    assert_eq!(
        ledger.reserve(&third, now, now).map(|_| ()),
        Err(Skip::Claimed)
    );
    assert_eq!(ledger.names().len(), 3);

    // A create dropped without a result counts as Unknown.
    let fourth = consistent(&world.incident, 4, now);
    let slot = ledger.reserve(&fourth, now, now).expect("a slot");
    drop(decide(slot, &world).expect("a body"));
    assert_eq!(ledger.count(), 3);
    assert_eq!(budget(&ledger, SHOP, 4, now), use_of(1, 3, 3));
}

/// The reading taken for an unknown create: it counts at `now` as its decision would, so an
/// unknown `needs-human` never extends a limit.
#[test]
fn an_unknown_create_of_a_needs_human_does_not_spend() {
    let world = World::new(Detection::D001);
    let now = at(T0 + 3 * HOUR);
    // Fingerprint 1 spent its 6 hours two hours ago: the rollback is held for the cooldown.
    let mut ledger = ledger_of(&inspects(1, 1, 2 * HOUR, now), now);
    let context = consistent(&world.incident, 1, now);
    let slot = ledger.reserve(&context, now, now).expect("a slot");
    let create = decide(slot, &world).expect("a body");
    assert_eq!(
        create.decision().outcome(),
        &Outcome::NeedsHuman(NeedsHumanReason::Cooldown)
    );
    create.commit(CreateResult::Unknown);
    assert_eq!(ledger.count(), 2);
    assert_eq!(budget(&ledger, SHOP, 1, now), use_of(1, 0, 0));
}

#[test]
fn a_refused_mapping_writes_and_claims_nothing() {
    let world = World::new(Detection::D001);
    let now = at(T0 + 3 * HOUR);
    // Fingerprint 2 spent its 6 hours in both namespaces: its rollback is held, and the
    // needs-human names no object the mapping could compare.
    let spent = [
        item(SHOP, 2, "inspect", at(now.unix() - 2 * HOUR)),
        item("other", 2, "inspect", at(now.unix() - 2 * HOUR)),
    ];
    let mut ledger = ledger_of(&spent, now);
    let target = consistent_target(&world.incident);
    let renamed = Target {
        name: name("api"),
        ..target.clone()
    };
    let other_uid = Target {
        uid: Some(ELSEWHERE),
        ..target.clone()
    };
    for (namespace, target, fingerprint, refused) in [
        // The rollback names the Deployment `web`, not the context's target.
        (ns(SHOP), renamed, 1, Refused::TargetDiffers),
        // The Incident's object has another UID than the context's target.
        (ns(SHOP), other_uid, 2, Refused::TargetDiffers),
        // The Incident is in another namespace than the context.
        (ns("other"), target, 2, Refused::NamespaceDiffers),
    ] {
        let context = context_with(namespace.clone(), target, fingerprint, now);
        let slot = ledger.reserve(&context, now, now).expect("a slot");
        assert_eq!(decide(slot, &world).map(|_| ()), Err(refused));
        assert_eq!(ledger.count(), 2);
        assert!(!ledger.is_claimed(&namespace, context.record_name()));
    }
    let context = consistent(&world.incident, 2, now);
    let slot = ledger.reserve(&context, now, now).expect("a slot");
    let create = decide(slot, &world).expect("a body");
    assert_eq!(
        create.decision().outcome(),
        &Outcome::NeedsHuman(NeedsHumanReason::Cooldown)
    );
    create.commit(CreateResult::Unknown);
    assert_eq!(ledger.count(), 3);
}

#[test]
fn the_targets_kind_is_read_from_its_pair() {
    for (kind, api_version, name) in KINDS {
        assert_eq!(target(api_version, name, "web", None).object_kind(), kind);
    }
    // A known kind of another group or version, or a known version of another kind, is Other.
    for (api_version, name) in [
        ("apps/v1beta1", "Deployment"),
        ("extensions/v1beta1", "Deployment"),
        ("example.com/v1", "Deployment"),
        ("v1", "Deployment"),
        ("apps/v1", "Pod"),
        ("batch/v1beta1", "CronJob"),
        ("batch/v1", "Deployment"),
        ("autoscaling/v1", "HorizontalPodAutoscaler"),
        ("apps/v1", "Job"),
        ("v1", "ReplicaSet"),
    ] {
        let other = target(api_version, name, "web", None);
        assert_eq!(
            other.object_kind(),
            ObjectKind::Other,
            "{api_version} {name}"
        );
    }
}

/// The Incident's `object.kind` against the target's, with UIDs on both sides and on neither:
/// a context whose target is of another kind is refused, nothing written or claimed, and one of
/// the same kind is decided.
#[test]
fn decide_refuses_a_target_of_another_kind() {
    let now = at(T0 + 3 * HOUR);
    for uid in [Some(DEPLOYMENT), None] {
        for (incident_kind, _, _) in KINDS {
            for (target_kind, api_version, name) in KINDS {
                let mut world = World::new(Detection::D001);
                world.incident.object.kind = incident_kind;
                world.incident.object.uid = uid;
                let mut ledger = ledger_of(&[], now);
                let context = context_with(ns(SHOP), target(api_version, name, "web", uid), 1, now);
                let slot = ledger.reserve(&context, now, now).expect("a slot");
                let decided = decide(slot, &world).map(|_| ());
                if target_kind == incident_kind {
                    assert_eq!(decided, Ok(()), "{incident_kind:?} {uid:?}");
                    assert_eq!(ledger.count(), 1);
                } else {
                    assert_eq!(
                        decided,
                        Err(Refused::TargetDiffers),
                        "{incident_kind:?} {target_kind:?} {uid:?}"
                    );
                    assert_eq!(ledger.count(), 0);
                    assert!(!ledger.is_claimed(&ns(SHOP), context.record_name()));
                }
            }
        }
    }
    // A Deployment of another group: the UIDs agree, the pair does not.
    let world = World::new(Detection::D001);
    let mut ledger = ledger_of(&[], now);
    let beta = target(
        "apps/v1beta1",
        "Deployment",
        "web",
        world.incident.object.uid,
    );
    let context = context_with(ns(SHOP), beta, 1, now);
    let slot = ledger.reserve(&context, now, now).expect("a slot");
    assert_eq!(
        decide(slot, &world).map(|_| ()),
        Err(Refused::TargetDiffers)
    );
    assert_eq!(ledger.count(), 0);
}

/// A `now` that goes back, before the list's and before an earlier slot's, lowers no count and
/// frees no claimed name: a record dated after `now` counts in every window, and a name claimed
/// by another writer is kept while its Incident is decidable, which it is at an earlier `now`.
#[test]
fn a_now_that_goes_back_lowers_no_count_and_frees_no_name() {
    let listed_at = at(T0 + 8 * HOUR);
    let before = |time: Time, seconds: u64| at(time.unix() - seconds);
    let items = [
        item(SHOP, 1, "inspect", before(listed_at, 20 * 60)),
        item(SHOP, 2, "rollout-undo", before(listed_at, 2 * HOUR)),
        item("other", 1, "inspect", before(listed_at, 5 * HOUR)),
        item(SHOP, 3, "none", before(listed_at, 10 * 60)),
        // Dated after the list's `now`.
        item(SHOP, 4, "inspect", at(listed_at.unix() + 10 * 60)),
    ];
    let mut ledger = ledger_of(&items, listed_at);
    let all = |ledger: &Ledger, now: Time| -> Vec<BudgetUse> {
        [SHOP, "other"]
            .into_iter()
            .flat_map(|namespace| (1..=6).map(move |fp| (namespace, fp)))
            .map(|(namespace, fp)| budget(ledger, namespace, fp, now))
            .collect()
    };
    let not_lower = |earlier: &[BudgetUse], later: &[BudgetUse]| {
        earlier.iter().zip(later).all(|(e, l)| {
            e.fingerprint_last_6h >= l.fingerprint_last_6h
                && e.namespace_last_hour >= l.namespace_last_hour
                && e.cluster_last_hour >= l.cluster_last_hour
        })
    };
    let backs = [1, 60, HOUR, 3 * HOUR, 7 * HOUR, DAY];
    let at_list = all(&ledger, listed_at);
    assert_eq!(budget(&ledger, SHOP, 4, listed_at), use_of(1, 2, 2));
    for back in backs {
        assert!(
            not_lower(&all(&ledger, before(listed_at, back)), &at_list),
            "{back}"
        );
    }

    // At a later slot, kurita creates one record and finds another claimed by another writer.
    let slot_now = at(listed_at.unix() + 30 * 60);
    let world = World::new(Detection::D001);
    let mine = consistent(&world.incident, 5, slot_now);
    let slot = ledger.reserve(&mine, slot_now, slot_now).expect("a slot");
    let create = decide(slot, &world).expect("a body");
    assert!(create.decision().outcome().spends_budget());
    let object = created(create.body(), slot_now, Uid::from_bytes([5; 16]));
    create.commit(CreateResult::Created(&object));
    let theirs = consistent(&world.incident, 6, slot_now);
    let slot = ledger.reserve(&theirs, slot_now, slot_now).expect("a slot");
    let create = decide(slot, &world).expect("a body");
    create.commit(CreateResult::AlreadyExists);
    let at_slot = all(&ledger, slot_now);
    for back in backs.into_iter().chain([30 * 60 + 1, 2 * HOUR]) {
        let now = before(slot_now, back);
        assert!(not_lower(&all(&ledger, now), &at_slot), "{back}");
        for context in [&mine, &theirs] {
            let incident_created = before(now, SIX_HOURS - 1);
            assert_eq!(
                ledger.reserve(context, incident_created, now).map(|_| ()),
                Err(Skip::Claimed),
                "{back}"
            );
        }
    }
    // Back at the slot's `now`, the claimed name is still claimed.
    assert_eq!(
        ledger.reserve(&theirs, slot_now, slot_now).map(|_| ()),
        Err(Skip::Claimed)
    );
}

#[test]
fn an_incident_six_hours_old_is_not_decided() {
    let world = World::new(Detection::D008);
    let now = at(T0 + 6 * HOUR);
    let mut ledger = ledger_of(&[], now);
    let context = consistent(&world.incident, 1, now);
    assert_eq!(
        ledger.reserve(&context, at(T0), now).map(|_| ()),
        Err(Skip::TooOld)
    );
    assert!(ledger.reserve(&context, at(T0 + 1), now).is_ok());
    // One dated after now is younger.
    assert!(ledger.reserve(&context, at(T0 + 7 * HOUR), now).is_ok());
    assert!(decidable(at(T0 + 1), now));
    assert!(!decidable(at(T0), now));
}

#[test]
fn the_names_claimed_by_others_are_bounded() {
    let world = World::new(Detection::D008);
    let now = at(T0);
    let mut ledger = ledger_of(&[], now);
    for fp in 0..MAX_CLAIMED as u64 {
        let context = consistent(&world.incident, fp, now);
        let slot = ledger.reserve(&context, now, now).expect("a slot");
        decide(slot, &world)
            .expect("a body")
            .commit(CreateResult::AlreadyExists);
    }
    assert_eq!(ledger.count(), 0);
    let next = consistent(&world.incident, 100_000, now);
    assert_eq!(
        ledger.reserve(&next, now, now).map(|_| ()),
        Err(Skip::ClaimedFull)
    );
    // Once their Incidents are 6 hours old they are forgotten.
    let later = at(T0 + 6 * HOUR);
    assert!(ledger.reserve(&next, later, later).is_ok());
    assert_eq!(ledger.names().len(), 0);
}

#[test]
fn a_list_that_gives_no_ledger() {
    let now = at(T0);
    let good = item(SHOP, 1, "inspect", now);
    let remove = |path: &[&str]| {
        let mut item = good.clone();
        let (last, parents) = path.split_last().expect("a path");
        let parent = parents.iter().fold(&mut item, |v, key| &mut v[*key]);
        parent.as_object_mut().expect("an object").remove(*last);
        item
    };
    let set = |path: &[&str], value: Value| {
        let mut item = good.clone();
        *path.iter().fold(&mut item, |v, key| &mut v[*key]) = value;
        item
    };
    let error = |items: &[Value]| Ledger::from_list(Listing::Complete(items), now).map(|_| ());
    assert_eq!(
        Ledger::from_list(Listing::<&[Value]>::Incomplete, now).map(|_| ()),
        Err(NoLedger::Incomplete)
    );
    assert_eq!(
        error(&[remove(&["metadata", "creationTimestamp"])]),
        Err(NoLedger::CreationTimestamp)
    );
    assert_eq!(
        error(&[set(
            &["metadata", "creationTimestamp"],
            json!("2026-11-24T00:00:00.5Z")
        )]),
        Err(NoLedger::CreationTimestamp)
    );
    assert_eq!(
        error(&[remove(&["metadata", "namespace"])]),
        Err(NoLedger::Namespace)
    );
    assert_eq!(
        error(&[set(&["metadata", "namespace"], json!("Shop"))]),
        Err(NoLedger::Namespace)
    );
    assert_eq!(error(&[remove(&["metadata", "name"])]), Err(NoLedger::Name));
    assert_eq!(
        error(&[set(&["metadata", "name"], json!(7))]),
        Err(NoLedger::Name)
    );
    assert_eq!(
        error(&[good.clone(), good.clone()]),
        Err(NoLedger::Duplicate)
    );
    // Missing UID, resourceVersion or spec still give a ledger.
    assert_eq!(error(&[remove(&["metadata", "uid"])]), Ok(()));
    assert_eq!(error(&[remove(&["metadata", "resourceVersion"])]), Ok(()));
    assert_eq!(error(&[remove(&["spec"])]), Ok(()));
}

#[test]
fn a_future_dated_record_counts_and_is_never_swept() {
    let now = at(T0 + 2 * DAY);
    let ledger = ledger_of(&[item(SHOP, 1, "inspect", at(now.unix() + HOUR))], now);
    assert_eq!(ledger.future_dated(), 1);
    assert_eq!(budget(&ledger, SHOP, 1, now), use_of(1, 1, 1));
    assert!(
        ledger
            .sweep(RetentionDays::new(1).expect("days"), now)
            .is_empty()
    );
}

#[test]
fn the_list_bound() {
    let now = at(T0 + 3 * DAY);
    let mut items: Vec<Value> = (0..MAX_LISTED as u64)
        .map(|fp| item(SHOP, fp, "none", at(now.unix() - (fp % 3) * DAY - 60)))
        .collect();
    let ledger = ledger_of(&items, now);
    assert_eq!(ledger.count(), MAX_LISTED);
    items.push(item(SHOP, 1 << 40, "none", now));
    assert_eq!(
        Ledger::from_list(Listing::Complete(&items), now).map(|_| ()),
        Err(NoLedger::TooLong)
    );
    // From that partial view, the sweep selects by age only.
    let selected = sweep_by_age(&items, RetentionDays::new(1).expect("days"), now);
    let old = items
        .iter()
        .filter(|i| {
            let created = Time::parse(i["metadata"]["creationTimestamp"].as_str().expect("time"))
                .expect("a time");
            now.unix() - created.unix() >= DAY
        })
        .count();
    assert_eq!(selected.len(), old);
    assert!(old > 0 && old < items.len());
}

#[test]
fn the_sweep_never_selects_a_record_younger_than_six_hours() {
    let now = at(T0 + 3 * DAY);
    let days = RetentionDays::new(1).expect("days");
    // 600 records, all younger than 6 hours: the count is past the cap, nothing is selected.
    let young = inspects(0, 600, SIX_HOURS - 1, now);
    assert!(ledger_of(&young, now).sweep(days, now).is_empty());
    assert!(sweep_by_age(&young, days, now).is_empty());
    // Exactly 6 hours old is not more than 6 hours old.
    let six = inspects(0, 600, SIX_HOURS, now);
    assert!(ledger_of(&six, now).sweep(days, now).is_empty());

    // 400 young and 200 seven hours old: the oldest go until 499 are left.
    let mut items = inspects(0, 400, HOUR, now);
    items.extend((400..600).map(|fp| item(SHOP, fp, "none", at(now.unix() - 7 * HOUR - fp))));
    let selected = ledger_of(&items, now).sweep(days, now);
    assert_eq!(selected.len(), 600 - (CAP - 1));
    let oldest: std::collections::BTreeSet<String> = (499..600)
        .map(|fp| format!("kurita.{fp:016x}.{}", now.unix() - 7 * HOUR - fp))
        .collect();
    let names: std::collections::BTreeSet<String> = selected
        .iter()
        .map(|d| d.name.as_str().to_owned())
        .collect();
    assert_eq!(names, oldest);

    // Past the retention, every record goes; the at-cap rule adds nothing below the cap.
    let mut items = inspects(0, 10, HOUR, now);
    items.extend((10..20).map(|fp| item(SHOP, fp, "none", at(now.unix() - DAY))));
    items.extend((20..30).map(|fp| item(SHOP, fp, "none", at(now.unix() - DAY + 1))));
    let selected = ledger_of(&items, now).sweep(days, now);
    assert_eq!(selected.len(), 10);
    assert_eq!(sweep_by_age(&items, days, now), selected);
}

#[test]
fn the_entry_fits_its_byte_bound() {
    let (key, entry) = Ledger::entry_size();
    // BTreeMap keeps keys and values inline in nodes of 11 that are at least 5 full, and an
    // internal node per 6 or more leaves; 3 × the inline size covers both. The heap: a
    // namespace of 63 bytes, a name of 253 and a resourceVersion of 64, rounded up to 8.
    let inline = 3 * (key + entry);
    let heap = 64 + 256 + 64;
    assert!(
        inline + heap <= ENTRY_BYTES,
        "{key} + {entry}: {}",
        inline + heap
    );
    assert_eq!((MAX_LISTED + MAX_CLAIMED) * ENTRY_BYTES, 2_560_000);
    // A candidate of `sweep_too_long` holds the same strings in a map of the same kind.
    let (key, value) = Ledger::candidate_size();
    assert!(
        3 * (key + value) + heap <= ENTRY_BYTES,
        "{key} + {value}: {}",
        3 * (key + value) + heap
    );
    // A delete in the `Vec` a sweep returns: twice its inline size, since a `Vec` grown by
    // doubling holds at most twice what it uses, and the same strings.
    let deletion = 2 * size_of::<Deletion>() + heap;
    assert!(deletion <= DELETION_BYTES, "{deletion}");
    // The walk, or the ledger: at most 2,500 of either bound, one at a time.
    assert_eq!((MAX_LISTED + SWEEP_BATCH) * ENTRY_BYTES, 2_560_000);
    // `Ledger::sweep` sorts borrowed candidates, at most one per entry, in a `Vec` of at most
    // twice their number; 48 bytes bound one.
    let scratch = 2 * Ledger::sweep_candidate_size();
    assert!(scratch <= 48, "{scratch}");
    // The ledger, its sweep's candidates and what it returns, at most one delete per entry: the
    // peak.
    assert_eq!(
        (MAX_LISTED + MAX_CLAIMED) * ENTRY_BYTES + MAX_LISTED * (48 + DELETION_BYTES),
        3_808_000
    );
}

// The sequences of review round 1 that the types now forbid, and the type that forbids each:
//
// - Read the counts through a slot (or `Ledger::budget_for`), drop it, decide two Incidents with
//   them outside any slot, then record each through its own slot: `Slot` has no method that takes
//   a `Decision`. `Slot::decide` takes the Incident and the live reads and runs the core's
//   `decide` with the slot's own counts, and the mapping is not exported from the module, so a
//   `Decision` made outside a slot gives no body.
// - Record, through a later slot, a decision made from an earlier slot's counts: the same.
// - Clone the ledger and hold a slot on each copy: `Ledger` is not `Clone`, which
//   `the_ledger_is_not_clone` checks at compile time.
//
// `counts_read_before_a_slot_do_not_spend_its_room` runs what is left of those sequences.

#[test]
fn counts_read_before_a_slot_do_not_spend_its_room() {
    let world = World::new(Detection::D008);
    let now = at(T0 + 3 * HOUR);
    let mut ledger = ledger_of(&inspects(0, 9, 60, now), now);
    let a = consistent(&world.incident, 100, now);
    let b = consistent(&world.incident, 101, now);
    // A slot taken and let go writes nothing.
    assert!(ledger.reserve(&a, now, now).is_ok());
    let read = budget(&ledger, SHOP, 100, now);
    assert_eq!(read, use_of(0, 9, 9));
    // A decision made from those counts outside a slot would spend the tenth: nothing records it.
    let outside = world.with_budget(read).decide();
    assert!(matches!(outside.outcome(), Outcome::Inspect(_)));
    // B spends the tenth through its slot.
    let create = decide(ledger.reserve(&b, now, now).expect("a slot"), &world).expect("a body");
    assert!(matches!(create.decision().outcome(), Outcome::Inspect(_)));
    let object = created(create.body(), now, Uid::from_bytes([1; 16]));
    create.commit(CreateResult::Created(&object));
    // A, through a later slot, reads ten and is held for the budget.
    let create = decide(ledger.reserve(&a, now, now).expect("a slot"), &world).expect("a body");
    assert_eq!(
        create.decision().outcome(),
        &Outcome::NeedsHuman(NeedsHumanReason::Budget)
    );
    let object = created(create.body(), now, Uid::from_bytes([2; 16]));
    create.commit(CreateResult::Created(&object));
    assert_eq!(budget(&ledger, SHOP, 999, now), use_of(0, 10, 10));
}

/// Implemented twice for a type that is `Clone`, which makes the call in
/// `the_ledger_is_not_clone` ambiguous and the tests fail to compile.
trait NotClone<Marker> {
    fn holds() {}
}

impl<T> NotClone<()> for T {}

impl<T: Clone> NotClone<u8> for T {}

#[test]
fn the_ledger_is_not_clone() {
    <Ledger as NotClone<_>>::holds();
}

/// Probe `p2` of review round 1: answers dated 7 hours before `now` count at `now`, so the budget
/// stops the run and the sweep selects none of them.
#[test]
fn a_create_answered_before_now_counts_at_now() {
    let world = World::new(Detection::D008);
    let now = at(T0 + 10 * HOUR);
    let past = at(now.unix() - 7 * HOUR);
    let mut ledger = ledger_of(&[], now);
    let (mut inspect, mut held) = (0, 0);
    for fp in 0..30u64 {
        let context = consistent(&world.incident, fp, now);
        let create =
            decide(ledger.reserve(&context, now, now).expect("a slot"), &world).expect("a body");
        match create.decision().outcome() {
            Outcome::Inspect(_) => inspect += 1,
            Outcome::NeedsHuman(NeedsHumanReason::Budget) => held += 1,
            other => panic!("{other:?}"),
        }
        let object = created(create.body(), past, Uid::from_bytes([fp as u8 + 1; 16]));
        create.commit(CreateResult::Created(&object));
    }
    assert_eq!((inspect, held), (10, 20));
    assert_eq!(budget(&ledger, SHOP, 999, now), use_of(0, 10, 10));
    let days = RetentionDays::new(7).expect("days");
    assert!(ledger.sweep(days, now).is_empty());
    // At the cap, the sweep still selects none of them.
    let filler: Vec<Value> = (1000..1499)
        .map(|fp| item("other", fp, "none", now))
        .collect();
    let mut ledger = ledger_of(&filler, now);
    let context = consistent(&world.incident, 5000, now);
    let create =
        decide(ledger.reserve(&context, now, now).expect("a slot"), &world).expect("a body");
    let object = created(create.body(), past, Uid::from_bytes([7; 16]));
    create.commit(CreateResult::Created(&object));
    assert_eq!(ledger.count(), CAP);
    assert!(ledger.sweep(days, now).is_empty());
    assert!(ledger.sweep(days, at(now.unix() + SIX_HOURS)).is_empty());
    assert_eq!(ledger.sweep(days, at(now.unix() + SIX_HOURS + 1)).len(), 1);
}

#[test]
fn a_listed_record_counts_by_its_creation_timestamp_not_its_proposed_at() {
    let now = at(T0 + 7 * HOUR);
    // Each record sits on one side of a window's edge by `creationTimestamp` and on the other by
    // `spec.proposedAt`.
    for (created_age, proposed_age, expected) in [
        (HOUR - 1, HOUR, use_of(1, 1, 1)),
        (HOUR, HOUR - 1, use_of(1, 0, 0)),
        (SIX_HOURS - 1, SIX_HOURS, use_of(1, 0, 0)),
        (SIX_HOURS, SIX_HOURS - 1, NONE),
    ] {
        let mut record = item(SHOP, 1, "inspect", at(now.unix() - created_age));
        record["spec"]["proposedAt"] = json!(at(now.unix() - proposed_age).to_string());
        let ledger = ledger_of(&[record], now);
        assert_eq!(budget(&ledger, SHOP, 1, now), expected, "{created_age}");
    }
}

#[test]
fn a_delete_reported_for_another_uid_changes_nothing() {
    let now = at(T0 + 8 * HOUR);
    let items = inspects(1, 2, 60, now);
    let mut ledger = ledger_of(&items, now);
    let before = budget(&ledger, SHOP, 1, now);
    let record = &items[0];
    let record_name = name(record["metadata"]["name"].as_str().expect("a name"));
    let mut deletion = Deletion {
        namespace: ns(SHOP),
        name: record_name.clone(),
        uid: ELSEWHERE,
        resource_version: ResourceVersion::new("12345").expect("a version"),
    };
    ledger.deleted(&deletion);
    assert_eq!(ledger.count(), 2);
    assert_eq!(budget(&ledger, SHOP, 1, now), before);
    assert!(ledger.is_claimed(&ns(SHOP), &record_name));
    deletion.uid = Uid::parse(record["metadata"]["uid"].as_str().expect("a uid")).expect("a uid");
    ledger.deleted(&deletion);
    assert_eq!(ledger.count(), 1);
    assert!(!ledger.is_claimed(&ns(SHOP), &record_name));
}

/// A list of `total` records in `shop`, each `age(fp)` seconds old at `now`.
fn aged(total: u64, now: Time, age: impl Fn(u64) -> u64) -> Vec<Value> {
    (0..total)
        .map(|fp| item(SHOP, fp, "none", at(now.unix() - age(fp))))
        .collect()
}

#[test]
fn a_list_too_long_for_a_ledger_still_sweeps_its_oldest() {
    let now = at(T0 + 3 * DAY);
    for total in [MAX_LISTED as u64 + 1, 5_000] {
        // All younger than 6 hours, one exactly 6 hours old and one dated after now: nothing is
        // selected.
        let mut young = aged(total - 2, now, |fp| fp % SIX_HOURS);
        young.push(item(SHOP, 1 << 40, "inspect", at(now.unix() - SIX_HOURS)));
        young.push(item(SHOP, 1 << 41, "inspect", at(now.unix() + HOUR)));
        assert_eq!(
            Ledger::from_list(Listing::Complete(&young), now).map(|_| ()),
            Err(NoLedger::TooLong)
        );
        assert!(sweep_too_long(Listing::Complete(&young), now).is_empty());

        // One in seven older than 6 hours: the oldest of them go, at most a batch.
        let age = |fp: u64| {
            if fp.is_multiple_of(7) {
                SIX_HOURS + 1 + fp
            } else {
                fp % SIX_HOURS
            }
        };
        let items = aged(total, now, age);
        assert_eq!(
            Ledger::from_list(Listing::Complete(&items), now).map(|_| ()),
            Err(NoLedger::TooLong)
        );
        let selected = sweep_too_long(Listing::Complete(&items), now);
        let mut old: Vec<u64> = (0..total).filter(|fp| fp.is_multiple_of(7)).collect();
        old.sort_by_key(|fp| std::cmp::Reverse(age(*fp)));
        old.truncate(SWEEP_BATCH);
        let expected: Vec<String> = old
            .iter()
            .map(|fp| format!("kurita.{fp:016x}.{}", now.unix() - age(*fp)))
            .collect();
        let names: Vec<String> = selected
            .iter()
            .map(|d| d.name.as_str().to_owned())
            .collect();
        assert_eq!(names, expected, "{total}");
        assert_eq!(selected.len(), SWEEP_BATCH.min(total.div_ceil(7) as usize));
        // The same selection from the list in another order.
        let reversed: Vec<&Value> = items.iter().rev().collect();
        assert_eq!(sweep_too_long(Listing::Complete(reversed), now), selected);
    }
    // Nothing from an incomplete list, nor from one that gives a ledger.
    assert!(sweep_too_long(Listing::<&[Value]>::Incomplete, now).is_empty());
    let fits = aged(MAX_LISTED as u64, now, |_| 7 * HOUR);
    assert!(sweep_too_long(Listing::Complete(&fits), now).is_empty());
    assert!(
        !ledger_of(&fits, now)
            .sweep(RetentionDays::new(7).expect("days"), now)
            .is_empty()
    );
    // A record without its UID or resourceVersion is never selected.
    let mut bare = aged(MAX_LISTED as u64 + 1, now, |fp| fp % HOUR);
    for (index, key) in [(0, "uid"), (1, "resourceVersion")] {
        bare[index]["metadata"]["creationTimestamp"] = json!(at(now.unix() - DAY).to_string());
        bare[index]["metadata"]
            .as_object_mut()
            .expect("an object")
            .remove(key);
    }
    assert!(sweep_too_long(Listing::Complete(&bare), now).is_empty());
}

/// Probe `q6` of review round 2: a create forgotten, which runs no code at all, still counts, so
/// the next slot reads the room it took.
#[test]
fn a_forgotten_create_still_counts() {
    let world = World::new(Detection::D008);
    let now = at(T0 + 3 * HOUR);
    let mut ledger = ledger_of(&inspects(0, 9, 60, now), now);
    let mut outcomes = Vec::new();
    for fp in [100, 101] {
        let context = consistent(&world.incident, fp, now);
        let create =
            decide(ledger.reserve(&context, now, now).expect("a slot"), &world).expect("a body");
        outcomes.push(create.decision().outcome().clone());
        std::mem::forget(create);
    }
    assert!(matches!(outcomes[0], Outcome::Inspect(_)));
    assert_eq!(outcomes[1], Outcome::NeedsHuman(NeedsHumanReason::Budget));
    // Both records count in the cap; only the inspect counts in the windows.
    assert_eq!(ledger.count(), 11);
    assert_eq!(budget(&ledger, SHOP, 999, now), use_of(0, 10, 10));
    assert_eq!(budget(&ledger, SHOP, 999, at(now.unix() + HOUR)), NONE);
    assert_eq!(
        budget(&ledger, SHOP, 100, at(now.unix() + HOUR)),
        use_of(1, 0, 0)
    );
    assert_eq!(budget(&ledger, SHOP, 100, at(now.unix() + SIX_HOURS)), NONE);
    // Without its UID, the sweep never selects it: the entry stays until the next ledger.
    let days = RetentionDays::new(1).expect("days");
    let later = ledger.sweep(days, at(now.unix() + 2 * DAY));
    assert_eq!(later.len(), 9);
}

/// The `inspect` records of indexes `range` in `shop`, the one of index `fp` `age(fp)` seconds old
/// at `now`.
fn inspects_aged(range: std::ops::Range<u64>, now: Time, age: impl Fn(u64) -> u64) -> Vec<Value> {
    range
        .map(|fp| item(SHOP, fp, "inspect", at(now.unix() - age(fp))))
        .collect()
}

/// The records of [`inspects_aged`] for `0..count`, built one page of `limit` at a time; each page
/// is dropped once `read` has seen it.
fn read_by_pages(
    count: u64,
    limit: u64,
    now: Time,
    age: impl Fn(u64) -> u64,
    mut read: impl FnMut(&Value),
) {
    for start in (0..count).step_by(limit as usize) {
        let page = inspects_aged(start..(start + limit).min(count), now, &age);
        for item in &page {
            read(item);
        }
    }
}

#[test]
fn a_list_read_page_by_page_gives_what_the_whole_list_gives() {
    let now = at(T0 + 3 * DAY);
    let age = |fp: u64| (fp * 37) % (2 * DAY);
    for count in [
        0,
        1,
        499,
        500,
        MAX_LISTED as u64,
        MAX_LISTED as u64 + 1,
        5_000,
    ] {
        let whole = inspects_aged(0..count, now, age);
        let mut reader = ListReader::new(now);
        read_by_pages(count, 250, now, age, |item| reader.read(item));
        let paged = reader.complete();
        match Ledger::from_list(Listing::Complete(&whole), now) {
            Ok(ledger) => {
                let paged = paged.expect("a ledger");
                assert_eq!(paged.count(), ledger.count());
                assert_eq!(paged.names(), ledger.names());
                let days = RetentionDays::new(1).expect("days");
                assert_eq!(paged.sweep(days, now), ledger.sweep(days, now));
                for fp in [0, 1, 7] {
                    assert_eq!(
                        budget(&paged, SHOP, fp, now),
                        budget(&ledger, SHOP, fp, now)
                    );
                }
            }
            Err(why) => {
                let unledgered = paged.map(|_| ()).expect_err("no ledger");
                assert_eq!(unledgered.why, why);
                assert_eq!(
                    unledgered.sweep,
                    sweep_too_long(Listing::Complete(&whole), now)
                );
                assert_eq!(unledgered.sweep.len(), SWEEP_BATCH);
            }
        }
        // `sweep_by_age` looks at each item alone: page by page, it selects the same.
        let days = RetentionDays::new(1).expect("days");
        let mut by_pages = Vec::new();
        read_by_pages(count, 250, now, age, |item| {
            by_pages.extend(sweep_by_age([item], days, now));
        });
        by_pages.truncate(MAX_LISTED);
        assert_eq!(by_pages, sweep_by_age(&whole, days, now), "{count}");
    }
    // A list cut short gives no ledger, however much was read.
    let mut reader = ListReader::new(now);
    read_by_pages(5_000, 250, now, age, |item| reader.read(item));
    assert_eq!(reader.incomplete(), NoLedger::Incomplete);
}

#[test]
fn a_list_reader_reports_the_first_reason_and_still_sweeps() {
    let now = at(T0 + 3 * DAY);
    let old = |_| 7 * HOUR;
    // An unreadable item first, then a list too long: the first reason, and the selection.
    let mut reader = ListReader::new(now);
    reader.read(&json!({"metadata": {"name": "kurita.x"}}));
    read_by_pages(MAX_LISTED as u64, 500, now, old, |item| reader.read(item));
    let unledgered = reader.complete().map(|_| ()).expect_err("no ledger");
    assert_eq!(unledgered.why, NoLedger::Namespace);
    assert_eq!(unledgered.sweep.len(), SWEEP_BATCH);
    // Exactly 2,000 items, one of them unreadable: not too long, so nothing to sweep.
    let mut reader = ListReader::new(now);
    reader.read(&json!({"metadata": {"name": "kurita.x"}}));
    read_by_pages(MAX_LISTED as u64 - 1, 500, now, old, |item| {
        reader.read(item)
    });
    assert_eq!(
        reader.complete().map(|_| ()),
        Err(Unledgered {
            why: NoLedger::Namespace,
            sweep: Vec::new()
        })
    );
    // A duplicate in a list that fits: no ledger, and nothing to sweep from it.
    let mut reader = ListReader::new(now);
    read_by_pages(10, 5, now, old, |item| reader.read(item));
    reader.read(&item(SHOP, 3, "inspect", at(now.unix() - old(3))));
    assert_eq!(
        reader.complete().map(|_| ()),
        Err(Unledgered {
            why: NoLedger::Duplicate,
            sweep: Vec::new()
        })
    );
}

/// An item that cannot be read still counts in the list's length.
#[test]
fn a_list_too_long_only_with_its_unreadable_items_still_sweeps() {
    let now = at(T0 + 3 * DAY);
    let mut items = aged(MAX_LISTED as u64, now, |_| 7 * HOUR);
    assert!(sweep_too_long(Listing::Complete(&items), now).is_empty());
    let mut unreadable = item(SHOP, 1 << 40, "none", at(now.unix() - DAY));
    unreadable["metadata"]
        .as_object_mut()
        .expect("an object")
        .remove("creationTimestamp");
    items.push(unreadable);
    assert_eq!(
        Ledger::from_list(Listing::Complete(&items), now).map(|_| ()),
        Err(NoLedger::TooLong)
    );
    let selected = sweep_too_long(Listing::Complete(&items), now);
    assert_eq!(selected.len(), SWEEP_BATCH);
    assert!(
        selected
            .iter()
            .all(|d| d.name.as_str() != format!("kurita.{:016x}.{}", 1u64 << 40, now.unix() - DAY))
    );
}

/// The walk holds at most `MAX_LISTED` entries and `SWEEP_BATCH` candidates whatever the list's
/// length, and no entry once the list failed.
#[test]
fn a_walk_holds_a_bounded_part_of_the_list() {
    let now = at(T0 + 3 * DAY);
    for unreadable_at in [None, Some(10), Some(3_000)] {
        let mut reader = ListReader::new(now);
        let mut read = 0;
        read_by_pages(
            5_000,
            250,
            now,
            |fp| 7 * HOUR + fp,
            |item| {
                if Some(read) == unreadable_at {
                    reader.read(&json!({"metadata": {"name": "kurita.x"}}));
                }
                reader.read(item);
                read += 1;
                let (entries, candidates) = reader.held();
                assert!(entries <= MAX_LISTED, "{read}: {entries}");
                assert!(candidates <= SWEEP_BATCH, "{read}: {candidates}");
                let failed = read > MAX_LISTED || unreadable_at.is_some_and(|at| read > at);
                if failed {
                    assert_eq!(entries, 0, "{read}");
                } else {
                    assert_eq!(entries, read, "{read}");
                }
            },
        );
        let unledgered = reader.complete().map(|_| ()).expect_err("no ledger");
        assert_eq!(unledgered.sweep.len(), SWEEP_BATCH);
    }
}
