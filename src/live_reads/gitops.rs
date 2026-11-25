//! `managed_by` (0006 §6): the GitOps markers of the target and of its owners up the chain.
//!
//! The walk goes through ReplicaSets, Deployments and Jobs only, the kinds 0006 §11 lets kurita
//! read. An owner of another kind, an owner whose read fails, denies or answers another object,
//! and a chain longer than [`MAX_WALK_READS`] reads count as a marker of `unknown`. An object
//! already read by the plan is not read again.
//!
//! Each object read keeps only a [`Meta`]: its UID, which markers it carries (three flags) and its
//! owners. No label, annotation or manager text is kept.

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::Value;

use super::MAX_WALK_READS;
use super::api::{Api, Got, Resource};
use super::map;
use crate::decision::{ManagedBy, ObjectName, Uid};

/// Argo CD's default (`annotation`) resource tracking.
const ARGOCD_TRACKING_ID: &str = "argocd.argoproj.io/tracking-id";
/// Argo CD's `label` tracking; also a recommended label other tools set, so alone it is `unknown`.
const INSTANCE_LABEL: &str = "app.kubernetes.io/instance";
/// Flux's kustomize-controller and helm-controller labels.
const FLUX_LABELS: [&str; 4] = [
    "kustomize.toolkit.fluxcd.io/name",
    "kustomize.toolkit.fluxcd.io/namespace",
    "helm.toolkit.fluxcd.io/name",
    "helm.toolkit.fluxcd.io/namespace",
];
/// Flux's kustomize-controller field manager.
const FLUX_MANAGER: &str = "kustomize-controller";
/// The owner references of one object the walk follows; an object with more is `unknown`.
const MAX_OWNERS: usize = 8;

/// A label or annotation key that also marks an object as managed (the chart's extra marker keys,
/// 0006 §6). A Kubernetes qualified name: an optional DNS subdomain prefix and `/`, then a name of
/// at most 63 characters, alphanumeric at both ends, with `-`, `_` and `.` inside.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct MarkerKey(String);

impl MarkerKey {
    /// The key, when it is a valid qualified name.
    pub fn new(key: &str) -> Option<Self> {
        let (prefix, name) = match key.split_once('/') {
            Some((prefix, name)) => (Some(prefix), name),
            None => (None, key),
        };
        if prefix.is_some_and(|p| ObjectName::new(p).is_none()) || !qualified_name(name) {
            return None;
        }
        Some(MarkerKey(key.to_owned()))
    }

    /// The key.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn qualified_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let edge = |b: &u8| b.is_ascii_alphanumeric();
    !bytes.is_empty()
        && bytes.len() <= 63
        && bytes.first().is_some_and(edge)
        && bytes.last().is_some_and(edge)
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// The markers one object carries.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Markers {
    pub(super) argocd: bool,
    pub(super) flux: bool,
    pub(super) unknown: bool,
}

impl Markers {
    fn add(&mut self, other: Markers) {
        self.argocd |= other.argocd;
        self.flux |= other.flux;
        self.unknown |= other.unknown;
    }

    /// One named tool is that tool; both, or only `unknown`, is `unknown`; none is absent.
    fn managed_by(self) -> Option<ManagedBy> {
        match (self.argocd, self.flux, self.unknown) {
            (true, false, _) => Some(ManagedBy::Argocd),
            (false, true, _) => Some(ManagedBy::Flux),
            (true, true, _) | (false, false, true) => Some(ManagedBy::Unknown),
            (false, false, false) => None,
        }
    }
}

/// An owner reference the walk can follow.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Owner {
    resource: Resource,
    name: ObjectName,
    uid: Uid,
}

/// What the walk needs of one object read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Meta {
    pub(super) uid: Uid,
    pub(super) markers: Markers,
    pub(super) owners: Vec<Owner>,
}

/// The [`Meta`] of an object; `None` only when its UID is missing or malformed. Malformed labels,
/// annotations, managed fields or owner references set the `unknown` marker.
pub(super) fn meta(value: &Value, extra: &[MarkerKey]) -> Option<Meta> {
    let uid = map::uid(value)?;
    let metadata = value.get("metadata");
    let mut markers = Markers::default();
    let labels = string_map(metadata, "labels", &mut markers);
    let annotations = string_map(metadata, "annotations", &mut markers);
    let has_label = |key: &str| labels.is_some_and(|l| l.contains_key(key));
    let has_annotation = |key: &str| annotations.is_some_and(|a| a.contains_key(key));
    markers.argocd = has_annotation(ARGOCD_TRACKING_ID);
    if has_label(INSTANCE_LABEL) && !markers.argocd {
        markers.unknown = true;
    }
    markers.flux = FLUX_LABELS.iter().any(|key| has_label(key));
    match metadata.and_then(|m| m.get("managedFields")) {
        None | Some(Value::Null) => {}
        Some(Value::Array(entries)) => {
            markers.flux |= entries
                .iter()
                .any(|entry| entry.get("manager").and_then(Value::as_str) == Some(FLUX_MANAGER));
        }
        Some(_) => markers.unknown = true,
    }
    if extra
        .iter()
        .any(|key| has_label(key.as_str()) || has_annotation(key.as_str()))
    {
        markers.unknown = true;
    }
    let owners = owners(metadata, &mut markers);
    Some(Meta {
        uid,
        markers,
        owners,
    })
}

/// `labels` or `annotations`: absent is empty; not an object sets `unknown`.
fn string_map<'v>(
    metadata: Option<&'v Value>,
    key: &str,
    markers: &mut Markers,
) -> Option<&'v serde_json::Map<String, Value>> {
    match metadata.and_then(|m| m.get(key)) {
        None | Some(Value::Null) => None,
        Some(Value::Object(map)) => Some(map),
        Some(_) => {
            markers.unknown = true;
            None
        }
    }
}

/// The owners the walk follows. An owner of a kind it does not read, a malformed reference, or
/// more than [`MAX_OWNERS`] set `unknown`.
fn owners(metadata: Option<&Value>, markers: &mut Markers) -> Vec<Owner> {
    let references = match metadata.and_then(|m| m.get("ownerReferences")) {
        None | Some(Value::Null) => return Vec::new(),
        Some(Value::Array(references)) if references.len() <= MAX_OWNERS => references,
        Some(_) => {
            markers.unknown = true;
            return Vec::new();
        }
    };
    let mut owners = Vec::new();
    for reference in references {
        let text = |key: &str| reference.get(key).and_then(Value::as_str);
        let resource = match (text("apiVersion"), text("kind")) {
            (Some("apps/v1"), Some("ReplicaSet")) => Resource::ReplicaSets,
            (Some("apps/v1"), Some("Deployment")) => Resource::Deployments,
            (Some("batch/v1"), Some("Job")) => Resource::Jobs,
            _ => {
                markers.unknown = true;
                continue;
            }
        };
        match (
            text("name").and_then(ObjectName::new),
            text("uid").and_then(Uid::parse),
        ) {
            (Some(name), Some(uid)) => owners.push(Owner {
                resource,
                name,
                uid,
            }),
            _ => markers.unknown = true,
        }
    }
    owners
}

/// Walks the owners of the object `start` for markers: the objects the plan read are in `metas`;
/// any other owner is read, at most [`MAX_WALK_READS`] of them.
pub(super) async fn walk(
    api: &Api<'_>,
    metas: &HashMap<Uid, Meta>,
    start: Uid,
    extra: &[MarkerKey],
) -> Option<ManagedBy> {
    let mut markers = Markers::default();
    let Some(first) = metas.get(&start).cloned() else {
        return Some(ManagedBy::Unknown);
    };
    let mut visited = HashSet::from([start]);
    let mut queue = VecDeque::from([first]);
    let mut reads = 0;
    while let Some(next) = queue.pop_front() {
        markers.add(next.markers);
        for owner in next.owners {
            if !visited.insert(owner.uid) {
                continue;
            }
            if let Some(known) = metas.get(&owner.uid) {
                queue.push_back(known.clone());
                continue;
            }
            if reads == MAX_WALK_READS {
                markers.unknown = true;
                continue;
            }
            reads += 1;
            let read = match api.get(owner.resource, &owner.name).await {
                Got::Found(value) => meta(&value, extra).filter(|m| m.uid == owner.uid),
                Got::Gone | Got::Failed => None,
            };
            match read {
                Some(read) => queue.push_back(read),
                None => markers.unknown = true,
            }
        }
    }
    markers.managed_by()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const UID: &str = "33333333-3333-4333-8333-333333333333";

    fn object(metadata: Value) -> Value {
        let mut metadata = metadata;
        metadata["uid"] = json!(UID);
        json!({ "metadata": metadata })
    }

    fn markers(metadata: Value, extra: &[MarkerKey]) -> Markers {
        meta(&object(metadata), extra).unwrap().markers
    }

    #[test]
    fn marker_keys() {
        for good in [
            "example.com/managed",
            "managed",
            "a",
            "team.example.com/owner_v2",
            "x/y.z-1",
        ] {
            assert_eq!(MarkerKey::new(good).unwrap().as_str(), good);
        }
        for bad in [
            "",
            "/managed",
            "example.com/",
            "Example.com/managed",
            "-managed",
            "managed-",
            "a/b/c",
            "with space",
            &"m".repeat(64),
        ] {
            assert_eq!(MarkerKey::new(bad), None, "{bad}");
        }
    }

    #[test]
    fn each_marker() {
        let none = Markers::default();
        let argocd = Markers {
            argocd: true,
            ..none
        };
        let flux = Markers { flux: true, ..none };
        let unknown = Markers {
            unknown: true,
            ..none
        };
        let cases = [
            (json!({}), none),
            (
                json!({"labels": {"app": "web"}, "annotations": {"note": "x"}}),
                none,
            ),
            (
                json!({"annotations": {"argocd.argoproj.io/tracking-id": "shop:apps/Deployment:shop/web"}}),
                argocd,
            ),
            (
                json!({"labels": {"app.kubernetes.io/instance": "web"}}),
                unknown,
            ),
            (
                json!({"labels": {"app.kubernetes.io/instance": "web"},
                    "annotations": {"argocd.argoproj.io/tracking-id": "shop:apps/Deployment:shop/web"}}),
                argocd,
            ),
            (
                json!({"labels": {"kustomize.toolkit.fluxcd.io/name": "apps"}}),
                flux,
            ),
            (
                json!({"labels": {"helm.toolkit.fluxcd.io/namespace": "flux-system"}}),
                flux,
            ),
            (
                json!({"managedFields": [{"manager": "kubectl"}, {"manager": "kustomize-controller"}]}),
                flux,
            ),
            (
                json!({"managedFields": [{"manager": "kustomize-controller-extra"}]}),
                none,
            ),
            // A marker key as the value of another key is not a marker.
            (
                json!({"labels": {"app": "argocd.argoproj.io/tracking-id"}}),
                none,
            ),
            // Malformed metadata: unknown.
            (json!({"labels": ["app.kubernetes.io/instance"]}), unknown),
            (
                json!({"managedFields": {"manager": "kustomize-controller"}}),
                unknown,
            ),
        ];
        for (metadata, expected) in cases {
            assert_eq!(markers(metadata.clone(), &[]), expected, "{metadata}");
        }
    }

    #[test]
    fn extra_marker_keys_only_add_unknown() {
        let extra = [MarkerKey::new("example.com/managed-by").unwrap()];
        let as_label = json!({"labels": {"example.com/managed-by": "pipeline"}});
        let as_annotation = json!({"annotations": {"example.com/managed-by": "pipeline"}});
        for metadata in [as_label.clone(), as_annotation] {
            assert!(markers(metadata, &extra).unknown);
        }
        assert_eq!(markers(as_label, &[]), Markers::default());
    }

    #[test]
    fn owners_the_walk_follows() {
        let owner_uid = "44444444-4444-4444-8444-444444444444";
        let m = meta(
            &object(json!({"ownerReferences": [
                {"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "web-7d4b9c", "uid": owner_uid},
                {"apiVersion": "batch/v1", "kind": "Job", "name": "nightly", "uid": owner_uid},
                {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web", "uid": owner_uid}
            ]})),
            &[],
        )
        .unwrap();
        assert_eq!(m.owners.len(), 3);
        assert!(!m.markers.unknown);
        let resources: Vec<Resource> = m.owners.iter().map(|o| o.resource).collect();
        assert_eq!(
            resources,
            [Resource::ReplicaSets, Resource::Jobs, Resource::Deployments]
        );

        for references in [
            json!([{"apiVersion": "apps/v1", "kind": "StatefulSet", "name": "db", "uid": owner_uid}]),
            json!([{"apiVersion": "batch/v1", "kind": "CronJob", "name": "nightly", "uid": owner_uid}]),
            json!([{"apiVersion": "example.com/v1", "kind": "Rollout", "name": "web", "uid": owner_uid}]),
            json!([{"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "web", "uid": "nope"}]),
            json!([{"apiVersion": "apps/v1", "kind": "ReplicaSet", "uid": owner_uid}]),
            json!({"kind": "ReplicaSet"}),
            json!(vec![
                json!({"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "web", "uid": owner_uid});
                MAX_OWNERS + 1
            ]),
        ] {
            let m = meta(
                &object(json!({ "ownerReferences": references.clone() })),
                &[],
            )
            .unwrap();
            assert!(m.markers.unknown, "{references}");
        }
    }

    #[test]
    fn combining_markers() {
        let combine = |list: &[Markers]| {
            let mut all = Markers::default();
            for m in list {
                all.add(*m);
            }
            all.managed_by()
        };
        let none = Markers::default();
        let argocd = Markers {
            argocd: true,
            ..none
        };
        let flux = Markers { flux: true, ..none };
        let unknown = Markers {
            unknown: true,
            ..none
        };
        assert_eq!(combine(&[]), None);
        assert_eq!(combine(&[none, none]), None);
        assert_eq!(combine(&[argocd, none]), Some(ManagedBy::Argocd));
        assert_eq!(combine(&[none, flux]), Some(ManagedBy::Flux));
        assert_eq!(combine(&[argocd, unknown]), Some(ManagedBy::Argocd));
        assert_eq!(combine(&[argocd, flux]), Some(ManagedBy::Unknown));
        assert_eq!(combine(&[unknown]), Some(ManagedBy::Unknown));
    }

    #[test]
    fn a_meta_needs_a_uid() {
        assert_eq!(meta(&json!({"metadata": {"name": "web"}}), &[]), None);
    }
}
