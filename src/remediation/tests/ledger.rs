//! The ledger: 0008 point 8's cases, the cap, the claimed names, the create results, the list's
//! bounds and the sweep.

use super::mapping::decision;
use super::*;
use crate::decision::{NeedsHumanReason, NoneReason, Outcome, PER_NAMESPACE_PER_HOUR};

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
    let world = World::new(Detection::D001);
    let mut ledger = ledger_of(&[], at(T0));
    for fp in 0..10 {
        let now = at(T0 + fp * 60);
        let context = consistent(&world.incident, fp, now);
        let slot = ledger.reserve(&context, now, now).expect("a slot");
        assert_eq!(slot.budget(), NONE);
        let create = slot
            .record(&decision(
                Detection::D001,
                Outcome::NeedsHuman(NeedsHumanReason::Budget),
            ))
            .expect("a body");
        let object = created(create.body(), now, Uid::from_bytes([fp as u8; 16]));
        create.commit(CreateResult::Created(&object));
    }
    assert_eq!(ledger.count(), 10);
    assert_eq!(budget(&ledger, SHOP, 3, at(T0 + 600)), NONE);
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
        let decision = world.with_budget(slot.budget()).decide();
        match decision.outcome() {
            Outcome::Inspect(_) => inspect += 1,
            Outcome::NeedsHuman(NeedsHumanReason::Budget) => budget_held += 1,
            other => panic!("{other:?}"),
        }
        let create = slot.record(&decision).expect("a body");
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
    let decision = world.with_budget(slot.budget()).decide();
    slot.record(&decision)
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

    // Created: the entry takes the response's time, UID and resourceVersion.
    let first = consistent(&world.incident, 1, now);
    let slot = ledger.reserve(&first, now, now).expect("a slot");
    let decision = world.with_budget(slot.budget()).decide();
    let create = slot.record(&decision).expect("a body");
    let object = created(create.body(), at(T0 + 50), Uid::from_bytes([7; 16]));
    create.commit(CreateResult::Created(&object));
    assert_eq!(ledger.count(), 1);
    assert_eq!(budget(&ledger, SHOP, 1, now), use_of(1, 1, 1));
    assert_eq!(
        budget(&ledger, SHOP, 1, at(T0 + 50 + HOUR)),
        use_of(1, 0, 0)
    );
    assert_eq!(
        ledger.reserve(&first, now, now).map(|_| ()),
        Err(Skip::Claimed)
    );
    let later = at(T0 + 50 + 6 * HOUR + 1);
    let deletions = ledger.sweep(RetentionDays::new(1).expect("days"), at(T0 + 50 + DAY));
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
    let decision = world.with_budget(slot.budget()).decide();
    slot.record(&decision)
        .expect("a body")
        .commit(CreateResult::Unknown);
    assert_eq!(ledger.count(), 2);
    assert_eq!(budget(&ledger, SHOP, 2, now), use_of(1, 2, 2));
    assert_eq!(
        ledger.reserve(&second, now, now).map(|_| ()),
        Err(Skip::Claimed)
    );
    let deletions = ledger.sweep(RetentionDays::new(1).expect("days"), at(T0 + 60 + DAY));
    assert_eq!(deletions.len(), 1, "only the created record has its UID");

    // AlreadyExists: claimed, not counted.
    let third = consistent(&world.incident, 3, now);
    let slot = ledger.reserve(&third, now, now).expect("a slot");
    let decision = world.with_budget(slot.budget()).decide();
    slot.record(&decision)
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
    let decision = world.with_budget(slot.budget()).decide();
    drop(slot.record(&decision).expect("a body"));
    assert_eq!(ledger.count(), 3);
    assert_eq!(budget(&ledger, SHOP, 4, now), use_of(1, 3, 3));
}

/// The reading taken for an unknown create: it counts at `now` as its decision would, so an
/// unknown `needs-human` never extends a limit.
#[test]
fn an_unknown_create_of_a_needs_human_does_not_spend() {
    let world = World::new(Detection::D001);
    let now = at(T0);
    let mut ledger = ledger_of(&[], now);
    let context = consistent(&world.incident, 1, now);
    let slot = ledger.reserve(&context, now, now).expect("a slot");
    let held = decision(
        Detection::D001,
        Outcome::NeedsHuman(NeedsHumanReason::Cooldown),
    );
    slot.record(&held)
        .expect("a body")
        .commit(CreateResult::Unknown);
    assert_eq!(ledger.count(), 1);
    assert_eq!(budget(&ledger, SHOP, 1, now), NONE);
}

#[test]
fn a_refused_mapping_writes_and_claims_nothing() {
    let world = World::new(Detection::D001);
    let now = at(T0);
    let mut ledger = ledger_of(&[], now);
    let context = consistent(&world.incident, 1, now);
    let slot = ledger.reserve(&context, now, now).expect("a slot");
    let none = decision(Detection::D009, Outcome::None(NoneReason::NotReproduced));
    // A decision for another detection than the world's still maps; one past a rule does not.
    let mut acting = world.decide();
    acting.detection = Detection::D006;
    assert_eq!(
        slot.record(&acting).map(|_| ()),
        Err(Refused::Rule(Rule::RolloutUndoDetections))
    );
    assert_eq!(ledger.count(), 0);
    assert!(!ledger.is_claimed(&ns(SHOP), context.record_name()));
    let slot = ledger.reserve(&context, now, now).expect("a slot");
    slot.record(&none)
        .expect("a body")
        .commit(CreateResult::Unknown);
    assert_eq!(ledger.count(), 1);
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
        let decision = world.with_budget(slot.budget()).decide();
        slot.record(&decision)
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
}
