//! The comparison of the newest and the previous ReplicaSets' Pod templates, computed while the
//! list is read: only the two templates the core can compare are kept, and only the typed
//! [`TemplateDiff`] leaves.
//!
//! The newest and the previous are picked as `rules::rollout` picks them: the unique highest
//! revision among the Deployment's ReplicaSets, and the unique highest below it. A tie leaves no
//! newest (or no previous), so no comparison.

use serde_json::{Map, Value};

use crate::decision::{Differs, Revision, TemplateDiff, Uid};

/// The label the Deployment controller adds to each ReplicaSet's template; it always differs.
const POD_TEMPLATE_HASH: &str = "pod-template-hash";

/// One ReplicaSet the tracker holds.
struct Slot {
    revision: Revision,
    uid: Uid,
    /// Another ReplicaSet has the same revision: none is the unique highest.
    tied: bool,
    /// Dropped once `tied`: a tied slot is never compared.
    template: Option<Value>,
}

impl Slot {
    fn new(revision: Revision, uid: Uid, template: Option<Value>) -> Self {
        Slot {
            revision,
            uid,
            tied: false,
            template,
        }
    }

    fn tie(&mut self) {
        self.tied = true;
        self.template = None;
    }
}

/// The two highest revisions seen so far, each with its template; at most two templates held.
#[derive(Default)]
pub(super) struct Tracker {
    top: Option<Slot>,
    second: Option<Slot>,
}

impl Tracker {
    /// Offers one ReplicaSet. `template` is called only when the ReplicaSet takes a slot.
    pub(super) fn offer(
        &mut self,
        revision: Revision,
        uid: Uid,
        template: impl FnOnce() -> Option<Value>,
    ) {
        let top = self.top.as_ref().map(|s| s.revision);
        let second = self.second.as_ref().map(|s| s.revision);
        if top.is_none_or(|top| revision > top) {
            self.second = self.top.take();
            self.top = Some(Slot::new(revision, uid, template()));
        } else if top == Some(revision) {
            if let Some(slot) = self.top.as_mut() {
                slot.tie();
            }
        } else if second.is_none_or(|second| revision > second) {
            self.second = Some(Slot::new(revision, uid, template()));
        } else if second == Some(revision)
            && let Some(slot) = self.second.as_mut()
        {
            slot.tie();
        }
    }

    /// The comparison of the newest and the previous, when both are unique and have a template.
    pub(super) fn compare(self) -> Option<TemplateDiff> {
        let (top, second) = (self.top?, self.second?);
        if top.tied || second.tied {
            return None;
        }
        diff(top.uid, top.template?, second.uid, second.template?)
    }
}

/// Compares two Pod templates; `None` when either is malformed (its containers are not a list of
/// objects).
pub(super) fn diff(newer: Uid, mut a: Value, older: Uid, mut b: Value) -> Option<TemplateDiff> {
    for template in [&mut a, &mut b] {
        if let Some(Value::Object(labels)) = template.pointer_mut("/metadata/labels") {
            labels.remove(POD_TEMPLATE_HASH);
        }
    }
    let mut differs = Differs::default();
    let mut same_containers = true;
    let mut same_repositories = true;
    let (Value::Object(mut a), Value::Object(mut b)) = (a, b) else {
        return None;
    };
    let mut spec_a = take_object(&mut a, "spec")?;
    let mut spec_b = take_object(&mut b, "spec")?;
    for key in ["initContainers", "containers"] {
        let left = take_containers(&mut spec_a, key)?;
        let right = take_containers(&mut spec_b, key)?;
        if left.len() != right.len() {
            same_containers = false;
            differs.other = true;
        }
        for (x, y) in left.iter().zip(&right) {
            if x.get("name") != y.get("name") {
                same_containers = false;
            }
            if repository(x.get("image")).is_none()
                || repository(x.get("image")) != repository(y.get("image"))
            {
                same_repositories = false;
            }
            for key in x.keys().chain(y.keys()) {
                if x.get(key) != y.get(key) {
                    mark(&mut differs, container_field(key));
                }
            }
        }
    }
    if spec_a.remove("volumes").unwrap_or(Value::Null)
        != spec_b.remove("volumes").unwrap_or(Value::Null)
    {
        differs.volumes = true;
    }
    if spec_a != spec_b || a != b {
        differs.other = true;
    }
    Some(TemplateDiff {
        newer,
        older,
        differs,
        same_containers,
        same_repositories,
    })
}

/// The object at `key`, taken out; an absent or `null` one is empty; `None` when not an object.
fn take_object(object: &mut Map<String, Value>, key: &str) -> Option<Map<String, Value>> {
    match object.remove(key) {
        None | Some(Value::Null) => Some(Map::new()),
        Some(Value::Object(inner)) => Some(inner),
        Some(_) => None,
    }
}

/// The container list at `key`, taken out; `None` when it is not a list of objects.
fn take_containers(spec: &mut Map<String, Value>, key: &str) -> Option<Vec<Map<String, Value>>> {
    match spec.remove(key) {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Array(items)) => items
            .into_iter()
            .map(|item| match item {
                Value::Object(container) => Some(container),
                _ => None,
            })
            .collect(),
        Some(_) => None,
    }
}

/// Which part of [`Differs`] a container field belongs to.
#[derive(Clone, Copy)]
enum Field {
    Image,
    Env,
    Resources,
    Probes,
    Command,
    Volumes,
    Other,
}

fn container_field(key: &str) -> Field {
    match key {
        "image" => Field::Image,
        "env" | "envFrom" => Field::Env,
        "resources" => Field::Resources,
        "livenessProbe" | "readinessProbe" | "startupProbe" => Field::Probes,
        "command" | "args" => Field::Command,
        "volumeMounts" => Field::Volumes,
        _ => Field::Other,
    }
}

fn mark(differs: &mut Differs, field: Field) {
    match field {
        Field::Image => differs.image = true,
        Field::Env => differs.env = true,
        Field::Resources => differs.resources = true,
        Field::Probes => differs.probes = true,
        Field::Command => differs.command = true,
        Field::Volumes => differs.volumes = true,
        Field::Other => differs.other = true,
    }
}

/// An image reference without its digest and its tag: the repository. `None` when the image is not
/// text.
fn repository(image: Option<&Value>) -> Option<&str> {
    let image = image?.as_str()?;
    let image = image.split_once('@').map_or(image, |(name, _)| name);
    match (image.rfind(':'), image.rfind('/')) {
        (Some(colon), slash) if slash.is_none_or(|slash| colon > slash) => Some(&image[..colon]),
        _ => Some(image),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn uid(n: u8) -> Uid {
        Uid::from_bytes([n; 16])
    }

    fn rev(n: u64) -> Revision {
        Revision::new(n).unwrap()
    }

    fn template(image: &str) -> Value {
        json!({
            "metadata": {"labels": {"app": "web", "pod-template-hash": "7d4b9c"}},
            "spec": {
                "containers": [{"name": "app", "image": image, "env": [{"name": "MODE", "value": "a"}]}],
                "volumes": [{"name": "data", "emptyDir": {}}]
            }
        })
    }

    fn diff_of(a: Value, b: Value) -> Option<TemplateDiff> {
        diff(uid(2), a, uid(1), b)
    }

    #[test]
    fn only_the_image_differs() {
        let mut older = template("registry.example.com/app:1");
        older["metadata"]["labels"]["pod-template-hash"] = json!("5f6a8e");
        let d = diff_of(template("registry.example.com/app:2"), older).unwrap();
        assert_eq!((d.newer, d.older), (uid(2), uid(1)));
        assert!(d.differs.is_image_only());
        assert!(d.same_containers && d.same_repositories);
    }

    #[test]
    fn identical_templates_differ_in_nothing() {
        let d = diff_of(
            template("registry.example.com/app:1"),
            template("registry.example.com/app:1"),
        )
        .unwrap();
        assert!(d.differs.is_empty());
    }

    #[test]
    fn each_field_marks_its_part() {
        type Case = (fn(&mut Value), Differs);
        let cases: [Case; 9] = [
            (
                |t| t["spec"]["containers"][0]["env"][0]["value"] = json!("b"),
                Differs {
                    env: true,
                    ..Differs::default()
                },
            ),
            (
                |t| {
                    t["spec"]["containers"][0]["envFrom"] =
                        json!([{"configMapRef": {"name": "cfg"}}])
                },
                Differs {
                    env: true,
                    ..Differs::default()
                },
            ),
            (
                |t| t["spec"]["containers"][0]["resources"] = json!({"limits": {"memory": "1Gi"}}),
                Differs {
                    resources: true,
                    ..Differs::default()
                },
            ),
            (
                |t| {
                    t["spec"]["containers"][0]["startupProbe"] =
                        json!({"exec": {"command": ["true"]}})
                },
                Differs {
                    probes: true,
                    ..Differs::default()
                },
            ),
            (
                |t| t["spec"]["containers"][0]["args"] = json!(["--fast"]),
                Differs {
                    command: true,
                    ..Differs::default()
                },
            ),
            (
                |t| {
                    t["spec"]["containers"][0]["volumeMounts"] =
                        json!([{"name": "data", "mountPath": "/data"}])
                },
                Differs {
                    volumes: true,
                    ..Differs::default()
                },
            ),
            (
                |t| t["spec"]["volumes"] = json!([]),
                Differs {
                    volumes: true,
                    ..Differs::default()
                },
            ),
            (
                |t| t["spec"]["containers"][0]["ports"] = json!([{"containerPort": 8080}]),
                Differs {
                    other: true,
                    ..Differs::default()
                },
            ),
            (
                |t| t["metadata"]["labels"]["tier"] = json!("front"),
                Differs {
                    other: true,
                    ..Differs::default()
                },
            ),
        ];
        for (i, (change, expected)) in cases.iter().enumerate() {
            let mut newer = template("registry.example.com/app:1");
            change(&mut newer);
            let d = diff_of(newer, template("registry.example.com/app:1")).unwrap();
            assert_eq!(d.differs, *expected, "case {i}");
        }
    }

    #[test]
    fn containers_that_do_not_pair() {
        let mut newer = template("registry.example.com/app:1");
        newer["spec"]["containers"][0]["name"] = json!("main");
        let d = diff_of(newer, template("registry.example.com/app:1")).unwrap();
        assert!(!d.same_containers && d.differs.other);

        let mut newer = template("registry.example.com/app:1");
        newer["spec"]["initContainers"] =
            json!([{"name": "init", "image": "registry.example.com/init:1"}]);
        let d = diff_of(newer, template("registry.example.com/app:1")).unwrap();
        assert!(!d.same_containers && d.differs.other);
    }

    #[test]
    fn repositories() {
        let same = [
            ("registry.example.com/app:1", "registry.example.com/app:2"),
            (
                "registry.example.com:5000/app:1",
                "registry.example.com:5000/app@sha256:0000",
            ),
            ("app", "app:latest"),
            (
                "registry.example.com:5000/app",
                "registry.example.com:5000/app:3",
            ),
        ];
        for (a, b) in same {
            let d = diff_of(template(a), template(b)).unwrap();
            assert!(d.same_repositories, "{a} {b}");
        }
        let different = [
            ("registry.example.com/app:1", "registry.example.com/other:1"),
            ("registry.example.com/app:1", "mirror.example.com/app:1"),
            (
                "registry.example.com:5000/app",
                "registry.example.com:5001/app",
            ),
        ];
        for (a, b) in different {
            assert!(
                !diff_of(template(a), template(b)).unwrap().same_repositories,
                "{a} {b}"
            );
        }
        let mut no_image = template("registry.example.com/app:1");
        no_image["spec"]["containers"][0]["image"] = json!(null);
        assert!(
            !diff_of(no_image.clone(), no_image)
                .unwrap()
                .same_repositories
        );
    }

    #[test]
    fn malformed_templates_give_no_diff() {
        for broken in [
            json!("template"),
            json!({"spec": []}),
            json!({"spec": {"containers": {"name": "app"}}}),
            json!({"spec": {"containers": ["app"]}}),
        ] {
            assert_eq!(
                diff_of(broken, template("registry.example.com/app:1")),
                None
            );
        }
    }

    fn offer(tracker: &mut Tracker, revision: u64, n: u8) {
        tracker.offer(rev(revision), uid(n), || {
            Some(template(&format!("registry.example.com/app:{revision}")))
        });
    }

    #[test]
    fn the_tracker_keeps_the_two_highest() {
        let mut t = Tracker::default();
        for (revision, n) in [(3, 3), (1, 1), (5, 5), (4, 4), (2, 2)] {
            offer(&mut t, revision, n);
        }
        let d = t.compare().unwrap();
        assert_eq!((d.newer, d.older), (uid(5), uid(4)));
    }

    #[test]
    fn a_tie_leaves_no_comparison() {
        let mut t = Tracker::default();
        for (revision, n) in [(5, 5), (4, 4), (5, 6)] {
            offer(&mut t, revision, n);
        }
        assert_eq!(t.compare(), None);

        let mut t = Tracker::default();
        for (revision, n) in [(5, 5), (4, 4), (4, 7)] {
            offer(&mut t, revision, n);
        }
        assert_eq!(t.compare(), None);

        // A higher revision after a tie: the tied one becomes the previous, still tied.
        let mut t = Tracker::default();
        for (revision, n) in [(5, 5), (5, 6), (6, 8)] {
            offer(&mut t, revision, n);
        }
        assert_eq!(t.compare(), None);

        // A tie below the previous does not matter.
        let mut t = Tracker::default();
        for (revision, n) in [(5, 5), (4, 4), (2, 2), (2, 3)] {
            offer(&mut t, revision, n);
        }
        assert!(t.compare().is_some());
    }

    #[test]
    fn a_single_replica_set_or_none_leaves_no_comparison() {
        assert_eq!(Tracker::default().compare(), None);
        let mut t = Tracker::default();
        offer(&mut t, 1, 1);
        assert_eq!(t.compare(), None);
    }

    #[test]
    fn templates_are_taken_only_for_a_slot() {
        let mut t = Tracker::default();
        offer(&mut t, 5, 5);
        offer(&mut t, 4, 4);
        t.offer(rev(1), uid(1), || panic!("a ReplicaSet below both slots"));
        t.offer(rev(5), uid(6), || panic!("a tie keeps no template"));
    }
}
