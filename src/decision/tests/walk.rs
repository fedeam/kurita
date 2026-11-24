//! The exhaustive walk: every detection, against the cartesian product of variations of the live
//! target, the incident's facts, the rollout, the row's own fields and the guards (2,272,032
//! decisions). Every decision must be in [`allowed`]'s table for its detection, and the walk must
//! reach every allowed outcome except the ones listed as unreachable.
//!
//! The invariants do not use the preconditions the implementation recorded: for each proposal
//! they recompute from the inputs, as 0006 §4, §5 and §9 and 0008 points 4 to 6 write them, the
//! owner's identity, R1 to R6 and the change since detection for an undo, the container and its
//! live value for the other acting ids, and the object of an `inspect`. `delete-evicted-pods`
//! must never appear (0008 point 5). And whenever the inputs say the Deployment changed since
//! detection, by 0008 point 4's comparison transcribed here on its own ([`changed`]), the decision
//! must name no acting id and no `inspect`.

use std::collections::BTreeSet;

use super::allowed::{UNDO_NEEDS_R5_R6, allowed, inspect_target, key};
use super::*;

type Variation = (&'static str, fn(&mut World));

/// Gives the object the detection's live check reads another UID (for `D011`, makes the owner a
/// ReplicaSet with that UID).
fn target_uid(world: &mut World, uid: Uid) {
    match world.incident.detection {
        Detection::D008 => {
            if let Read::Found(job) = &mut world.live.job {
                job.uid = uid;
            }
        }
        Detection::D011 => {
            world.incident.object.kind = ObjectKind::ReplicaSet;
            world.incident.object.uid = Some(uid);
        }
        Detection::D012 => {
            if let Read::Found(claim) = &mut world.live.claim {
                claim.uid = uid;
            }
        }
        Detection::D013 => {
            if let Read::Found(autoscaler) = &mut world.live.autoscaler {
                autoscaler.uid = uid;
            }
        }
        Detection::D014 => world.edit_deployment(|d| d.uid = uid),
        _ => world.edit_pod(move |pod| pod.uid = uid),
    }
}

/// The live target: as it is, gone, replaced, unreadable, healthy, showing another detection,
/// unidentified, or of another kind.
const TARGET: [Variation; 8] = [
    ("target as built", |_| {}),
    ("target gone", |w| match w.incident.detection {
        Detection::D008 => w.live.job = Read::Gone,
        Detection::D011 => {
            target_uid(w, ELSEWHERE);
            w.live.replica_set = Read::Gone;
        }
        Detection::D012 => w.live.claim = Read::Gone,
        Detection::D013 => w.live.autoscaler = Read::Gone,
        Detection::D014 => w.live.deployment = Read::Gone,
        _ => w.live.pod = Read::Gone,
    }),
    ("target replaced", |w| target_uid(w, ELSEWHERE)),
    ("target unreadable", |w| match w.incident.detection {
        Detection::D008 => w.live.job = Read::Failed,
        Detection::D011 => {
            w.live.replica_sets = Listed::Failed;
            w.live.replica_set = Read::Failed;
        }
        Detection::D012 => w.live.claim = Read::Failed,
        Detection::D013 => w.live.autoscaler = Read::Failed,
        Detection::D014 => w.live.deployment = Read::Failed,
        _ => w.live.pod = Read::Failed,
    }),
    ("failure not seen", |w| match w.incident.detection {
        Detection::D008 => {
            if let Read::Found(job) = &mut w.live.job {
                job.failed = false;
            }
        }
        Detection::D011 => {
            w.edit_replica_sets(|sets| {
                sets.iter_mut().for_each(|rs| rs.replica_failure = false);
            });
            if let Read::Found(rs) = &mut w.live.replica_set {
                rs.replica_failure = false;
            }
        }
        Detection::D012 => {
            if let Read::Found(claim) = &mut w.live.claim {
                claim.phase = ClaimPhase::Bound;
                claim.volume_name_empty = false;
            }
        }
        Detection::D013 => {
            if let Read::Found(autoscaler) = &mut w.live.autoscaler {
                autoscaler.scaling_active = (ConditionStatus::True, ScalingActiveReason::Other);
                autoscaler.able_to_scale = (ConditionStatus::True, AbleToScaleReason::Other);
            }
        }
        Detection::D014 => w.edit_deployment(|d| d.progressing = Progressing::Other),
        _ => w.set_pod(pod_showing(Detection::D014)),
    }),
    ("another detection", |w| {
        let detection = w.incident.detection;
        if is_pod_detection(detection) {
            let other = if detection == Detection::D001 {
                Detection::D005
            } else {
                Detection::D001
            };
            w.set_pod(pod_showing(other));
        }
    }),
    ("object without a UID", |w| w.incident.object.uid = None),
    ("object of another kind", |w| {
        w.incident.object.kind = ObjectKind::StatefulSet;
    }),
];

/// The incident's facts beyond the object, and the live values the change since detection compares.
const FACTS: [Variation; 7] = [
    ("facts as built", |_| {}),
    ("no sample", |w| w.incident.sample = None),
    ("owner lookup failed", |w| {
        w.incident.missing.owner_lookup_failed = true;
    }),
    ("revision changed", |w| {
        if let Some(at) = &mut w.incident.deployment {
            at.revision = revision(2);
        }
        if let Some(Sample {
            controller: Some(controller),
            ..
        }) = &mut w.incident.sample
        {
            controller.revision = Some(revision(2));
        }
    }),
    // For `D014` a change; for `D001` to `D005` the residue 0008 point 4 accepts.
    ("generation moved since detection", |w| {
        w.edit_deployment(|d| {
            d.generation = 6;
            d.observed_generation = Some(6);
        });
    }),
    ("newest ReplicaSet changed", |w| {
        if let Some(Sample {
            controller: Some(controller),
            ..
        }) = &mut w.incident.sample
        {
            controller.uid = RS_OLD;
        }
        // kausa saw a Pod of the ReplicaSet that was the newest then.
        w.edit_pod(|pod| {
            pod.controller = Some(PodController {
                kind: ControllerKind::ReplicaSet,
                uid: RS_OLD,
            });
        });
    }),
    ("no values to compare", |w| {
        w.incident.deployment = None;
        if let Some(sample) = &mut w.incident.sample {
            sample.controller = None;
        }
    }),
];

/// The Deployment and its ReplicaSets.
const ROLLOUT: [Variation; 23] = [
    ("rollout as built", |_| {}),
    ("controlled by an operator", |w| {
        w.edit_deployment(|d| d.controlled = true);
    }),
    ("paused", |w| w.edit_deployment(|d| d.paused = true)),
    ("newest available", |w| {
        w.edit_replica_sets(|sets| {
            sets.iter_mut()
                .filter(|rs| rs.uid == RS_NEW)
                .for_each(|rs| rs.available_replicas = 1);
        });
    }),
    ("no previous ReplicaSet", |w| {
        w.edit_replica_sets(|sets| sets.retain(|rs| rs.uid != RS_OLD));
    }),
    ("previous not ready", |w| {
        w.edit_replica_sets(|sets| {
            sets.iter_mut()
                .filter(|rs| rs.uid == RS_OLD)
                .for_each(|rs| rs.ready_replicas = 0);
        });
    }),
    ("env differs too", |w| w.diff().differs.env = true),
    ("templates not compared", |w| w.live.template_diffs.clear()),
    ("templates equal", |w| w.diff().differs = Differs::default()),
    ("ReplicaSets unreadable", |w| {
        w.live.replica_sets = Listed::Failed;
    }),
    ("two newest", |w| {
        w.edit_replica_sets(|sets| sets.push(replica_set(RS_TWIN, "web-twin", 3, 0)));
    }),
    ("Deployment unreadable", |w| {
        if w.incident.detection != Detection::D014 {
            w.live.deployment = Read::Failed;
        }
    }),
    ("containers differ", |w| w.diff().same_containers = false),
    ("a repository differs", |w| {
        w.diff().same_repositories = false
    }),
    ("Deployment replaced", |w| {
        w.edit_deployment(|d| d.uid = ELSEWHERE)
    }),
    ("Deployment replaced, ReplicaSets adopted", |w| {
        w.edit_deployment(|d| d.uid = ELSEWHERE);
        w.edit_replica_sets(|sets| {
            sets.iter_mut()
                .for_each(|rs| rs.controller_uid = Some(ELSEWHERE));
        });
    }),
    ("newest ReplicaSet another Deployment's", |w| {
        w.edit_replica_sets(|sets| {
            sets.iter_mut()
                .filter(|rs| rs.uid == RS_NEW)
                .for_each(|rs| rs.controller_uid = Some(ELSEWHERE));
        });
    }),
    ("Deployment gone", |w| w.live.deployment = Read::Gone),
    ("Progressing absent", |w| {
        w.edit_deployment(|d| d.progressing = Progressing::Absent);
    }),
    ("generation not observed yet", |w| {
        w.edit_deployment(|d| d.observed_generation = Some(4));
    }),
    ("no observed generation", |w| {
        w.edit_deployment(|d| d.observed_generation = None);
    }),
    ("Deployment without a revision", |w| {
        w.edit_deployment(|d| d.revision = None);
    }),
    ("newest without a revision", |w| {
        w.edit_replica_sets(|sets| {
            sets.iter_mut()
                .filter(|rs| rs.uid == RS_NEW)
                .for_each(|rs| rs.revision = None);
        });
    }),
];

/// The fields only one row reads.
const ROW: [Variation; 18] = [
    ("row as built", |_| {}),
    ("never pull", |w| {
        w.edit_pod(|pod| {
            pod.phase = PodPhase::Pending;
            pod.containers[0].state = ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
            pod.containers[0].image_pull_policy = PullPolicy::Never;
        });
    }),
    ("no memory limit", |w| {
        w.edit_pod(|pod| pod.containers[0].memory_limit = None);
    }),
    ("terminated by OOM", |w| {
        w.edit_pod(|pod| {
            pod.containers[0].state = ContainerState::Terminated(TerminationReason::OomKilled);
            pod.containers[0].last_termination = None;
        });
    }),
    ("no readiness probe", |w| {
        w.edit_pod(|pod| pod.containers[0].has_readiness_probe = false);
    }),
    ("21 more evicted Pods", |w| {
        if let Listed::Items(pods) = &mut w.live.pods {
            for i in 0..21u8 {
                let mut pod = pod_showing(Detection::D009);
                pod.uid = Uid::from_bytes([100 + i; 16]);
                pod.name = name(&format!("old-{i}"));
                pods.push(pod);
            }
        }
    }),
    ("Pod of another ReplicaSet", |w| {
        w.edit_pod(|pod| {
            if let Some(controller) = &mut pod.controller {
                controller.uid = RS_OTHER;
            }
        });
    }),
    ("regarding the previous ReplicaSet", |w| {
        w.incident.regarding = Some(Regarding {
            kind: RegardingKind::ReplicaSet,
            uid: Some(RS_OLD),
        });
        let old = items(&w.live.replica_sets)
            .iter()
            .find(|rs| rs.uid == RS_OLD)
            .cloned();
        if let Some(old) = old {
            w.live.replica_set = Read::Found(old);
        }
    }),
    ("regarding without a UID", |w| {
        let kind = if w.incident.detection == Detection::D008 {
            RegardingKind::Job
        } else {
            RegardingKind::ReplicaSet
        };
        w.incident.regarding = Some(Regarding { kind, uid: None });
    }),
    ("unable to scale", |w| {
        if let Read::Found(autoscaler) = &mut w.live.autoscaler {
            autoscaler.scaling_active = (ConditionStatus::True, ScalingActiveReason::Other);
            autoscaler.able_to_scale = (ConditionStatus::False, AbleToScaleReason::FailedGetScale);
        }
    }),
    (
        "a healthy sidecar with an old OOM, a limit and Never",
        |w| {
            w.edit_pod(|pod| {
                pod.containers[0].memory_limit = None;
                pod.containers.push(old_oom_sidecar());
            });
        },
    ),
    ("the same sidecar first", |w| {
        w.edit_pod(|pod| {
            pod.containers[0].memory_limit = None;
            pod.containers.insert(0, old_oom_sidecar());
        });
    }),
    ("a second failing container", |w| {
        w.edit_pod(|pod| {
            let mut c = pod.containers[0].clone();
            c.name = ContainerName::new("sidecar").expect("a valid container name");
            c.memory_limit = Some(bytes(256 << 20));
            pod.containers[0].memory_limit = None;
            pod.containers.push(c);
        });
    }),
    ("never pull on a sidecar", |w| {
        w.edit_pod(|pod| {
            let mut c = container(ContainerState::Waiting(WaitingReason::ErrImageNeverPull));
            c.name = ContainerName::new("sidecar").expect("a valid container name");
            c.image_pull_policy = PullPolicy::Never;
            pod.containers.push(c);
        });
    }),
    ("Pod orphaned", |w| w.edit_pod(|pod| pod.controller = None)),
    ("terminated with StartError, restarted", |w| {
        w.edit_pod(|pod| {
            pod.containers[0].state = ContainerState::Terminated(TerminationReason::StartError);
            pod.containers[0].restart_count = 1;
        });
    }),
    ("terminated without a reason, restarted", |w| {
        w.edit_pod(|pod| {
            pod.containers[0].state = ContainerState::Terminated(TerminationReason::Absent);
            pod.containers[0].restart_count = 1;
        });
    }),
    ("regarding a Job", |w| {
        w.incident.regarding = Some(Regarding {
            kind: RegardingKind::Job,
            uid: Some(JOB),
        });
    }),
];

/// A sidecar that is running and ready now, after an `OOMKilled` termination, with a memory
/// limit and the `Never` pull policy: it shows no detection.
fn old_oom_sidecar() -> LiveContainer {
    let mut c = container(ContainerState::Running);
    c.name = ContainerName::new("sidecar").expect("a valid container name");
    c.ready = true;
    c.last_termination = Some(TerminationReason::OomKilled);
    c.restart_count = 1;
    c.memory_limit = Some(bytes(64 << 20));
    c.image_pull_policy = PullPolicy::Never;
    c
}

/// The guards.
const GUARDS: [Variation; 7] = [
    ("no budget used", |_| {}),
    ("managed by Argo CD", |w| {
        w.guards.managed_by = Some(ManagedBy::Argocd);
    }),
    ("fingerprint in cooldown", |w| {
        w.guards.budget.fingerprint_last_6h = 1;
        w.guards.managed_by = Some(ManagedBy::Flux);
    }),
    ("namespace budget spent", |w| {
        w.guards.budget.namespace_last_hour = 10;
    }),
    ("namespace budget one short", |w| {
        w.guards.budget.namespace_last_hour = 9;
    }),
    ("cluster budget spent", |w| {
        w.guards.budget.cluster_last_hour = 60;
    }),
    ("cluster budget one short", |w| {
        w.guards.budget.cluster_last_hour = 59;
    }),
];

/// The allowed outcomes the walk cannot reach, with why. Every row whose last candidate is an
/// `inspect`, which always holds once the live check confirmed the failure, never gets to
/// `no-safe-action`. `D006` never gets to `none{not-reproduced}`: only a readiness failure has a
/// typed field, so a Pod that does not show one is `unconfirmable` (the reading in `check::pod`).
const UNREACHABLE: [(Detection, &str); 13] = [
    (Detection::D006, "none:not-reproduced"),
    (Detection::D001, "needs-human:no-safe-action"),
    (Detection::D002, "needs-human:no-safe-action"),
    (Detection::D003, "needs-human:no-safe-action"),
    (Detection::D004, "needs-human:no-safe-action"),
    (Detection::D005, "needs-human:no-safe-action"),
    (Detection::D006, "needs-human:no-safe-action"),
    (Detection::D007, "needs-human:no-safe-action"),
    (Detection::D008, "needs-human:no-safe-action"),
    (Detection::D010, "needs-human:no-safe-action"),
    (Detection::D011, "needs-human:no-safe-action"),
    (Detection::D012, "needs-human:no-safe-action"),
    (Detection::D013, "needs-human:no-safe-action"),
];

/// The target variations under which the failure cannot be confirmed now: facts alone never
/// suffice, so no `inspect` and no acting id (0006 §3).
const UNCONFIRMED: [&str; 4] = [
    "target gone",
    "target replaced",
    "target unreadable",
    "failure not seen",
];

/// The limits of 0006 §9, transcribed: one proposal per fingerprint every 6 hours, 10 per
/// namespace per hour, 60 per hour across the cluster.
const ADR_BUDGET: (u32, u32, u32) = (1, 10, 60);

fn found<T>(read: &Read<T>) -> Option<&T> {
    match read {
        Read::Found(object) => Some(object),
        Read::Gone | Read::Failed => None,
    }
}

fn items<T>(listed: &Listed<T>) -> &[T] {
    match listed {
        Listed::Items(items) => items,
        Listed::Failed => &[],
    }
}

/// Whether a container is failing now with an out-of-memory kill (0006 §4 row `D003`: "the last
/// termination is `OOMKilled`", confirmed "now"): restarting after one, or terminated by one.
fn failing_oom(c: &LiveContainer) -> bool {
    c.state == ContainerState::Terminated(TerminationReason::OomKilled)
        || (c.state == ContainerState::Waiting(WaitingReason::CrashLoopBackOff)
            && c.last_termination == Some(TerminationReason::OomKilled))
}

/// Whether a live Pod shows a Pod detection, from 0006 §4's "Live check" column: a necessary
/// condition, without kausa's precedence between the rows of one container.
fn adr_shows(pod: &LivePod, detection: Detection) -> bool {
    use ContainerState as S;
    use TerminationReason as T;
    use WaitingReason as W;
    let any = |f: fn(&LiveContainer) -> bool| pod.containers.iter().any(f);
    match detection {
        Detection::D001 => {
            pod.phase != PodPhase::Failed
                && any(|c| {
                    c.state == S::Waiting(W::CrashLoopBackOff)
                        || (matches!(c.state, S::Terminated(r) if r != T::Completed && r != T::Absent)
                            && c.restart_count >= 1)
                })
        }
        Detection::D002 => any(|c| {
            matches!(
                c.state,
                S::Waiting(
                    W::ErrImagePull
                        | W::ImagePullBackOff
                        | W::InvalidImageName
                        | W::ErrImageNeverPull
                )
            )
        }),
        Detection::D003 => any(failing_oom),
        Detection::D004 => any(|c| {
            matches!(
                c.state,
                S::Waiting(
                    W::CreateContainerConfigError
                        | W::CreateContainerError
                        | W::RunContainerError
                        | W::CrashLoopBackOff
                )
            )
        }),
        Detection::D005 => {
            pod.phase == PodPhase::Pending && pod.pod_scheduled == ConditionStatus::False
        }
        Detection::D006 => any(|c| c.has_readiness_probe && c.state == S::Running && !c.ready),
        Detection::D007 | Detection::D010 => {
            pod.phase == PodPhase::Pending
                && pod.pod_scheduled == ConditionStatus::True
                && pod.ready_to_start_containers != ConditionStatus::True
        }
        Detection::D009 => {
            pod.phase == PodPhase::Failed && pod.evicted && !pod.rejected_at_admission
        }
        Detection::D008 | Detection::D011 | Detection::D012 | Detection::D013 | Detection::D014 => {
            false
        }
    }
}

/// The sample Pod, read live by the incident's UID, whose controller is the one kausa saw.
fn sample_pod(world: &World) -> Result<&LivePod, &'static str> {
    let sample = world.incident.sample.ok_or("no sample")?;
    let pod = found(&world.live.pod).ok_or("the Pod was not read")?;
    if pod.uid != sample.pod_uid {
        return Err("the Pod has another UID");
    }
    if let Some(seen) = sample.controller
        && pod.controller.map(|c| (c.kind, c.uid)) != Some((seen.kind, seen.uid))
    {
        return Err("the Pod's controller is not the one kausa saw");
    }
    Ok(pod)
}

/// The incident's owner confirmed live as a Deployment an acting id may name (0006 §5, R1's first
/// part; 0008 point 2: an acting id needs a live read of the target's UID; point 5: the sample Pod
/// still controlled by a ReplicaSet the Deployment controls): read with the owner's UID, and the
/// sample Pod, its controller the one kausa saw, controlled by a listed ReplicaSet that this UID
/// controls. Returns the Deployment and that ReplicaSet.
fn confirmed_deployment(world: &World) -> Result<(&LiveDeployment, &LiveReplicaSet), &'static str> {
    let pod = sample_pod(world)?;
    if world.incident.object.kind != ObjectKind::Deployment {
        return Err("the owner is not a Deployment");
    }
    let uid = world.incident.object.uid.ok_or("the owner has no UID")?;
    let deployment = found(&world.live.deployment).ok_or("the Deployment was not read")?;
    if deployment.uid != uid {
        return Err("the Deployment has another UID");
    }
    let controller = pod.controller.ok_or("the Pod is orphaned")?;
    if controller.kind != ControllerKind::ReplicaSet {
        return Err("the Pod's controller is not a ReplicaSet");
    }
    let replica_set = items(&world.live.replica_sets)
        .iter()
        .find(|rs| rs.uid == controller.uid && rs.controller_uid == Some(uid))
        .ok_or("the Pod's ReplicaSet is not the Deployment's")?;
    Ok((deployment, replica_set))
}

/// The Deployment the incident names, read live with its UID.
fn read_deployment(world: &World) -> Option<&LiveDeployment> {
    let uid = world.incident.object.uid?;
    (world.incident.object.kind == ObjectKind::Deployment)
        .then_some(())
        .and(found(&world.live.deployment))
        .filter(|d| d.uid == uid)
}

/// The sample Pod an `inspect` may name: read with the incident's UID and, for `D001` to `D005`
/// under a Deployment that has a UID, that Deployment read live (0008 point 5: a Pod no longer the
/// Deployment's loses the acting ids, not the `inspect`); in any other case, its controller the
/// one kausa saw and the owner, when it carries a UID of a kind that can be checked, matching.
fn identified_pod(world: &World) -> Result<&LivePod, &'static str> {
    let detection = world.incident.detection;
    let undo_row = matches!(
        detection,
        Detection::D001 | Detection::D002 | Detection::D003 | Detection::D004 | Detection::D005
    );
    if undo_row
        && world.incident.object.kind == ObjectKind::Deployment
        && world.incident.object.uid.is_some()
    {
        let sample = world.incident.sample.ok_or("no sample")?;
        let pod = found(&world.live.pod).ok_or("the Pod was not read")?;
        if pod.uid != sample.pod_uid {
            return Err("the Pod has another UID");
        }
        return read_deployment(world)
            .map(|_| pod)
            .ok_or("the Deployment was not read with its UID");
    }
    let pod = sample_pod(world)?;
    let Some(uid) = world.incident.object.uid else {
        return Ok(pod);
    };
    let controller = |kind| pod.controller == Some(PodController { kind, uid });
    let identified = match world.incident.object.kind {
        ObjectKind::Deployment => confirmed_deployment(world).is_ok(),
        ObjectKind::Pod => pod.uid == uid,
        ObjectKind::ReplicaSet => controller(ControllerKind::ReplicaSet),
        ObjectKind::StatefulSet => controller(ControllerKind::StatefulSet),
        ObjectKind::DaemonSet => controller(ControllerKind::DaemonSet),
        ObjectKind::Job => controller(ControllerKind::Job),
        ObjectKind::CronJob
        | ObjectKind::PersistentVolumeClaim
        | ObjectKind::HorizontalPodAutoscaler
        | ObjectKind::Other => true,
    };
    if identified {
        Ok(pod)
    } else {
        Err("the owner was not identified")
    }
}

/// The ReplicaSets the Deployment controls with the unique highest revision, below `below` when
/// given (R3 and R4).
fn highest_below(
    world: &World,
    owner: Uid,
    below: Option<Revision>,
) -> Result<&LiveReplicaSet, &'static str> {
    let owned: Vec<&LiveReplicaSet> = items(&world.live.replica_sets)
        .iter()
        .filter(|rs| rs.controller_uid == Some(owner))
        .filter(|rs| rs.revision.is_some() && below.is_none_or(|b| rs.revision < Some(b)))
        .collect();
    let top = owned
        .iter()
        .filter_map(|rs| rs.revision)
        .max()
        .ok_or("no ReplicaSet with a revision")?;
    match owned
        .iter()
        .filter(|rs| rs.revision == Some(top))
        .collect::<Vec<_>>()
        .as_slice()
    {
        [one] => Ok(one),
        _ => Err("two ReplicaSets share the highest revision"),
    }
}

/// Recomputes, from the inputs and 0006 §4's text, everything a `rollout-undo` needs: the change
/// since detection unchanged (0008 point 4), R1 to R4, a non-empty `differs`, and R5 and R6 on the
/// rows 0007 point 5 makes strict.
fn check_undo(world: &World, undo: &RolloutUndo) -> Result<(), &'static str> {
    let incident = &world.incident;
    let detection = incident.detection;
    if incident.missing.owner_lookup_failed || incident.missing.revision_lookup_failed {
        return Err("kausa reported a failed lookup");
    }
    // R1.
    if incident.object.kind != ObjectKind::Deployment {
        return Err("R1: the owner is not a Deployment");
    }
    let uid = incident.object.uid.ok_or("R1: no owner UID")?;
    let deployment = found(&world.live.deployment).ok_or("R1: no live Deployment")?;
    if deployment.uid != uid {
        return Err("R1: another UID");
    }
    if deployment.controlled || deployment.paused {
        return Err("R1: controlled or paused");
    }
    if deployment
        .observed_generation
        .is_none_or(|o| o < deployment.generation)
    {
        return Err("R1: generation not observed");
    }
    // R3: the newest ReplicaSet, its revision the Deployment's.
    let newest = highest_below(world, uid, None)?;
    if newest.revision.is_none() || newest.revision != deployment.revision {
        return Err("R3: the newest revision is not the Deployment's");
    }
    // R2.
    let progressing = match detection {
        Detection::D014 => deployment.progressing == Progressing::FalseDeadlineExceeded,
        _ => matches!(
            deployment.progressing,
            Progressing::TrueRollingOut | Progressing::FalseDeadlineExceeded
        ),
    };
    if !progressing || newest.available_replicas != 0 {
        return Err("R2: the rollout is complete");
    }
    if is_pod_detection(detection) {
        let pod = sample_pod(world)?;
        let (_, replica_set) = confirmed_deployment(world)?;
        if replica_set.uid != newest.uid || !adr_shows(pod, detection) {
            return Err("R2: the failing Pod is not the newest ReplicaSet's");
        }
    }
    // R4.
    let previous = highest_below(world, uid, newest.revision)?;
    // The change since detection.
    let live_revision = deployment.revision.ok_or("no live revision")?;
    if detection == Detection::D014 {
        let at = incident.deployment.ok_or("no values at detection")?;
        if at.generation != deployment.generation || at.revision != live_revision {
            return Err("changed since detection");
        }
    } else {
        let seen = incident
            .sample
            .and_then(|s| s.controller)
            .ok_or("no sample controller")?;
        if seen.kind != ControllerKind::ReplicaSet
            || seen.uid != newest.uid
            || seen.revision != Some(live_revision)
        {
            return Err("changed since detection");
        }
    }
    // The proposal's parameters.
    if undo.deployment.uid != uid
        || undo.deployment.name != deployment.name
        || undo.deployment.namespace != incident.namespace
        || undo.deployment.kind != TargetKind::Deployment
    {
        return Err("the undo names another Deployment");
    }
    if Some(undo.from_revision) != newest.revision || Some(undo.to_revision) != previous.revision {
        return Err("the revisions are not the newest and the previous");
    }
    let diff = world
        .live
        .template_diffs
        .iter()
        .find(|d| d.newer == newest.uid && d.older == previous.uid)
        .ok_or("the templates were not compared")?;
    if undo.differs != diff.differs || diff.differs == Differs::default() {
        return Err("differs is not the comparison's, or empty");
    }
    // R5 and R6.
    if UNDO_NEEDS_R5_R6.contains(&detection) {
        if previous.ready_replicas < 1 {
            return Err("R5: the previous ReplicaSet serves nothing");
        }
        if diff.differs != image_only() || !diff.same_containers || !diff.same_repositories {
            return Err("R6: more than the images differ");
        }
    }
    Ok(())
}

/// The ReplicaSet with the unique highest revision among those the Deployment `owner` controls.
fn newest_uid(world: &World, owner: Uid) -> Option<Uid> {
    highest_below(world, owner, None).ok().map(|rs| rs.uid)
}

/// 0008 point 4, transcribed: whether the inputs say the incident's Deployment changed since
/// detection. Only the rows with a `rollout-undo` candidate, and only once the Deployment is read
/// live with the incident's UID. `D014`: the live `generation` or revision differs from the
/// incident's `deployment`. `D001` to `D005`, when `sample.controller` is a ReplicaSet with a
/// revision and `missing` names no failed lookup: the live revision differs from its revision, or
/// the newest live ReplicaSet's UID from its UID. Never the generation for `D001` to `D005`. A
/// value missing live makes only its own comparison silent.
fn changed(world: &World) -> bool {
    let incident = &world.incident;
    let Some(live) = read_deployment(world) else {
        return false;
    };
    match incident.detection {
        Detection::D014 => incident.deployment.is_some_and(|at| {
            at.generation != live.generation || live.revision.is_some_and(|r| r != at.revision)
        }),
        Detection::D001 | Detection::D002 | Detection::D003 | Detection::D004 | Detection::D005 => {
            if incident.missing.owner_lookup_failed || incident.missing.revision_lookup_failed {
                return false;
            }
            let Some(seen) = incident.sample.and_then(|s| s.controller) else {
                return false;
            };
            let Some(revision) = seen.revision else {
                return false;
            };
            if seen.kind != ControllerKind::ReplicaSet {
                return false;
            }
            live.revision.is_some_and(|r| r != revision)
                || newest_uid(world, live.uid).is_some_and(|newest| newest != seen.uid)
        }
        _ => false,
    }
}

/// `raise-memory-limit` names a container of the sample Pod that is failing now with an
/// out-of-memory kill, with its own live limit; the owner confirmed as a Deployment.
fn check_raise(world: &World, raise: &RaiseMemoryLimit) -> Result<(), &'static str> {
    confirmed_deployment(world)?;
    let pod = sample_pod(world)?;
    let c = pod
        .containers
        .iter()
        .find(|c| c.name == raise.container)
        .ok_or("no such container")?;
    if !failing_oom(c) {
        return Err("the container is not failing with an OOM kill");
    }
    if c.memory_limit != Some(raise.from) {
        return Err("from is not the container's live limit");
    }
    Ok(())
}

/// `set-image-pull-policy` names a container of the sample Pod waiting with `ErrImageNeverPull`
/// whose policy is `Never`; the owner confirmed as a Deployment.
fn check_pull_policy(world: &World, set: &SetImagePullPolicy) -> Result<(), &'static str> {
    confirmed_deployment(world)?;
    let pod = sample_pod(world)?;
    let c = pod
        .containers
        .iter()
        .find(|c| c.name == set.container)
        .ok_or("no such container")?;
    if c.state != ContainerState::Waiting(WaitingReason::ErrImageNeverPull)
        || c.image_pull_policy != PullPolicy::Never
        || set.from != PullPolicyFrom::Never
    {
        return Err("the container does not wait with ErrImageNeverPull and Never");
    }
    Ok(())
}

/// An `inspect` is about the object the live check confirmed: the sample Pod identified as the
/// incident's object's and showing the failure, or the incident's own object read by its UID.
fn check_inspect(world: &World, inspect: &Inspect) -> Result<(), &'static str> {
    let incident = &world.incident;
    let detection = incident.detection;
    if inspect.target.kind != inspect_target(detection) {
        return Err("the target is of another kind");
    }
    if inspect.target.namespace != incident.namespace {
        return Err("the target is in another namespace");
    }
    let uid = inspect.target.uid;
    let same = |read_uid: Option<Uid>| read_uid == Some(uid) && incident.object.uid == Some(uid);
    let held = match detection {
        // 0008 point 6: the Job `regarding` names, its UID and a Job owner's compared when there
        // is one; without `regarding`, 0006 §4's Job that is its own owner, by UID.
        Detection::D008 => {
            let job = found(&world.live.job).ok_or("the Job was not read")?;
            let object = incident.object;
            let identified = match incident.regarding {
                None => same(Some(job.uid)) && object.kind == ObjectKind::Job,
                Some(r) if r.kind == RegardingKind::Job => {
                    r.uid.is_none_or(|u| u == job.uid)
                        && (object.kind != ObjectKind::Job
                            || object.uid.is_none_or(|u| u == job.uid))
                }
                Some(_) => false,
            };
            identified && job.uid == uid && job.failed
        }
        // 0008 point 6: a Deployment or ReplicaSet owner only; the ReplicaSet `regarding` names,
        // read by name, its UID and a ReplicaSet owner's compared when there is one, a Deployment
        // owner's UID controlling it; without `regarding`, 0006 §4's list by the owner's UID.
        Detection::D011 => {
            let object = incident.object;
            let kind_read = matches!(object.kind, ObjectKind::Deployment | ObjectKind::ReplicaSet);
            let deployment_read = object.kind != ObjectKind::Deployment
                || object.uid.is_none()
                || read_deployment(world).is_some();
            let failing = match incident.regarding {
                Some(r) if r.kind == RegardingKind::ReplicaSet => found(&world.live.replica_set)
                    .is_some_and(|rs| {
                        r.uid.is_none_or(|u| u == rs.uid)
                            && match (object.kind, object.uid) {
                                (ObjectKind::ReplicaSet, Some(own)) => rs.uid == own,
                                (ObjectKind::Deployment, Some(own)) => {
                                    rs.controller_uid == Some(own)
                                }
                                _ => true,
                            }
                            && rs.uid == uid
                            && rs.replica_failure
                    }),
                Some(_) => false,
                None => {
                    let owner = object.uid.ok_or("no owner UID")?;
                    items(&world.live.replica_sets).iter().any(|rs| {
                        rs.uid == uid
                            && rs.replica_failure
                            && match object.kind {
                                ObjectKind::ReplicaSet => rs.uid == owner,
                                ObjectKind::Deployment => rs.controller_uid == Some(owner),
                                _ => false,
                            }
                    })
                }
            };
            kind_read && deployment_read && failing
        }
        Detection::D012 => found(&world.live.claim).is_some_and(|c| same(Some(c.uid))),
        Detection::D013 => found(&world.live.autoscaler).is_some_and(|a| same(Some(a.uid))),
        Detection::D014 => false,
        _ => {
            let pod = identified_pod(world)?;
            pod.uid == uid && adr_shows(pod, detection)
        }
    };
    if held {
        Ok(())
    } else {
        Err("the target is not the confirmed object")
    }
}

/// The invariants every decision keeps, beyond the table, recomputed from the inputs.
fn check_invariants(world: &World, decision: &Decision) -> Result<(), &'static str> {
    let detection = world.incident.detection;
    let outcome = decision.outcome();
    if decision.detection() != detection
        || decision.mode() != Mode::Proposed
        || decision.decider() != Decider::Table
        || decision.managed_by() != world.guards.managed_by
    {
        return Err("the decision's fields");
    }
    let proposes = outcome.is_acting() || matches!(outcome, Outcome::Inspect(_));
    let budget = world.guards.budget;
    let (fingerprint, namespace, cluster) = ADR_BUDGET;
    if proposes
        && (budget.fingerprint_last_6h >= fingerprint
            || budget.namespace_last_hour >= namespace
            || budget.cluster_last_hour >= cluster)
    {
        return Err("proposed over the budget");
    }
    match outcome {
        Outcome::RolloutUndo(undo) => check_undo(world, undo),
        Outcome::DeleteEvictedPods(_) => {
            Err("delete-evicted-pods is a candidate for no detection (0008 point 5)")
        }
        Outcome::RaiseMemoryLimit(raise) => check_raise(world, raise),
        Outcome::SetImagePullPolicy(set) => check_pull_policy(world, set),
        Outcome::Inspect(inspect) => check_inspect(world, inspect),
        Outcome::None(_) | Outcome::NeedsHuman(_) => Ok(()),
    }
}

#[test]
fn every_decision_of_the_walk_is_allowed_for_its_detection() {
    let mut decisions = 0usize;
    let mut stopped_by_a_change = 0usize;
    for detection in Detection::ALL {
        let allowed = allowed(detection);
        let mut reached = BTreeSet::new();
        for target in TARGET {
            for facts in FACTS {
                for rollout in ROLLOUT {
                    for row in ROW {
                        for guards in GUARDS {
                            let mut world = World::new(detection);
                            // The target last, so that no other variation shows the failure
                            // again after "failure not seen".
                            for (_, edit) in [facts, rollout, row, guards, target] {
                                edit(&mut world);
                            }
                            let decision = world.decide();
                            let path = || {
                                format!(
                                    "{detection:?} / {} / {} / {} / {} / {}",
                                    target.0, facts.0, rollout.0, row.0, guards.0
                                )
                            };
                            let id = key(decision.outcome());
                            assert!(allowed.contains(&id), "{}: {id} is not allowed", path());
                            if let Err(broken) = check_invariants(&world, &decision) {
                                panic!("{}: {id}: {broken}", path());
                            }
                            if changed(&world) {
                                let outcome = decision.outcome();
                                assert!(
                                    !outcome.is_acting() && inspected(outcome).is_none(),
                                    "{}: {id} after a change since detection",
                                    path()
                                );
                                stopped_by_a_change += 1;
                            }
                            if UNCONFIRMED.contains(&target.0) {
                                let outcome = decision.outcome();
                                assert!(
                                    !outcome.is_acting() && inspected(outcome).is_none(),
                                    "{}: proposed without the failure seen live",
                                    path()
                                );
                            }
                            reached.insert(id);
                            decisions += 1;
                        }
                    }
                }
            }
        }
        let expected: BTreeSet<&str> = allowed
            .iter()
            .copied()
            .filter(|id| !UNREACHABLE.contains(&(detection, *id)))
            .collect();
        assert_eq!(reached, expected, "{detection:?}: reached outcomes");
        assert!(
            !reached.contains("delete-evicted-pods"),
            "{detection:?}: delete-evicted-pods"
        );
    }
    assert!(stopped_by_a_change > 0, "the change oracle never applied");
    assert_eq!(
        decisions,
        Detection::ALL.len()
            * TARGET.len()
            * FACTS.len()
            * ROLLOUT.len()
            * ROW.len()
            * GUARDS.len()
    );
}

#[test]
fn the_unreachable_list_names_only_allowed_outcomes() {
    for (detection, id) in UNREACHABLE {
        assert!(allowed(detection).contains(&id), "{detection:?}: {id}");
    }
}
