//! The decision core of v0.1: one deterministic function from typed data to one outcome.
//!
//! It implements
//! [ADR 0008](https://github.com/fedeam/kurita/blob/main/docs/adr/0008-contract-with-kausa.md)
//! as merged, while 0008 is `proposed`. The docs cite 0008 as "0008 point N".
//! The loop of `kurita run` ([`crate::run`]) calls the core; no release ships it before 0008 is
//! accepted.
//!
//! [`decide`] takes the typed facts of one kausa incident ([`Incident`]), what kurita read live
//! ([`Observations`]) and the guard inputs ([`Guards`]), and returns a [`Decision`]: one id of the
//! closed vocabulary of 0006 §2 with its typed parameters, the preconditions it evaluated with
//! whether each held, and `managed_by`. It does no I/O, reads no clock, and has no text input:
//! every string the cluster returns is mapped to an enum, or validated into a name that is only
//! carried to the outcome, before it gets here.
//!
//! The order is 0007 point 1's:
//!
//! 1. the live check (0006 §5): the target and the incident's owner identified by UID, then the
//!    failure; `none` or `needs-human` when either cannot be confirmed now;
//! 2. the change since detection, for the rows with a `rollout-undo` candidate (0008 point 4);
//! 3. the proposal budget (0006 §9);
//! 4. the row's candidates in order, the first that holds;
//! 5. `needs-human{no-safe-action}`, for the rows where a candidate can fail, and for `D009`,
//!    whose row proposes nothing (0008 point 5).
//!
//! The rules on clocks and counts belong to the part that reads Incidents and Remediations, not
//! to the core: deciding an Incident only while it is younger than 6 hours by its
//! `creationTimestamp` (0008 point 3), creating nothing while 500 or more records exist (0008
//! point 8), and counting the budget's windows from the Remediations, counting only proposals,
//! `inspect` and acting ids (0008 point 8), the fingerprint's keyed by namespace and fingerprint,
//! each record at its `creationTimestamp` (0008 point 8). The budget
//! reaches the core only as the counts of [`BudgetUse`].
//!
//! Every outcome is proposed only ([`Mode::Proposed`]). Opt-in (0006 §7) is not an input: it
//! gates execution, which v0.1 does not have.

mod check;
mod ids;
mod incident;
mod live;
mod outcome;
mod rows;
mod rules;

#[cfg(test)]
mod tests;

pub use check::{PER_CLUSTER_PER_HOUR, PER_FINGERPRINT_PER_6H, PER_NAMESPACE_PER_HOUR};
pub use ids::{Bytes, ContainerName, MAX_RECORD_INTEGER, Namespace, ObjectName, Revision, Uid};
pub use incident::{
    ControllerKind, DeploymentAtDetection, Detection, Incident, IncidentObject, Missing,
    ObjectKind, Regarding, RegardingKind, Sample, SampleController,
};
pub use live::{
    AbleToScaleReason, BudgetUse, ClaimPhase, ConditionStatus, ContainerState, Differs, Guards,
    Listed, LiveAutoscaler, LiveClaim, LiveContainer, LiveDeployment, LiveJob, LivePod,
    LiveReplicaSet, ManagedBy, Observations, PodController, PodPhase, Progressing, PullPolicy,
    Read, ScalingActiveReason, TemplateDiff, TerminationReason, WaitingReason,
};
pub use outcome::{
    Decider, Decision, DeleteEvictedPods, Inspect, InspectWhat, Limit, MAX_EVICTED_PODS, Mode,
    NeedsHumanReason, NoneReason, ObjectRef, Outcome, PodRef, PreconditionId, Preconditions,
    PullPolicyFrom, RaiseMemoryLimit, RolloutUndo, SetImagePullPolicy, TargetKind,
};

/// Whether a live Pod shows a detection now, for the live reads: they skip the reads the core
/// does not reach once a Pod does not show its detection.
pub(crate) use check::shows;
use check::{Change, GuardReason, Stop};
use rows::PodRow;

/// Decides one incident. Pure and deterministic: the same inputs always give the same decision.
pub fn decide(incident: &Incident, live: &Observations, guards: &Guards) -> Decision {
    let mut preconditions = Preconditions::default();
    let outcome = run(incident, live, guards, &mut preconditions).unwrap_or_else(Outcome::from);
    Decision {
        detection: incident.detection,
        outcome,
        preconditions,
        managed_by: guards.managed_by,
    }
}

/// The change since detection: `Changed` stops the decision; `Unchanged` keeps the Deployment for
/// the undo; `CannotRun` drops it, so the row's undo candidates are skipped.
fn after_change<'a>(
    incident: &Incident,
    rollout: Option<rules::Rollout<'a>>,
) -> Result<Option<rules::Rollout<'a>>, Stop> {
    match check::change_since_detection(incident, rollout.as_ref()) {
        Change::Changed => Err(Stop::NeedsHuman(GuardReason::ChangedSinceDetection)),
        Change::Unchanged => Ok(rollout),
        Change::CannotRun => Ok(None),
    }
}

/// The guards of a Pod detection, in order: the live check of the sample Pod and of the
/// incident's owner, the change since detection for the rows with an undo, and the budget. Then
/// the row.
fn pod_row<'a, 'p>(
    incident: &'a Incident,
    live: &'a Observations,
    guards: &Guards,
    pre: &'p mut Preconditions,
) -> Result<PodRow<'a, 'p>, Stop> {
    let (pod, owner) = check::pod(incident, live, pre)?;
    let rollout = if incident.detection.has_rollout_undo() {
        after_change(incident, owner.deployment.map(|d| rules::rollout(live, d)))?
    } else {
        None
    };
    check::budget(guards.budget)?;
    // 0008 point 5: a sample Pod that is no longer the Deployment's allows no acting id.
    let acting = owner.for_acting();
    Ok(PodRow {
        incident,
        live,
        pod,
        owner: acting,
        rollout: rollout.filter(|_| acting.is_some()),
        pre,
    })
}

fn run(
    incident: &Incident,
    live: &Observations,
    guards: &Guards,
    pre: &mut Preconditions,
) -> Result<Outcome, Stop> {
    use Detection as D;
    let outcome = match incident.detection {
        D::D001 => pod_row(incident, live, guards, pre)?.d001().into(),
        D::D002 => pod_row(incident, live, guards, pre)?.d002().into(),
        D::D003 => pod_row(incident, live, guards, pre)?.d003().into(),
        D::D004 => pod_row(incident, live, guards, pre)?.d004().into(),
        D::D005 => pod_row(incident, live, guards, pre)?.d005().into(),
        D::D006 | D::D007 => pod_row(incident, live, guards, pre)?.pod_events().into(),
        D::D008 => {
            let job = check::job(incident, live)?;
            check::budget(guards.budget)?;
            rows::d008(incident, job).into()
        }
        D::D009 => pod_row(incident, live, guards, pre)?.d009().into(),
        D::D010 => pod_row(incident, live, guards, pre)?.d010().into(),
        D::D011 => {
            let replica_set = check::replica_failure(incident, live)?;
            check::budget(guards.budget)?;
            rows::d011(incident, replica_set).into()
        }
        D::D012 => {
            let claim = check::claim(incident, live, pre)?;
            check::budget(guards.budget)?;
            rows::d012(incident, claim).into()
        }
        D::D013 => {
            let autoscaler = check::autoscaler(incident, live, pre)?;
            check::budget(guards.budget)?;
            rows::d013(incident, autoscaler).into()
        }
        D::D014 => {
            let deployment = check::deployment(incident, live)?;
            let rollout = after_change(incident, Some(rules::rollout(live, deployment)))?;
            check::budget(guards.budget)?;
            rows::d014(incident, live, deployment, rollout, pre).into()
        }
    };
    Ok(outcome)
}
