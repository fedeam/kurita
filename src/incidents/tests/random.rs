//! Randomized tests with an in-tree SplitMix64: good Incidents of every detection, mutations of
//! them, arbitrary JSON, and the order of the keys.

use serde_json::{Map, Value, json};

use super::{NS, T0, has_pod, name_of, parse};
use crate::decision::{Detection, Uid};
use crate::incidents::{FACT_REASONS, Ignored, MAX_NAME_SECONDS, Parsed};
use crate::remediation::Time;

/// SplitMix64: a fixed seed gives the same run.
pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value in `0..n`, `n` above 0.
    pub(super) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// A value in `low..=high`.
    fn between(&mut self, low: u64, high: u64) -> u64 {
        match (high - low).checked_add(1) {
            Some(span) => low + self.below(span),
            None => self.next(),
        }
    }

    fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }

    fn uid(&mut self) -> String {
        let mut bytes = [0u8; 16];
        for byte in &mut bytes {
            *byte = self.next() as u8;
        }
        Uid::from_bytes(bytes).to_string()
    }

    /// An RFC 1123 label, 1 to 20 characters.
    fn label(&mut self) -> String {
        const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
        let length = self.between(1, 20) as usize;
        let mut label: String = (0..length).map(|_| char::from(*self.pick(CHARS))).collect();
        if length > 2 && self.coin() {
            label.replace_range(1..2, "-");
        }
        label
    }

    /// An RFC 1123 subdomain of one to three labels.
    fn subdomain(&mut self) -> String {
        let labels = self.between(1, 3);
        (0..labels)
            .map(|_| self.label())
            .collect::<Vec<_>>()
            .join(".")
    }
}

/// A good Incident, with the names of the objects it names.
pub(super) struct Generated {
    pub(super) value: Value,
    object: String,
    pod: Option<String>,
    regarding: Option<String>,
}

const POD_OWNERS: &[(&str, &str)] = &[
    ("apps/v1", "Deployment"),
    ("apps/v1", "ReplicaSet"),
    ("apps/v1", "StatefulSet"),
    ("apps/v1", "DaemonSet"),
    ("batch/v1", "Job"),
    ("batch/v1", "CronJob"),
    ("v1", "Pod"),
    ("example.com/v1", "Widget"),
];

const CONTROLLERS: &[&str] = &["ReplicaSet", "Job", "StatefulSet", "DaemonSet", "Other"];

/// A good Incident of `detection`, created at `created`, with every optional field drawn.
pub(super) fn generate(rng: &mut Rng, detection: Detection, created: u64) -> Generated {
    use Detection as D;
    let first_seen = rng.between(0, MAX_NAME_SECONDS);
    let fingerprint = rng.next();
    let object_name = rng.subdomain();
    let mut object_uid = rng.coin().then(|| rng.uid());
    let mut owner_failed = rng.coin();
    let mut revision_failed = false;
    let mut pods_seen = 0;
    let mut sample = None;
    let mut pod = None;
    let mut regarding = None;
    let mut regarding_name = None;
    let mut deployment = None;
    let (api_version, kind) = match detection {
        D::D008 => {
            let pair = *rng.pick(&[("batch/v1", "Job"), ("batch/v1", "CronJob")]);
            owner_failed &= pair.1 == "Job";
            if owner_failed {
                regarding_name = Some(object_name.clone());
                regarding = Some(("Job", object_uid.clone()));
            } else if rng.coin() {
                regarding_name = Some(rng.subdomain());
                regarding = Some(("Job", rng.coin().then(|| rng.uid())));
            }
            pair
        }
        D::D011 => {
            let pair = *rng.pick(&[("apps/v1", "Deployment"), ("apps/v1", "ReplicaSet")]);
            owner_failed &= pair.1 == "ReplicaSet";
            if owner_failed {
                regarding_name = Some(object_name.clone());
                regarding = Some(("ReplicaSet", object_uid.clone()));
            } else {
                regarding_name = Some(rng.subdomain());
                regarding = Some(("ReplicaSet", rng.coin().then(|| rng.uid())));
            }
            pair
        }
        D::D012 | D::D013 => {
            owner_failed = false;
            let pair = if detection == D::D012 {
                ("v1", "PersistentVolumeClaim")
            } else {
                ("autoscaling/v2", "HorizontalPodAutoscaler")
            };
            if rng.coin() {
                regarding_name = Some(object_name.clone());
                regarding = Some((pair.1, object_uid.clone()));
            }
            pair
        }
        D::D014 => {
            owner_failed = false;
            object_uid = Some(rng.uid());
            deployment = Some(json!({
                "generation": rng.between(1, i64::MAX as u64),
                "revision": rng.between(1, 1 << 53),
            }));
            ("apps/v1", "Deployment")
        }
        _ => {
            pods_seen = rng.between(1, 100);
            let name = rng.subdomain();
            let mut block = json!({"pod": {"name": name, "uid": rng.uid()}});
            if rng.coin() {
                let kind = *rng.pick(CONTROLLERS);
                let mut controller = json!({"kind": kind, "uid": rng.uid()});
                if kind == "ReplicaSet" {
                    if rng.coin() {
                        controller["revision"] = json!(rng.between(1, 1 << 53));
                    } else {
                        revision_failed = true;
                    }
                }
                block["controller"] = controller;
            }
            pod = Some(name);
            sample = Some(block);
            *rng.pick(POD_OWNERS)
        }
    };
    let mut object = json!({"apiVersion": api_version, "kind": kind, "name": object_name});
    if let Some(uid) = &object_uid {
        object["uid"] = json!(uid);
    }
    let mut facts = json!({
        "podsSeen": pods_seen,
        "podsSeenIsMinimum": pods_seen == 100,
        "podsNow": rng.between(0, 1_000_000),
    });
    if rng.coin() {
        facts["reason"] = json!(rng.pick(&FACT_REASONS));
    }
    if rng.coin() {
        facts["exitCode"] = json!(rng.next() as i32);
    }
    if rng.coin() {
        facts["container"] = json!(rng.label());
    }
    let mut spec = json!({
        "detection": format!("{detection:?}"),
        "fingerprint": format!("{fingerprint:016x}"),
        "firstSeen": Time::from_unix(first_seen).unwrap().to_string(),
        "settledAt": Time::from_unix(rng.between(0, 253_402_300_799)).unwrap().to_string(),
        "object": object,
        "facts": facts,
    });
    if let Some(sample) = sample {
        spec["sample"] = sample;
    }
    if let Some(deployment) = deployment {
        spec["deployment"] = deployment;
    }
    if let (Some((kind, uid)), Some(name)) = (&regarding, &regarding_name) {
        let mut block = json!({"kind": kind, "name": name});
        if let Some(uid) = uid {
            block["uid"] = json!(uid);
        }
        spec["regarding"] = block;
    }
    let mut missing = Vec::new();
    if owner_failed {
        missing.push("owner-lookup-failed");
    }
    if revision_failed {
        missing.push("revision-lookup-failed");
    }
    if rng.coin() {
        missing.reverse();
    }
    spec["missing"] = json!(missing);
    let value = json!({
        "apiVersion": "kausa.fedeam.com/v1alpha1",
        "kind": "Incident",
        "metadata": {
            "name": name_of(fingerprint, first_seen),
            "namespace": NS,
            "uid": rng.uid(),
            "creationTimestamp": Time::from_unix(created).unwrap().to_string(),
        },
        "spec": spec,
    });
    Generated {
        value,
        object: object_name,
        pod,
        regarding: regarding_name,
    }
}

/// A good Incident of `detection`, created at `created`.
pub(super) fn random_incident(rng: &mut Rng, detection: Detection, created: u64) -> Value {
    generate(rng, detection, created).value
}

#[test]
fn good_incidents_of_every_detection_parse_and_name_their_objects() {
    let mut rng = Rng(0);
    for round in 0..3_000 {
        let detection = Detection::ALL[round % 14];
        let generated = generate(&mut rng, detection, T0);
        let parsed = match parse(&generated.value) {
            Ok(parsed) => parsed,
            Err(ignored) => panic!("{ignored:?}: {}", generated.value),
        };
        assert_eq!(parsed.incident.detection, detection);
        assert_eq!(parsed.names.object.as_str(), generated.object);
        assert_eq!(
            parsed
                .names
                .sample_pod
                .as_ref()
                .map(|n| n.as_str().to_owned()),
            generated.pod
        );
        assert_eq!(
            parsed
                .names
                .regarding
                .as_ref()
                .map(|n| n.as_str().to_owned()),
            generated.regarding
        );
        assert_eq!(parsed.incident.sample.is_some(), has_pod(detection));
        assert_eq!(
            parsed.incident.object.kind,
            parsed.identity.target().object_kind()
        );
        assert_eq!(
            parsed.identity.name().as_str(),
            generated.value["metadata"]["name"].as_str().unwrap()
        );
        assert_eq!(parsed.skipped, 0);
        assert!(parsed.identity.context(super::time(T0)).is_ok());
    }
}

/// JSON pointers to every value under `value`, the root left out.
fn pointers(value: &Value, at: &str, out: &mut Vec<String>) {
    let children: Vec<(String, &Value)> = match value {
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| (k.replace('~', "~0").replace('/', "~1"), v))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => Vec::new(),
    };
    for (key, child) in children {
        let pointer = format!("{at}/{key}");
        out.push(pointer.clone());
        pointers(child, &pointer, out);
    }
}

/// Arbitrary JSON, at most `depth` levels deep.
fn arbitrary(rng: &mut Rng, depth: u32) -> Value {
    let scalars = 7;
    let choice = rng.below(if depth == 0 { scalars } else { scalars + 2 });
    match choice {
        0 => Value::Null,
        1 => json!(rng.coin()),
        2 => json!(rng.next()),
        3 => json!(rng.next() as i64),
        4 => json!((rng.next() as f64) / 7.0),
        5 => json!(rng.label()),
        6 => {
            let texts = [
                "D001",
                "D014",
                "ReplicaSet",
                "Job",
                "owner-lookup-failed",
                "apps/v1",
                "",
                "2026-11-24T00:00:00Z",
                "kausa.0123456789abcdef.1",
                "\u{0}",
                "é",
            ];
            json!(rng.pick(&texts))
        }
        7 => Value::Array(
            (0..rng.below(4))
                .map(|_| arbitrary(rng, depth - 1))
                .collect(),
        ),
        _ => {
            let keys = [
                "apiVersion",
                "kind",
                "metadata",
                "spec",
                "name",
                "uid",
                "detection",
                "facts",
                "sample",
                "pod",
                "controller",
                "missing",
                "x",
            ];
            let mut map = Map::new();
            for _ in 0..rng.below(5) {
                map.insert((*rng.pick(&keys)).to_owned(), arbitrary(rng, depth - 1));
            }
            Value::Object(map)
        }
    }
}

/// What must hold of any parse of `value`, good or not.
fn consistent(value: &Value, result: &Result<Parsed, Ignored>) {
    assert_eq!(&parse(value), result, "the parse is deterministic");
    match result {
        Ok(parsed) => {
            let metadata = &value["metadata"];
            assert_eq!(parsed.incident.namespace.as_str(), metadata["namespace"]);
            assert_eq!(parsed.identity.name().as_str(), metadata["name"]);
            assert_eq!(
                parsed.names.sample_pod.is_some(),
                parsed.incident.sample.is_some()
            );
            assert_eq!(
                parsed.names.regarding.is_some(),
                parsed.incident.regarding.is_some()
            );
            assert_eq!(
                parsed.incident.object.kind,
                parsed.identity.target().object_kind()
            );
            assert!(parsed.identity.context(super::time(T0)).is_ok());
            assert!(parsed.identity.first_seen().unix() <= MAX_NAME_SECONDS);
        }
        Err(Ignored {
            at: Some((namespace, name)),
            ..
        }) => {
            assert_eq!(namespace.as_str(), value["metadata"]["namespace"]);
            assert_eq!(name.as_str(), value["metadata"]["name"]);
        }
        Err(_) => {}
    }
}

#[test]
fn mutations_parse_consistently_or_are_ignored() {
    let mut rng = Rng(1);
    for round in 0..4_000 {
        let detection = Detection::ALL[round % 14];
        let mut value = random_incident(&mut rng, detection, T0);
        for _ in 0..rng.between(1, 3) {
            let mut all = Vec::new();
            pointers(&value, "", &mut all);
            let pointer = rng.pick(&all).clone();
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            let key = key.replace("~1", "/").replace("~0", "~");
            let replacement = match rng.below(3) {
                0 => None,
                1 => Some(arbitrary(&mut rng, 2)),
                _ => {
                    let other = rng.pick(&all).clone();
                    value.pointer(&other).cloned()
                }
            };
            match value.pointer_mut(parent) {
                Some(Value::Object(map)) => match replacement {
                    Some(new) => {
                        map.insert(key, new);
                    }
                    None => {
                        map.remove(&key);
                    }
                },
                Some(Value::Array(items)) => {
                    let index: usize = key.parse().unwrap();
                    match replacement {
                        Some(new) => items[index] = new,
                        None => {
                            items.remove(index);
                        }
                    }
                }
                _ => unreachable!("a pointer's parent holds it"),
            }
        }
        let result = parse(&value);
        consistent(&value, &result);
    }
}

#[test]
fn unknown_fields_added_anywhere_in_spec_are_counted() {
    let mut rng = Rng(2);
    for round in 0..2_000 {
        let detection = Detection::ALL[round % 14];
        let mut value = random_incident(&mut rng, detection, T0);
        let base = parse(&value).unwrap();
        let mut objects = vec!["/spec".to_owned()];
        let mut all = Vec::new();
        pointers(&value["spec"], "/spec", &mut all);
        objects.extend(
            all.into_iter()
                .filter(|p| value.pointer(p).is_some_and(Value::is_object)),
        );
        let added = rng.between(1, 6);
        for n in 0..added {
            let at = rng.pick(&objects).clone();
            let new = arbitrary(&mut rng, 2);
            let map = value
                .pointer_mut(&at)
                .and_then(Value::as_object_mut)
                .unwrap();
            map.insert(format!("future{n}"), new);
        }
        let parsed = parse(&value).unwrap();
        assert_eq!(parsed.skipped as u64, added);
        assert_eq!(parsed.incident, base.incident);
        assert_eq!(parsed.names, base.names);
        assert_eq!(parsed.identity, base.identity);
    }
}

#[test]
fn arbitrary_json_never_panics() {
    let mut rng = Rng(3);
    for _ in 0..20_000 {
        let value = arbitrary(&mut rng, 4);
        let result = parse(&value);
        consistent(&value, &result);
        // The same arbitrary value as the `spec` of an Incident with good metadata.
        let mut incident = super::good(Detection::D001);
        incident["spec"] = value;
        let result = parse(&incident);
        consistent(&incident, &result);
    }
}

/// `value` as JSON text with each object's keys in reverse order.
fn reversed(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let fields: Vec<String> = map
                .iter()
                .rev()
                .map(|(k, v)| format!("{}:{}", Value::String(k.clone()), reversed(v)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(reversed).collect();
            format!("[{}]", items.join(","))
        }
        other => other.to_string(),
    }
}

/// With `serde_json`'s default map, which sorts its keys, the two values below are equal and this
/// cannot fail. It checks something from the day a dependency turns on `preserve_order`, which
/// makes the map keep the order of the text.
#[test]
fn the_result_does_not_depend_on_the_order_of_the_keys() {
    let mut rng = Rng(4);
    for round in 0..1_000 {
        let detection = Detection::ALL[round % 14];
        let value = random_incident(&mut rng, detection, T0);
        let text = reversed(&value);
        let other: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parse(&other), parse(&value));
        // And for an ignored one.
        let mut broken = value.clone();
        broken["spec"]["detection"] = json!("D099");
        let other: Value = serde_json::from_str(&reversed(&broken)).unwrap();
        assert_eq!(parse(&other), parse(&broken));
    }
}
