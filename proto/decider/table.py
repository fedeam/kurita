"""Rules table prototype for the decider measurement.

Implements the catalog of an earlier draft of ADR 0006 ("Propose from a closed, typed catalog
checked again on live objects"), not the merged ADR, over the case schema used by the measurement
(`hint` = what kausa reported, `live` = what was read again). Point and rule numbers below are the
draft's; docs/research/2026-11-24-decider-measurement.md describes it. Standard library only;
reads no file and no network.

Order of evaluation, the same for every detection:

1. Target (point 5): the object is gone or has another UID -> `none{target-replaced}`.
2. Changed since detection (point 5, row D014): the incident's Deployment has a newer revision
   than the detection (by revision number when the hint has one, otherwise because the current
   revision became current after the incident was emitted) ->
   `needs-human{changed-since-detection}`.
3. Live check (point 4, column "Live check"): the failure is seen again -> go on; another failure
   is seen instead -> `needs-human{live-differs}`; nothing is seen -> `none{not-reproduced}`.
4. Catalog row (point 4): the candidates in order; the first whose preconditions hold is the
   decision, the others that hold follow it.
5. Proposal budget (point 9): a proposal for the same fingerprint is recent and the decision would
   be proposed (an acting id or `inspect`) -> `needs-human{budget}`.
"""

# Rollout states of R2 (ADR 0006, point 4).
PROGRESSING_TRUE = ("NewReplicaSetCreated", "FoundNewReplicaSet", "ReplicaSetUpdated")
DEADLINE = "ProgressDeadlineExceeded"

# Signals per detection, as kausa defines them (kausa docs/reference/rules.md).
PULL_WAITING = ("ErrImagePull", "ImagePullBackOff", "InvalidImageName", "ErrImageNeverPull")
CREATE_WAITING = ("CreateContainerConfigError", "CreateContainerError", "RunContainerError")
SCHEDULING_FAILED = ("Unschedulable", "SchedulerError")
METRIC_REASONS = (
    "FailedGetResourceMetric",
    "FailedGetContainerResourceMetric",
    "FailedGetPodsMetric",
    "FailedGetObjectMetric",
    "FailedGetExternalMetric",
)
# Waiting reasons that are not a failure by themselves (a Pod being set up).
SETUP_WAITING = (None, "ContainerCreating", "PodInitializing")

EVICTION_MIN_AGE_SECONDS = 600  # E3: kausa's 10-minute window.
EVICTION_MAX_PODS = 20  # E4.

# Detections whose failure is a container or Pod state, so that another one can be told apart.
STATE_DETECTIONS = ("D001", "D002", "D003", "D004", "D005", "D009")


def _a(action, **params):
    return {"action": action, "params": params}


def _none(reason):
    return _a("none", reason=reason)


def _human(reason, **extra):
    return _a("needs-human", reason=reason, **extra)


def _inspect(what):
    return _a("inspect", what=what)


# ---------------------------------------------------------------------------------------------
# Signals on live Pods
# ---------------------------------------------------------------------------------------------


def _container_signal(pod, c):
    """The detection a container shows now, by kausa's rules, or None."""
    waiting = c.get("waiting_reason")
    last = c.get("last_terminated_reason")
    term = c.get("terminated_reason")
    restarts = c.get("restart_count") or 0
    failed_pod = pod.get("phase") == "Failed"
    if waiting == "CrashLoopBackOff" and not failed_pod:
        if last == "OOMKilled":
            return "D003"
        if last == "StartError":
            return "D004"
        return "D001"
    if waiting in PULL_WAITING:
        return "D002"
    if waiting in CREATE_WAITING:
        return "D004"
    if term == "OOMKilled" and restarts == 0:
        return "D003"
    if term is not None and term != "Completed" and restarts >= 1 and not failed_pod:
        if term == "OOMKilled":
            return "D003"
        if term == "StartError":
            return "D004"
        return "D001"
    return None


def _pod_signals(pod):
    """Every state detection a Pod shows now."""
    out = set()
    if pod.get("phase") == "Failed" and pod.get("reason") == "Evicted":
        out.add("D009")
    sched = pod.get("scheduled") or {}
    if (
        pod.get("phase") == "Pending"
        and sched.get("status") == "False"
        and sched.get("reason") in SCHEDULING_FAILED
    ):
        out.add("D005")
    for c in pod.get("containers") or []:
        s = _container_signal(pod, c)
        if s:
            out.add(s)
    return out


def _pending_in_setup(pod):
    """A scheduled Pod still Pending whose containers wait only to be set up (D007, D010)."""
    sched = pod.get("scheduled") or {}
    if pod.get("phase") != "Pending" or sched.get("status") != "True":
        return False
    return all(c.get("waiting_reason") in SETUP_WAITING for c in pod.get("containers") or [])


def _probe_failing(c):
    """A container not ready now that has a probe (D006: restarts and readiness, now)."""
    probes = c.get("probes") or {}
    return (not c.get("ready")) and any(probes.get(k) for k in ("liveness", "readiness", "startup"))


def _shows(detection, pod):
    if detection in STATE_DETECTIONS:
        return detection in _pod_signals(pod)
    if detection in ("D007", "D010"):
        return _pending_in_setup(pod)
    if detection == "D006":
        return pod.get("phase") == "Running" and any(
            _probe_failing(c) for c in pod.get("containers") or []
        )
    return False


def _containers_with(detection, pods, hint_container):
    """(pod, container) pairs that show a state detection; the hint's container first."""
    pairs = []
    for p in pods:
        for c in p.get("containers") or []:
            if _container_signal(p, c) == detection:
                pairs.append((p, c))
    pairs.sort(key=lambda pc: 0 if pc[1].get("name") == hint_container else 1)
    return pairs


# ---------------------------------------------------------------------------------------------
# Rollout preconditions R1 to R5
# ---------------------------------------------------------------------------------------------


def _cond(d, name):
    return d.get(name) or {}


def _r1(d):
    return (not d.get("paused")) and d.get("observed_generation", 0) >= d.get("generation", 0)


def _current_available(pods):
    """Available Pods of the newest ReplicaSet, approximated by ready Pods of revision `current`."""
    n = 0
    for p in pods:
        if p.get("revision") != "current" or p.get("phase") != "Running":
            continue
        cs = p.get("containers") or []
        if cs and all(c.get("ready") for c in cs):
            n += 1
    return n


def _r2(d, pods, detection, pod_detection, false_form_only=False):
    prog = _cond(d, "progressing")
    in_progress = prog.get("status") == "True" and prog.get("reason") in PROGRESSING_TRUE
    stalled = prog.get("status") == "False" and prog.get("reason") == DEADLINE
    if false_form_only:
        state_ok = stalled
    else:
        state_ok = in_progress or stalled
    if not state_ok:
        return False
    if _current_available(pods) != 0:
        return False
    if pod_detection:
        return any(p.get("revision") == "current" and _shows(detection, p) for p in pods)
    return True


def _r3(d):
    # The schema gives the current ReplicaSet as the Deployment's own revision; its owner UID is
    # not in the schema, so R3 holds whenever a current ReplicaSet is named.
    return bool(d.get("current_replicaset")) and d.get("revision") is not None


def _r4(d):
    return d.get("previous_revision") is not None and (d.get("previous_replicaset_ready") or 0) >= 1


def _r5(d):
    return d.get("template_diff") == ["image"] and d.get("image_repository_same") is True


def _undo(hint, d):
    """The rollout-undo candidate, or None when there is no revision to go back to."""
    if d.get("previous_revision") is None or not d.get("template_diff"):
        return None
    return _a(
        "rollout-undo",
        deployment={"namespace": hint["namespace"], "name": d["name"]},
        from_revision=d["revision"],
        to_revision=d["previous_revision"],
        differs=sorted(d["template_diff"]),
    )


def _rollout_r(hint, live, pod_detection):
    """R (R1 to R3) for a Pod detection of a Deployment; returns the Deployment or None."""
    d = live.get("deployment")
    if hint.get("owner") != "Deployment" or not d:
        return None
    pods = live.get("pods") or []
    if _r1(d) and _r2(d, pods, hint["detection"], pod_detection) and _r3(d):
        return d
    return None


# ---------------------------------------------------------------------------------------------
# Guards of point 5
# ---------------------------------------------------------------------------------------------


def _changed_since_detection(hint, live):
    d = live.get("deployment")
    if hint.get("owner") != "Deployment" or not d:
        return False
    if hint.get("revision") is not None:
        # The hint carries the revision (D014): compare revisions, not clocks.
        return d.get("revision", 0) > hint["revision"]
    # Otherwise: the current revision became current after kausa emitted the incident.
    changed = d.get("revision_changed_seconds_ago")
    return changed is not None and changed < hint.get("detected_seconds_ago", 0)


def _live_check(hint, live):
    """'seen', 'differs', 'not-seen' or 'unconfirmable' for the hint's detection."""
    det = hint["detection"]
    pods = live.get("pods") or []
    if det in STATE_DETECTIONS or det in ("D006", "D007", "D010"):
        if any(_shows(det, p) for p in pods):
            return "seen"
        others = set()
        for p in pods:
            others |= _pod_signals(p)
        others.discard(det)
        return "differs" if others else "not-seen"
    if det == "D008":
        job = live.get("job")
        if not job:
            return "unconfirmable" if hint.get("owner") == "CronJob" else "not-seen"
        failed = job.get("failed") or {}
        return "seen" if failed.get("status") == "True" else "not-seen"
    if det == "D011":
        if hint.get("owner") != "Deployment":
            return "unconfirmable"
        d = live.get("deployment")
        if not d:
            return "unconfirmable"
        rf = _cond(d, "replica_failure")
        return "seen" if rf.get("status") == "True" else "not-seen"
    if det == "D012":
        claim = live.get("claim")
        if not claim:
            return "unconfirmable"
        return "seen" if claim.get("phase") == "Pending" else "not-seen"
    if det == "D013":
        hpa = live.get("autoscaler")
        if not hpa:
            return "unconfirmable"
        sa = hpa.get("scaling_active") or {}
        ab = hpa.get("able_to_scale") or {}
        if sa.get("status") == "False" and sa.get("reason") in METRIC_REASONS:
            return "seen"
        if ab.get("status") == "False" and ab.get("reason") == "FailedGetScale":
            return "seen"
        return "not-seen"
    if det == "D014":
        d = live.get("deployment")
        if not d:
            return "unreadable"
        prog = _cond(d, "progressing")
        stalled = prog.get("status") == "False" and prog.get("reason") == DEADLINE
        return "seen" if stalled and _r1(d) else "not-seen"
    return "not-seen"


# ---------------------------------------------------------------------------------------------
# Catalog rows (point 4)
# ---------------------------------------------------------------------------------------------


def _row_undo_first(hint, live, rest):
    """D002 to D005: rollout-undo (proposed) if R, then the row's own candidates."""
    out = []
    d = _rollout_r(hint, live, pod_detection=True)
    if d:
        u = _undo(hint, d)
        if u:
            out.append(u)
    return out + rest


def _row_d001(hint, live):
    out = []
    d = _rollout_r(hint, live, pod_detection=True)
    if d:
        u = _undo(hint, d)  # R4 and R5 hold: execution candidate; otherwise proposed only.
        if u:
            out.append(u)
    out.append(_inspect("previous-logs"))
    return out


def _row_d002(hint, live):
    rest = []
    for _, c in _containers_with("D002", live.get("pods") or [], hint.get("container")):
        if c.get("waiting_reason") == "ErrImageNeverPull" and c.get("image_pull_policy") == "Never":
            rest.append(
                _a("set-image-pull-policy", container=c["name"], **{"from": "Never", "to": "IfNotPresent"})
            )
            break
    rest.append(_inspect("pod-events"))
    return _row_undo_first(hint, live, rest)


def _row_d003(hint, live):
    rest = []
    for _, c in _containers_with("D003", live.get("pods") or [], hint.get("container")):
        oom = c.get("last_terminated_reason") == "OOMKilled" or c.get("terminated_reason") == "OOMKilled"
        if oom and c.get("memory_limit"):
            rest.append(_a("raise-memory-limit", container=c["name"], **{"from": c["memory_limit"]}))
            break
    rest.append(_inspect("node"))
    return _row_undo_first(hint, live, rest)


def _row_d006(hint, live):
    out = []
    for p in live.get("pods") or []:
        if p.get("phase") != "Running":
            continue
        for c in p.get("containers") or []:
            probes = c.get("probes") or {}
            restarted = (c.get("restart_count") or 0) >= 1
            if c.get("ready") or not restarted:
                continue
            # A container never ready with a startup probe fails at startup (liveness does not run
            # before the startup probe succeeds); otherwise the liveness probe restarts it.
            if probes.get("startup") and not c.get("ready_ever"):
                probe = "startup"
            elif probes.get("liveness"):
                probe = "liveness"
            elif probes.get("startup"):
                probe = "startup"
            else:
                continue
            out.append(_a("tune-probe", container=c["name"], probe=probe, **{"from": dict(probes[probe])}))
            break
        if out:
            break
    out.append(_inspect("pod-events"))
    return out


def _row_d009(hint, live):
    pods = live.get("pods") or []
    d = live.get("deployment")
    evicted = [p for p in pods if p.get("phase") == "Failed" and p.get("reason") == "Evicted"]
    out = []
    # E2: the Pod's controller is a ReplicaSet of the incident's Deployment.
    if hint.get("owner") == "Deployment" and d:
        e2 = [p for p in evicted if p.get("owner_kind") == "ReplicaSet" and p.get("owner_name")]
        # E3: never the most recently failed, none younger than kausa's window.
        if e2:
            newest = min(e2, key=lambda p: (p.get("failed_seconds_ago") or 0, p["name"]))
            eligible = [
                p
                for p in e2
                if p is not newest and (p.get("failed_seconds_ago") or 0) >= EVICTION_MIN_AGE_SECONDS
            ]
            groups = {}
            for p in eligible:
                groups.setdefault(p["owner_name"], []).append(p)
            for owner in sorted(groups, key=lambda o: (-len(groups[o]), o)):
                chosen = sorted(groups[owner], key=lambda p: (-(p.get("failed_seconds_ago") or 0), p["name"]))
                out.append(
                    _a(
                        "delete-evicted-pods",
                        owner={"namespace": hint["namespace"], "name": owner},
                        pods=[p["name"] for p in chosen[:EVICTION_MAX_PODS]],  # E4
                    )
                )
    out.append(_human("no-safe-action"))
    return out


def _row_d014(hint, live):
    d = live["deployment"]
    pods = live.get("pods") or []
    failed = []
    if not _r2(d, pods, "D014", pod_detection=False, false_form_only=True):
        failed.append("R2")
    if not _r3(d):
        failed.append("R3")
    u = _undo(hint, d)
    if u is None:
        failed.append("R4")
    if failed:
        return [_human("precondition-failed", preconditions=failed)]
    return [u]  # R4 and R5 hold: execution candidate; otherwise proposed only.


ROWS = {
    "D001": _row_d001,
    "D002": _row_d002,
    "D003": _row_d003,
    "D004": lambda h, l: _row_undo_first(h, l, [_inspect("pod-events")]),
    "D005": lambda h, l: _row_undo_first(h, l, [_inspect("pod-events")]),
    "D006": _row_d006,
    "D007": lambda h, l: [_inspect("pod-events")],
    "D008": lambda h, l: [_inspect("previous-logs")],
    "D009": _row_d009,
    "D010": lambda h, l: [_inspect("node")],
    "D011": lambda h, l: [_inspect("quota")],
    "D012": lambda h, l: [_inspect("storage-class")],
    "D013": lambda h, l: [_inspect("metrics-api")],
    "D014": _row_d014,
}


def _dedupe(items):
    seen = []
    for it in items:
        if it not in seen:
            seen.append(it)
    return seen


def candidates(hint: dict, live: dict) -> list[dict]:
    """Ordered list of {"action": <id>, "params": {...}}. The first is the table's decision.
    The rest are the other actions of that detection's closed list that pass the guards."""
    target = live.get("target") or {}
    if not target.get("exists") or target.get("replaced"):
        return [_none("target-replaced")]

    row = ROWS.get(hint.get("detection"))
    if row is None:
        return [_none("no-candidate")]

    if _changed_since_detection(hint, live):
        return [_human("changed-since-detection")]

    check = _live_check(hint, live)
    if check == "not-seen":
        return [_none("not-reproduced")]
    if check == "differs":
        return [_human("live-differs")]
    if check == "unconfirmable":
        return [_human("unconfirmable")]
    if check == "unreadable":
        return [_human("unreadable")]

    out = _dedupe(row(hint, live)) or [_none("no-candidate")]

    if live.get("recent_proposal_for_fingerprint") and out[0]["action"] not in ("none", "needs-human"):
        return [_human("budget")]
    return out
