//! The schema, read from the file the chart carries. What the API server does with it, the CEL
//! rules' evaluation included, is not checked here: it waits for a cluster (kind).

use super::*;
use crate::decision::{InspectWhat, ManagedBy, PreconditionId, TargetKind};

pub(super) fn schema() -> Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/charts/kurita/files/remediation-schema.json"
    )))
    .expect("the schema is JSON")
}

fn at_path<'s>(schema: &'s Value, path: &[&str]) -> &'s Value {
    path.iter().fold(schema, |node, key| {
        if *key == "[]" {
            &node["items"]
        } else {
            &node["properties"][*key]
        }
    })
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("an array")
        .iter()
        .map(|v| v.as_str().expect("a string"))
        .collect()
}

fn enum_at<'s>(schema: &'s Value, path: &[&str]) -> Vec<&'s str> {
    strings(&at_path(schema, path)["enum"])
}

/// Every node, with its path.
fn walk<'s>(node: &'s Value, path: String, out: &mut Vec<(String, &'s Value)>) {
    out.push((path.clone(), node));
    if let Some(properties) = node.get("properties").and_then(Value::as_object) {
        for (key, child) in properties {
            walk(child, format!("{path}.{key}"), out);
        }
    }
    if let Some(items) = node.get("items") {
        walk(items, format!("{path}[]"), out);
    }
}

fn nodes(schema: &Value) -> Vec<(String, &Value)> {
    let mut out = Vec::new();
    walk(schema, String::from("$"), &mut out);
    out
}

#[test]
fn every_string_is_bounded_and_every_array_capped() {
    let schema = schema();
    let nodes = nodes(&schema);
    assert!(nodes.len() > 40, "the walk reached {} nodes", nodes.len());
    for (path, node) in &nodes {
        let kind = node["type"]
            .as_str()
            .unwrap_or_else(|| panic!("{path} has no type"));
        match kind {
            "string" => {
                let max = node["maxLength"].as_u64();
                assert!(max.is_some(), "{path} has no maxLength");
                assert!(
                    node.get("enum").is_some() || node.get("pattern").is_some(),
                    "{path} is free text"
                );
                if let Some(values) = node.get("enum") {
                    let longest = strings(values).iter().map(|v| v.len()).max();
                    assert_eq!(longest.map(|l| l as u64), max, "{path}");
                }
            }
            "array" => assert!(
                node["maxItems"].as_u64().is_some(),
                "{path} has no maxItems"
            ),
            "integer" => {
                assert!(node["minimum"].as_u64().is_some(), "{path} has no minimum");
                assert_eq!(
                    node["maximum"].as_u64(),
                    Some(crate::decision::MAX_RECORD_INTEGER),
                    "{path}"
                );
                assert_eq!(node["format"], "int64", "{path}");
            }
            "object" => {
                let named = node["required"].as_array().map_or(0, Vec::len);
                assert!(path == "$.status" || named > 0, "{path} requires nothing");
                assert!(
                    node.get("x-kubernetes-preserve-unknown-fields").is_none(),
                    "{path} keeps unknown fields"
                );
                assert!(
                    node.get("additionalProperties").is_none(),
                    "{path} is a map"
                );
            }
            "boolean" => {}
            other => panic!("{path} has type {other}"),
        }
    }
}

#[test]
fn the_bounds_are_the_ones_0008_and_0028_state() {
    let schema = schema();
    for (path, max) in [
        (&["spec", "incident", "name"][..], 33),
        (&["spec", "incident", "uid"], 36),
        (&["spec", "incident", "fingerprint"], 16),
        (&["spec", "target", "apiVersion"], MAX_API_VERSION as u64),
        (&["spec", "target", "kind"], MAX_KIND as u64),
        (&["spec", "target", "name"], 253),
        (&["spec", "target", "uid"], 36),
        (&["spec", "proposedAt"], 20),
        (&["spec", "inspect", "object", "name"], 253),
        (&["spec", "raiseMemoryLimit", "container"], 63),
        (&["spec", "setImagePullPolicy", "container"], 63),
        (&["spec", "deleteEvictedPods", "pods", "[]", "name"], 253),
    ] {
        assert_eq!(at_path(&schema, path)["maxLength"], max, "{path:?}");
    }
    for (path, max) in [
        (&["spec", "rolloutUndo", "differs"][..], 7),
        (
            &["spec", "deleteEvictedPods", "pods"],
            crate::decision::MAX_EVICTED_PODS as u64,
        ),
        (&["spec", "preconditions"], 12),
    ] {
        assert_eq!(at_path(&schema, path)["maxItems"], max, "{path:?}");
    }
    let target = at_path(&schema, &["spec", "target"]);
    assert_eq!(
        target["properties"]["kind"]["pattern"],
        "^[A-Z][A-Za-z0-9]*$"
    );
    assert_eq!(strings(&target["required"]), ["apiVersion", "kind", "name"]);
    let revision = |key: &str| at_path(&schema, &["spec", "rolloutUndo", key])["minimum"].clone();
    assert_eq!(revision("fromRevision"), 2);
    assert_eq!(revision("toRevision"), 1);
    let preconditions = at_path(&schema, &["spec", "preconditions"]);
    assert_eq!(preconditions["x-kubernetes-list-type"], "map");
    assert_eq!(
        strings(&preconditions["x-kubernetes-list-map-keys"]),
        ["id"]
    );
    let differs = at_path(&schema, &["spec", "rolloutUndo", "differs"]);
    assert_eq!(differs["x-kubernetes-list-type"], "set");
}

#[test]
fn spec_is_required_and_immutable_and_status_is_empty() {
    let schema = schema();
    assert_eq!(schema["type"], "object");
    assert_eq!(strings(&schema["required"]), ["spec"]);
    let keys: Vec<&String> = schema["properties"]
        .as_object()
        .expect("properties")
        .keys()
        .collect();
    assert_eq!(keys, ["spec", "status"]);
    let status = &schema["properties"]["status"];
    let status_keys: Vec<&String> = status.as_object().expect("an object").keys().collect();
    assert_eq!(status_keys, ["description", "type"]);
    assert_eq!(status["type"], "object");
    let spec = &schema["properties"]["spec"];
    assert_eq!(
        strings(&spec["required"]),
        [
            "incident",
            "target",
            "action",
            "mode",
            "proposedAt",
            "preconditions",
            "decider"
        ]
    );
    assert_eq!(
        spec["x-kubernetes-validations"][0]["rule"],
        "self == oldSelf"
    );
}

#[test]
fn the_enums_are_the_cores_vocabularies() {
    let schema = schema();
    let ids = |list: &[&'static str]| list.to_vec();
    assert_eq!(
        enum_at(&schema, &["spec", "action"]),
        ids(&Action::ALL.map(Action::id))
    );
    assert_eq!(
        enum_at(&schema, &["spec", "reason"]),
        ids(&Reason::ALL.map(Reason::id))
    );
    assert_eq!(
        enum_at(&schema, &["spec", "incident", "detection"]),
        ids(&Detection::ALL.map(record::detection_id))
    );
    assert_eq!(
        enum_at(&schema, &["spec", "preconditions", "[]", "id"]),
        ids(&PreconditionId::ALL.map(record::precondition_id))
    );
    let what = [
        InspectWhat::PreviousLogs,
        InspectWhat::PodEvents,
        InspectWhat::Node,
        InspectWhat::Quota,
        InspectWhat::StorageClass,
        InspectWhat::MetricsApi,
    ];
    assert_eq!(
        enum_at(&schema, &["spec", "inspect", "what"]),
        ids(&what.map(record::inspect_what_id))
    );
    let kinds = [
        TargetKind::Pod,
        TargetKind::Job,
        TargetKind::ReplicaSet,
        TargetKind::Deployment,
        TargetKind::PersistentVolumeClaim,
        TargetKind::HorizontalPodAutoscaler,
    ];
    assert_eq!(
        enum_at(&schema, &["spec", "inspect", "object", "kind"]),
        ids(&kinds.map(record::target_kind_id))
    );
    let managed = [ManagedBy::Argocd, ManagedBy::Flux, ManagedBy::Unknown];
    assert_eq!(
        enum_at(&schema, &["spec", "managedBy"]),
        ids(&managed.map(record::managed_by_id))
    );
    assert_eq!(
        enum_at(&schema, &["spec", "rolloutUndo", "differs", "[]"]),
        [
            "image",
            "env",
            "resources",
            "probes",
            "command",
            "volumes",
            "other"
        ]
    );
    assert_eq!(enum_at(&schema, &["spec", "mode"]), ["proposed"]);
    assert_eq!(enum_at(&schema, &["spec", "decider"]), ["table"]);
    assert_eq!(
        enum_at(&schema, &["spec", "setImagePullPolicy", "from"]),
        ["Never"]
    );
}

/// Every variant of the lists written out above, so that a new variant fails to compile here
/// until the schema test names it.
#[test]
fn the_hand_written_lists_are_exhaustive() {
    let exhaustive_what = |w: InspectWhat| match w {
        InspectWhat::PreviousLogs
        | InspectWhat::PodEvents
        | InspectWhat::Node
        | InspectWhat::Quota
        | InspectWhat::StorageClass
        | InspectWhat::MetricsApi => 6,
    };
    let exhaustive_kind = |k: TargetKind| match k {
        TargetKind::Pod
        | TargetKind::Job
        | TargetKind::ReplicaSet
        | TargetKind::Deployment
        | TargetKind::PersistentVolumeClaim
        | TargetKind::HorizontalPodAutoscaler => 6,
    };
    let exhaustive_managed = |m: ManagedBy| match m {
        ManagedBy::Argocd | ManagedBy::Flux | ManagedBy::Unknown => 3,
    };
    assert_eq!(exhaustive_what(InspectWhat::Node), 6);
    assert_eq!(exhaustive_kind(TargetKind::Pod), 6);
    assert_eq!(exhaustive_managed(ManagedBy::Flux), 3);
}

#[test]
fn the_cel_rules_are_pinned_and_mirrored() {
    let schema = schema();
    let rules = schema["properties"]["spec"]["x-kubernetes-validations"]
        .as_array()
        .expect("the spec's rules");
    assert_eq!(rules.len(), Rule::ALL.len());
    for (rule, written) in Rule::ALL.into_iter().zip(rules) {
        assert_eq!(written["rule"], rule.cel(), "{rule:?}");
        assert_eq!(written["message"], rule.message(), "{rule:?}");
        let keys: Vec<&String> = written.as_object().expect("a rule").keys().collect();
        assert_eq!(keys, ["message", "rule"], "{rule:?}");
    }
    // The texts themselves, so that a change to both the schema and the mirror shows here.
    let pinned: Vec<&str> = rules
        .iter()
        .map(|r| r["rule"].as_str().expect("text"))
        .collect();
    assert_eq!(pinned[0], "self == oldSelf");
    assert_eq!(pinned[1], "has(self.inspect) == (self.action == 'inspect')");
    assert_eq!(pinned[10], "self.action != 'delete-evicted-pods'");
    assert_eq!(
        pinned[15],
        "!has(self.rolloutUndo) || self.rolloutUndo.toRevision < self.rolloutUndo.fromRevision"
    );
    // No other node carries a rule.
    for (path, node) in nodes(&schema) {
        if path != "$.spec" {
            assert!(node.get("x-kubernetes-validations").is_none(), "{path}");
        }
    }
}

/// Whether `value` fits `schema` structurally: types, known fields, required fields, enums,
/// lengths, item counts and integer ranges. Patterns are not evaluated (no regular expression
/// engine): the validated types of the core and the context stand for them.
pub(super) fn fits(value: &Value, schema: &Value, path: &str) -> Result<(), String> {
    let fail = |what: &str| Err(format!("{path}: {what}"));
    match schema["type"].as_str() {
        Some("object") => {
            let Some(object) = value.as_object() else {
                return fail("not an object");
            };
            let properties = schema["properties"].as_object();
            for (key, child) in object {
                let Some(child_schema) = properties.and_then(|p| p.get(key)) else {
                    return fail(&format!("unknown field {key}"));
                };
                fits(child, child_schema, &format!("{path}.{key}"))?;
            }
            for key in schema["required"].as_array().into_iter().flatten() {
                let key = key.as_str().expect("a field name");
                if !object.contains_key(key) {
                    return fail(&format!("missing {key}"));
                }
            }
            Ok(())
        }
        Some("array") => {
            let Some(items) = value.as_array() else {
                return fail("not an array");
            };
            if items.len() as u64 > schema["maxItems"].as_u64().expect("maxItems") {
                return fail("too many items");
            }
            for (index, item) in items.iter().enumerate() {
                fits(item, &schema["items"], &format!("{path}[{index}]"))?;
            }
            if schema["x-kubernetes-list-type"] == "set" {
                let mut seen: Vec<&Value> = Vec::new();
                for item in items {
                    if seen.contains(&item) {
                        return fail("a repeated item in a set");
                    }
                    seen.push(item);
                }
            }
            if schema["x-kubernetes-list-type"] == "map" {
                let mut seen: Vec<&Value> = Vec::new();
                for item in items {
                    if seen.contains(&&item["id"]) {
                        return fail("a repeated key in a map list");
                    }
                    seen.push(&item["id"]);
                }
            }
            Ok(())
        }
        Some("string") => {
            let Some(text) = value.as_str() else {
                return fail("not a string");
            };
            if text.chars().count() as u64 > schema["maxLength"].as_u64().expect("maxLength") {
                return fail("too long");
            }
            if let Some(values) = schema.get("enum")
                && !strings(values).contains(&text)
            {
                return fail("not in the enum");
            }
            Ok(())
        }
        Some("integer") => {
            let Some(number) = value.as_u64() else {
                return fail("not a non-negative integer");
            };
            let min = schema["minimum"].as_u64().expect("minimum");
            let max = schema["maximum"].as_u64().expect("maximum");
            if !(min..=max).contains(&number) {
                return fail("out of range");
            }
            Ok(())
        }
        Some("boolean") => {
            if value.is_boolean() {
                Ok(())
            } else {
                fail("not a boolean")
            }
        }
        _ => fail("a node with no type"),
    }
}

#[test]
fn the_structural_check_refuses_what_the_schema_refuses() {
    let schema = schema();
    let world = World::new(Detection::D001);
    let body = record(&world.decide(), &consistent(&world.incident, 1, at(T0))).expect("a body");
    let spec_schema = &schema["properties"]["spec"];
    assert_eq!(fits(&body["spec"], spec_schema, "spec"), Ok(()));
    let mut unknown = body["spec"].clone();
    unknown["note"] = json!("free text");
    assert!(fits(&unknown, spec_schema, "spec").is_err());
    let mut missing = body["spec"].clone();
    missing
        .as_object_mut()
        .expect("an object")
        .remove("decider");
    assert!(fits(&missing, spec_schema, "spec").is_err());
    let mut wrong = body["spec"].clone();
    wrong["action"] = json!("delete-namespace");
    assert!(fits(&wrong, spec_schema, "spec").is_err());
    let mut long = body["spec"].clone();
    long["target"]["name"] = json!("a".repeat(254));
    assert!(fits(&long, spec_schema, "spec").is_err());
}
