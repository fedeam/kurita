//! Randomized checks with a seeded SplitMix64, in tree: the same inputs on every run.

use super::mapping::assert_only_allowed_keys;
use super::schema::{fits, schema};
use super::*;
use crate::decision::{
    ManagedBy, NeedsHumanReason, Outcome, PER_CLUSTER_PER_HOUR, PER_FINGERPRINT_PER_6H,
    PER_NAMESPACE_PER_HOUR,
};

/// SplitMix64 (Steele, Lea and Flood, 2014).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `bound`.
    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len() as u64) as usize].clone()
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            items.swap(i, j);
        }
    }
}

#[test]
fn the_generator_is_splitmix64() {
    // The first outputs for seed 0, as published with the algorithm.
    let mut rng = Rng(0);
    assert_eq!(rng.next(), 0xe220_a839_7b1d_cdaf);
    assert_eq!(rng.next(), 0x6e78_9e6a_a1b9_65f4);
}

const STATUSES: [ConditionStatus; 4] = [
    ConditionStatus::True,
    ConditionStatus::False,
    ConditionStatus::Unknown,
    ConditionStatus::Absent,
];

/// A world of a random detection, changed at random from the one where its first candidate
/// holds.
fn random_world(rng: &mut Rng) -> World {
    let mut world = World::new(rng.pick(&Detection::ALL));
    let live = &mut world.live;
    if rng.chance(4) {
        live.pod = match rng.below(3) {
            0 => Read::Gone,
            1 => Read::Failed,
            _ => Read::Found(pod_showing(rng.pick(&Detection::ALL))),
        };
    }
    if rng.chance(4) {
        let never = |pod: &mut LivePod| {
            for c in &mut pod.containers {
                c.state = ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
                c.image_pull_policy = PullPolicy::Never;
            }
        };
        if let Read::Found(pod) = &mut live.pod {
            never(pod);
        }
        if let Listed::Items(pods) = &mut live.pods {
            pods.iter_mut().for_each(never);
        }
    }
    if rng.chance(6) {
        live.pods = Listed::Failed;
    }
    if rng.chance(5)
        && let Read::Found(deployment) = &mut live.deployment
    {
        match rng.below(6) {
            0 => deployment.uid = ELSEWHERE,
            1 => deployment.paused = true,
            2 => deployment.controlled = true,
            3 => deployment.generation = 6,
            4 => deployment.revision = Some(revision(4)),
            _ => deployment.observed_generation = None,
        }
    }
    if rng.chance(8) {
        live.deployment = rng.pick(&[Read::Gone, Read::Failed]);
    }
    if rng.chance(8) {
        live.replica_sets = Listed::Failed;
    }
    if rng.chance(5) {
        for diff in &mut live.template_diffs {
            let bits = rng.next();
            diff.differs = Differs {
                image: bits & 1 != 0,
                env: bits & 2 != 0,
                resources: bits & 4 != 0,
                probes: bits & 8 != 0,
                command: bits & 16 != 0,
                volumes: bits & 32 != 0,
                other: bits & 64 != 0,
            };
            diff.same_containers = rng.below(4) != 0;
            diff.same_repositories = rng.below(4) != 0;
        }
    }
    if rng.chance(6)
        && let Read::Found(job) = &mut live.job
    {
        job.failed = rng.chance(2);
    }
    if rng.chance(6)
        && let Read::Found(claim) = &mut live.claim
    {
        claim.phase = rng.pick(&[ClaimPhase::Pending, ClaimPhase::Bound, ClaimPhase::Other]);
    }
    if rng.chance(6)
        && let Read::Found(autoscaler) = &mut live.autoscaler
    {
        autoscaler.scaling_active.0 = rng.pick(&STATUSES);
        autoscaler.able_to_scale.0 = rng.pick(&STATUSES);
    }
    if rng.chance(10) {
        world.incident.object.uid = None;
    }
    if rng.chance(10) {
        world.incident.sample = None;
    }
    world.guards.budget = BudgetUse {
        fingerprint_last_6h: rng.below(3) as u32,
        namespace_last_hour: rng.below(13) as u32,
        cluster_last_hour: rng.below(63) as u32,
    };
    world.guards.managed_by = rng.pick(&[
        None,
        Some(ManagedBy::Argocd),
        Some(ManagedBy::Flux),
        Some(ManagedBy::Unknown),
    ]);
    world
}

/// Every decision on a consistent context maps to a body with only the allowed keys, that fits
/// the schema and passes the mirror: none is refused, so no named refusal is reachable either.
#[test]
fn every_decision_with_a_consistent_context_maps() {
    let schema = schema();
    let mut rng = Rng(0x6b75_7269_7461_0001);
    let mut actions = std::collections::BTreeSet::new();
    for _ in 0..20_000 {
        let world = random_world(&mut rng);
        let decision = world.decide();
        let proposed_at = at(rng.below(MAX_UNIX_FOR_TESTS));
        let context = consistent(&world.incident, rng.next(), proposed_at);
        let body = record(&decision, &context)
            .unwrap_or_else(|refused| panic!("{refused:?}: {decision:?}"));
        assert_only_allowed_keys(&body);
        assert_eq!(check(&body["spec"]), Ok(()));
        assert_eq!(
            fits(&body["spec"], &schema["properties"]["spec"], "spec"),
            Ok(())
        );
        assert_eq!(body["metadata"]["name"], context.record_name().as_str());
        actions.insert(Action::of(decision.outcome()).id());
    }
    // The walk reached every id `decide` returns; no row returns `delete-evicted-pods`.
    assert_eq!(
        actions.into_iter().collect::<Vec<_>>(),
        [
            "inspect",
            "needs-human",
            "none",
            "raise-memory-limit",
            "rollout-undo",
            "set-image-pull-policy"
        ]
    );
}

/// One past the largest time a record carries, 9999-12-31T23:59:59Z.
const MAX_UNIX_FOR_TESTS: u64 = 253_402_300_800;

#[test]
fn time_and_names_round_trip() {
    let mut rng = Rng(0x6b75_7269_7461_0002);
    for _ in 0..20_000 {
        let seconds = rng.below(MAX_UNIX_FOR_TESTS);
        let time = at(seconds);
        assert_eq!(Time::parse(&time.to_string()), Some(time), "{seconds}");
        let fingerprint = rng.next();
        let digits = 1 + rng.below(10) as usize;
        let first_seen = rng.next().to_string();
        let first_seen = &first_seen[first_seen.len().saturating_sub(digits)..];
        let text = format!("kausa.{fingerprint:016x}.{first_seen}");
        let incident = IncidentName::parse(&text).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(incident.as_str(), text);
        assert_eq!(incident.fingerprint(), Fingerprint::from_u64(fingerprint));
        assert_eq!(
            incident.record_name().as_str(),
            format!("kurita.{fingerprint:016x}.{first_seen}")
        );
        assert_eq!(
            Fingerprint::parse(&format!("{fingerprint:016x}")),
            Some(incident.fingerprint())
        );
    }
}

const NAMESPACES: [&str; 3] = ["shop", "pay", "auth"];
const ACTIONS: [&str; 8] = [
    "none",
    "needs-human",
    "inspect",
    "rollout-undo",
    "delete-evicted-pods",
    "raise-memory-limit",
    "set-image-pull-policy",
    "unknown-action",
];

/// A listed record with a unique name and UID, of a random namespace, fingerprint and action,
/// created between 8 hours before `now` and 1 hour after.
fn listed(rng: &mut Rng, index: u64, now: Time) -> Value {
    let namespace = rng.pick(&NAMESPACES);
    let created = at(now.unix() + rng.below(9 * HOUR) - 8 * HOUR);
    let mut record = item(namespace, rng.below(5), rng.pick(&ACTIONS), created);
    record["metadata"]["name"] = json!(format!("r{index}"));
    let mut uid = [0u8; 16];
    uid[..8].copy_from_slice(&index.to_be_bytes());
    record["metadata"]["uid"] = json!(Uid::from_bytes(uid).to_string());
    record
}

fn counts(ledger: &Ledger, now: Time) -> Vec<BudgetUse> {
    let mut all = Vec::new();
    for namespace in NAMESPACES {
        for fingerprint in 0..5 {
            all.push(ledger.budget_for(&ns(namespace), Fingerprint::from_u64(fingerprint), now));
        }
    }
    all
}

#[test]
fn counts_do_not_depend_on_the_lists_order() {
    let mut rng = Rng(0x6b75_7269_7461_0003);
    let days = RetentionDays::new(1).expect("days");
    for _ in 0..200 {
        let now = at(T0 + rng.below(DAY));
        let mut items: Vec<Value> = (0..rng.below(300))
            .map(|i| listed(&mut rng, i, now))
            .collect();
        let ledger = ledger_of(&items, now);
        let later = at(now.unix() + rng.below(2 * DAY));
        let before = (
            counts(&ledger, now),
            counts(&ledger, later),
            ledger.sweep(days, later),
        );
        rng.shuffle(&mut items);
        let shuffled = ledger_of(&items, now);
        let after = (
            counts(&shuffled, now),
            counts(&shuffled, later),
            shuffled.sweep(days, later),
        );
        assert_eq!(before, after);
    }
}

#[test]
fn a_record_that_counts_nowhere_changes_no_count_and_counts_only_grow() {
    let mut rng = Rng(0x6b75_7269_7461_0004);
    for _ in 0..300 {
        let now = at(T0 + rng.below(DAY));
        let size = rng.below(200);
        let mut items: Vec<Value> = (0..size).map(|i| listed(&mut rng, i, now)).collect();
        let before = counts(&ledger_of(&items, now), now);
        let extra = listed(&mut rng, size, now);
        let spends = !matches!(
            extra["spec"]["action"].as_str(),
            Some("none" | "needs-human")
        );
        items.push(extra);
        let after = counts(&ledger_of(&items, now), now);
        for (b, a) in before.iter().zip(&after) {
            if spends {
                assert!(a.fingerprint_last_6h >= b.fingerprint_last_6h);
                assert!(a.namespace_last_hour >= b.namespace_last_hour);
                assert!(a.cluster_last_hour >= b.cluster_last_hour);
            } else {
                assert_eq!(a, b);
            }
        }
    }
}

/// Under serial commits, kurita's own records never pass a limit: per namespace 10 in any hour,
/// per namespace and fingerprint 1 in any 6 hours, 60 in the cluster in any hour. Some answers are
/// dated up to 8 hours before `now` or 2 minutes after it: the limits still hold at `now`.
#[test]
fn serial_commits_never_pass_a_limit() {
    let namespaces = ["a", "b", "c"];
    let mut rng = Rng(0x6b75_7269_7461_0005);
    let days = RetentionDays::new(1).expect("days");
    for _ in 0..4 {
        let mut now = T0;
        let mut ledger = ledger_of(&[], at(now));
        // (namespace, fingerprint, time) of each record that counts.
        let mut spent: Vec<(&str, u64, u64)> = Vec::new();
        let mut over_budget = 0;
        for _ in 0..3_000 {
            // Bursts of Incidents, and quiet spells.
            now += if rng.below(10) < 7 {
                rng.below(20)
            } else {
                rng.below(600)
            };
            // The sweep deletes only records older than 6 hours, so no window changes.
            for deletion in ledger.sweep(days, at(now)) {
                ledger.deleted(&deletion);
            }
            let namespace = rng.pick(&namespaces);
            let fingerprint = rng.below(48);
            let mut world = if rng.chance(2) {
                World::new(rng.pick(&Detection::ALL))
            } else {
                random_world(&mut rng)
            };
            world.incident.namespace = ns(namespace);
            let created = now - rng.below(SIX_HOURS + HOUR);
            let incident = IncidentName::parse(&format!("kausa.{fingerprint:016x}.{created}"))
                .expect("a name");
            let context = RecordContext::new(
                incident,
                INCIDENT,
                Fingerprint::from_u64(fingerprint),
                ns(namespace),
                consistent_target(&world.incident),
                at(now),
            )
            .expect("a context");
            let Ok(slot) = ledger.reserve(&context, at(created), at(now)) else {
                continue;
            };
            let create = slot
                .decide(&world.incident, &world.live, world.guards.managed_by)
                .expect("a body");
            let spends = create.decision().outcome().spends_budget();
            over_budget += u32::from(matches!(
                create.decision().outcome(),
                Outcome::NeedsHuman(NeedsHumanReason::Budget)
            ));
            let counted = match rng.below(20) {
                0 => {
                    create.commit(CreateResult::Unknown);
                    true
                }
                1 => {
                    create.commit(CreateResult::AlreadyExists);
                    false
                }
                _ => {
                    let mut object = create.body().clone();
                    // What the API server returns: its time, a UID and a resourceVersion.
                    let mut uid = [0u8; 16];
                    uid[..8].copy_from_slice(&now.to_be_bytes());
                    uid[8..].copy_from_slice(&rng.next().to_be_bytes());
                    let answered = match rng.below(10) {
                        0 => now - rng.below(8 * HOUR),
                        1 => now + rng.below(120),
                        _ => now,
                    };
                    object["metadata"]["creationTimestamp"] = json!(at(answered).to_string());
                    object["metadata"]["uid"] = json!(Uid::from_bytes(uid).to_string());
                    object["metadata"]["resourceVersion"] = json!(now.to_string());
                    create.commit(CreateResult::Created(&object));
                    true
                }
            };
            if counted && spends {
                spent.push((namespace, fingerprint, now));
            }
        }
        // The walk reaches the limits: the core refused some Incidents for the budget.
        assert!(spent.len() > 300, "{}", spent.len());
        assert!(over_budget > 0);
        for &(namespace, fingerprint, time) in &spent {
            let window = |start: u64, same: &dyn Fn(&(&str, u64, u64)) -> bool| {
                spent
                    .iter()
                    .filter(|r| r.2 + start > time && r.2 <= time && same(r))
                    .count() as u32
            };
            assert!(window(HOUR, &|r| r.0 == namespace) <= PER_NAMESPACE_PER_HOUR);
            assert!(window(HOUR, &|_| true) <= PER_CLUSTER_PER_HOUR);
            assert!(
                window(SIX_HOURS, &|r| r.0 == namespace && r.1 == fingerprint)
                    <= PER_FINGERPRINT_PER_6H
            );
        }
    }
}

#[test]
fn outcomes_that_spend_are_the_actions_that_spend() {
    let mut rng = Rng(0x6b75_7269_7461_0006);
    for _ in 0..2_000 {
        let outcome: Outcome = random_world(&mut rng).decide().outcome().clone();
        assert_eq!(
            outcome.spends_budget(),
            Action::of(&outcome).spends_budget()
        );
    }
}
