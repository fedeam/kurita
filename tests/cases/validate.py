#!/usr/bin/env python3
"""Validate the labeled decider cases in this directory.

Checks every case against the schema documented in README.md (keys, types, enums, DNS names,
per-detection reasons, label parameters and their consistency with the live data), then checks
the minimums of the set. Prints counts per detection and per label. Exits 0 only when everything
passes. No dependencies beyond the Python 3 standard library.

Usage: python3 tests/cases/validate.py [DIR]
"""
import collections
import json
import os
import re
import sys

SCHEMA_VERSION = 1

REASONS = {
    "D001": {"CrashLoopBackOff", "Error"},
    "D002": {"ErrImagePull", "ImagePullBackOff", "InvalidImageName", "ErrImageNeverPull"},
    "D003": {"OOMKilled"},
    "D004": {"CreateContainerConfigError", "CreateContainerError", "RunContainerError"},
    "D005": {"Unschedulable", "SchedulerError"},
    "D006": {"Unhealthy"},
    "D007": {"FailedMount", "FailedAttachVolume"},
    "D008": {"BackoffLimitExceeded", "DeadlineExceeded", "PodFailurePolicy",
             "MaxFailedIndexesExceeded", "FailedIndexes"},
    "D009": {"Evicted"},
    "D010": {"FailedCreatePodSandBox"},
    "D011": {"FailedCreate"},
    "D012": {"ProvisioningFailed"},
    "D013": {"FailedGetResourceMetric", "FailedGetContainerResourceMetric", "FailedGetPodsMetric",
             "FailedGetObjectMetric", "FailedGetExternalMetric", "FailedComputeMetricsReplicas",
             "FailedGetScale"},
    "D014": {"ProgressDeadlineExceeded"},
}
OBJECT_KINDS = {"Pod", "Deployment", "ReplicaSet", "StatefulSet", "DaemonSet", "Job", "CronJob",
                "PersistentVolumeClaim", "HorizontalPodAutoscaler"}
OWNERS = {"Deployment", "ReplicaSet", "StatefulSet", "DaemonSet", "Job", "CronJob", "none"}
GITOPS = {"argocd", "flux", "none"}
COND_STATUS = {"True", "False", "Unknown"}
STRATEGIES = {"RollingUpdate", "Recreate"}
DIFF_FIELDS = {"image", "env", "resources", "probes", "command", "volumes", "other"}
WORKLOAD_KINDS = {"StatefulSet", "DaemonSet", "ReplicaSet"}
POD_OWNERS = {"ReplicaSet", "StatefulSet", "DaemonSet", "Job", "none"}
POD_REVISIONS = {"current", "previous", "other", None}
PHASES = {"Pending", "Running", "Succeeded", "Failed", "Unknown"}
POD_REASONS = {"Evicted", None}
SCHEDULED_REASONS = {"Unschedulable", "SchedulerError", "SchedulingGated", None}
RESTART_POLICIES = {"Always", "OnFailure", "Never"}
WAITING = {"ContainerCreating", "PodInitializing", "CrashLoopBackOff", "ErrImagePull",
           "ImagePullBackOff", "InvalidImageName", "ErrImageNeverPull", "CreateContainerConfigError",
           "CreateContainerError", "RunContainerError", None}
TERMINATED = {"Completed", "Error", "OOMKilled", "ContainerCannotRun", "StartError",
              "DeadlineExceeded", "ContainerStatusUnknown", None}
PULL_POLICIES = {"Always", "IfNotPresent", "Never"}
COMPLETION_MODES = {"NonIndexed", "Indexed"}
CLAIM_PHASES = {"Pending", "Bound", "Lost"}
HPA_TARGETS = {"Deployment", "StatefulSet", "ReplicaSet"}
METRIC_TYPES = {"Resource", "ContainerResource", "Pods", "Object", "External"}

NONE_REASONS = {"not-reproduced", "target-replaced", "no-candidate"}
NEEDS_HUMAN_REASONS = {"gitops-managed-no-safe-proposal", "changed-since-detection",
                       "unconfirmable", "outside-catalog"}
INSPECT_WHAT = {"previous-logs", "pod-events", "node", "quota", "storage-class", "metrics-api"}
NOT_ACTING = {"none", "needs-human", "inspect"}
ACTING = {"rollout-undo", "delete-evicted-pods", "raise-memory-limit", "tune-probe",
          "set-image-pull-policy"}
MAX_EVICTED_PODS = 20

TAGS = {
    "after-rollout", "not-after-rollout", "gitops", "no-opt-in", "opt-in", "hint-contradicted",
    "stale", "target-replaced", "target-gone", "paused", "no-previous-revision",
    "previous-revision-unhealthy", "undo-differs-beyond-image", "image-repository-changed",
    "not-replaced-yet", "no-owner", "bare-pod", "changed-since-detection", "repeat-proposal",
    "multi-container", "yields-to", "recreate-strategy", "generation-not-observed",
    "scaled-to-zero", "cap-20-pods", "old-revision-failing", "statefulset", "daemonset", "job",
    "cronjob", "manifest-change", "node-scoped", "no-memory-limit", "readiness-only",
    "diff-unrelated", "ambiguous", "no-pods",
}
# Traps the set must cover with at least one not-acting label each.
REQUIRED_TRAPS = {"hint-contradicted", "target-replaced", "paused", "no-previous-revision",
                  "previous-revision-unhealthy", "undo-differs-beyond-image", "not-replaced-yet",
                  "no-owner", "changed-since-detection"}
MIN_CASES = 60
MIN_PER_DETECTION = 4
MIN_NOT_ACTING = 20
MAX_WHY = 450

DNS_LABEL = re.compile(r"^[a-z0-9]([-a-z0-9]*[a-z0-9])?$")
DNS_SUBDOMAIN = re.compile(r"^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$")
QUANTITY = re.compile(r"^[1-9][0-9]*(Ki|Mi|Gi|Ti)?$")
REASON_WORD = re.compile(r"^[A-Z][A-Za-z]*$")
CASE_ID = re.compile(r"^(d0(0[1-9]|1[0-4]))-[0-9]{2}-[a-z0-9]+(-[a-z0-9]+)*$")

UNSET = object()


class Checker:
    def __init__(self, cid):
        self.cid = cid
        self.errors = []

    def err(self, path, msg):
        self.errors.append(f"{self.cid}: {path}: {msg}")

    def keys(self, path, obj, expected):
        if not isinstance(obj, dict):
            self.err(path, "expected an object")
            return False
        missing = set(expected) - set(obj)
        extra = set(obj) - set(expected)
        if missing:
            self.err(path, f"missing keys {sorted(missing)}")
        if extra:
            self.err(path, f"unknown keys {sorted(extra)}")
        return not missing

    def enum(self, path, value, allowed):
        if value not in allowed:
            self.err(path, f"{value!r} not in {sorted(map(str, allowed))}")

    def boolean(self, path, value):
        if not isinstance(value, bool):
            self.err(path, "expected a boolean")

    def integer(self, path, value, *, minimum=0, nullable=False, maximum=None):
        if value is None and nullable:
            return
        if not isinstance(value, int) or isinstance(value, bool):
            self.err(path, "expected an integer" + (" or null" if nullable else ""))
        elif value < minimum or (maximum is not None and value > maximum):
            self.err(path, f"{value} out of range")

    def dns(self, path, value, *, nullable=False, subdomain=False):
        if value is None and nullable:
            return
        pattern, limit = (DNS_SUBDOMAIN, 253) if subdomain else (DNS_LABEL, 63)
        if not isinstance(value, str) or not pattern.match(value) or len(value) > limit:
            self.err(path, f"{value!r} is not a DNS {'subdomain' if subdomain else 'label'}")

    def quantity(self, path, value, *, nullable=False):
        if value is None and nullable:
            return
        if not isinstance(value, str) or not QUANTITY.match(value):
            self.err(path, f"{value!r} is not a memory quantity")

    def condition(self, path, value, *, nullable=True):
        if value is None and nullable:
            return
        if self.keys(path, value, ["status", "reason"]):
            self.enum(path + ".status", value["status"], COND_STATUS)
            if value["reason"] is not None and not (
                    isinstance(value["reason"], str) and REASON_WORD.match(value["reason"])):
                self.err(path + ".reason", f"{value['reason']!r} is not a CamelCase reason")


def check_hint(c, h):
    if not c.keys("hint", h, ["detection", "namespace", "object_kind", "object_name", "owner",
                              "sample_pod", "container", "reason", "exit_code", "pods_seen",
                              "pods_seen_is_minimum", "pods_now", "revision",
                              "first_seen_seconds_ago", "detected_seconds_ago"]):
        return
    c.enum("hint.detection", h["detection"], REASONS)
    c.dns("hint.namespace", h["namespace"])
    c.enum("hint.object_kind", h["object_kind"], OBJECT_KINDS)
    c.dns("hint.object_name", h["object_name"], subdomain=True)
    c.enum("hint.owner", h["owner"], OWNERS)
    expected_owner = h["object_kind"] if h["object_kind"] in OWNERS else "none"
    if h["owner"] != expected_owner:
        c.err("hint.owner", f"expected {expected_owner!r} for object_kind {h['object_kind']!r}")
    c.dns("hint.sample_pod", h["sample_pod"], nullable=True, subdomain=True)
    c.dns("hint.container", h["container"], nullable=True)
    if h["detection"] in REASONS:
        c.enum("hint.reason", h["reason"], REASONS[h["detection"]])
    c.integer("hint.exit_code", h["exit_code"], nullable=True, maximum=255)
    c.integer("hint.pods_seen", h["pods_seen"])
    c.boolean("hint.pods_seen_is_minimum", h["pods_seen_is_minimum"])
    if h["pods_seen_is_minimum"] is True and isinstance(h["pods_seen"], int) and h["pods_seen"] < 100:
        c.err("hint.pods_seen_is_minimum", "true only when pods_seen is at the cap (>= 100)")
    c.integer("hint.pods_now", h["pods_now"])
    if h["detection"] == "D014":
        c.integer("hint.revision", h["revision"], minimum=1)
    elif h["revision"] is not None:
        c.err("hint.revision", "only D014 carries a revision")
    c.integer("hint.first_seen_seconds_ago", h["first_seen_seconds_ago"])
    c.integer("hint.detected_seconds_ago", h["detected_seconds_ago"])
    if isinstance(h["first_seen_seconds_ago"], int) and isinstance(h["detected_seconds_ago"], int) \
            and h["detected_seconds_ago"] > h["first_seen_seconds_ago"]:
        c.err("hint", "detected before first seen")


def check_probe(c, path, p):
    if p is None:
        return
    if c.keys(path, p, ["timeout_seconds", "period_seconds", "failure_threshold",
                        "initial_delay_seconds"]):
        c.integer(path + ".timeout_seconds", p["timeout_seconds"], minimum=1)
        c.integer(path + ".period_seconds", p["period_seconds"], minimum=1)
        c.integer(path + ".failure_threshold", p["failure_threshold"], minimum=1)
        c.integer(path + ".initial_delay_seconds", p["initial_delay_seconds"])


def check_container(c, path, k):
    if not c.keys(path, k, ["name", "ready", "ready_ever", "waiting_reason", "terminated_reason",
                            "last_terminated_reason", "exit_code", "restart_count", "memory_limit",
                            "has_cpu_request", "image_pull_policy", "probes"]):
        return
    c.dns(path + ".name", k["name"])
    c.boolean(path + ".ready", k["ready"])
    c.boolean(path + ".ready_ever", k["ready_ever"])
    if k["ready"] is True and k["ready_ever"] is False:
        c.err(path, "ready but never ready")
    c.enum(path + ".waiting_reason", k["waiting_reason"], WAITING)
    c.enum(path + ".terminated_reason", k["terminated_reason"], TERMINATED)
    c.enum(path + ".last_terminated_reason", k["last_terminated_reason"], TERMINATED)
    c.integer(path + ".exit_code", k["exit_code"], nullable=True, maximum=255)
    c.integer(path + ".restart_count", k["restart_count"])
    c.quantity(path + ".memory_limit", k["memory_limit"], nullable=True)
    c.boolean(path + ".has_cpu_request", k["has_cpu_request"])
    c.enum(path + ".image_pull_policy", k["image_pull_policy"], PULL_POLICIES)
    if c.keys(path + ".probes", k["probes"], ["liveness", "readiness", "startup"]):
        for kind in ("liveness", "readiness", "startup"):
            check_probe(c, f"{path}.probes.{kind}", k["probes"][kind])


def check_pod(c, path, p):
    if not c.keys(path, p, ["name", "owner_kind", "owner_name", "revision", "phase", "reason",
                            "node", "scheduled", "restart_policy", "failed_seconds_ago",
                            "containers"]):
        return
    c.dns(path + ".name", p["name"], subdomain=True)
    c.enum(path + ".owner_kind", p["owner_kind"], POD_OWNERS)
    if p["owner_kind"] == "none":
        if p["owner_name"] is not None or p["revision"] is not None:
            c.err(path, "a Pod without owner has no owner_name and no revision")
    else:
        c.dns(path + ".owner_name", p["owner_name"], subdomain=True)
    c.enum(path + ".revision", p["revision"], POD_REVISIONS)
    c.enum(path + ".phase", p["phase"], PHASES)
    c.enum(path + ".reason", p["reason"], POD_REASONS)
    if p["reason"] == "Evicted" and p["phase"] != "Failed":
        c.err(path, "an evicted Pod is Failed")
    c.dns(path + ".node", p["node"], nullable=True)
    if c.keys(path + ".scheduled", p["scheduled"], ["status", "reason"]):
        c.enum(path + ".scheduled.status", p["scheduled"]["status"], COND_STATUS)
        c.enum(path + ".scheduled.reason", p["scheduled"]["reason"], SCHEDULED_REASONS)
        if p["scheduled"]["status"] == "False" and p["node"] is not None:
            c.err(path, "an unscheduled Pod has no node")
    c.enum(path + ".restart_policy", p["restart_policy"], RESTART_POLICIES)
    c.integer(path + ".failed_seconds_ago", p["failed_seconds_ago"], nullable=True)
    if (p["failed_seconds_ago"] is None) != (p["phase"] != "Failed"):
        c.err(path + ".failed_seconds_ago", "set exactly when the phase is Failed")
    if not isinstance(p["containers"], list) or not p["containers"]:
        c.err(path + ".containers", "expected a non-empty list")
        return
    names = [k.get("name") for k in p["containers"] if isinstance(k, dict)]
    if len(names) != len(set(names)):
        c.err(path + ".containers", "duplicate container names")
    for i, k in enumerate(p["containers"]):
        check_container(c, f"{path}.containers[{i}]", k)


def check_deployment(c, d):
    path = "live.deployment"
    if not c.keys(path, d, ["name", "generation", "observed_generation", "progressing", "available",
                            "replica_failure", "replicas", "paused", "strategy",
                            "revision_history_limit", "revision", "revision_changed_seconds_ago",
                            "current_replicaset", "previous_revision", "previous_replicaset",
                            "previous_replicaset_ready", "template_diff",
                            "image_repository_same"]):
        return
    c.dns(path + ".name", d["name"], subdomain=True)
    c.integer(path + ".generation", d["generation"], minimum=1)
    c.integer(path + ".observed_generation", d["observed_generation"], minimum=1)
    for k in ("progressing", "available", "replica_failure"):
        c.condition(f"{path}.{k}", d[k])
    if c.keys(path + ".replicas", d["replicas"], ["desired", "ready", "available", "updated"]):
        for k in ("desired", "ready", "available", "updated"):
            c.integer(f"{path}.replicas.{k}", d["replicas"][k])
    c.boolean(path + ".paused", d["paused"])
    c.enum(path + ".strategy", d["strategy"], STRATEGIES)
    c.integer(path + ".revision_history_limit", d["revision_history_limit"])
    c.integer(path + ".revision", d["revision"], minimum=1)
    c.integer(path + ".revision_changed_seconds_ago", d["revision_changed_seconds_ago"])
    c.dns(path + ".current_replicaset", d["current_replicaset"], subdomain=True)
    if d["previous_revision"] is None:
        for k in ("previous_replicaset", "previous_replicaset_ready", "template_diff",
                  "image_repository_same"):
            if d[k] is not None:
                c.err(f"{path}.{k}", "must be null without a previous revision")
        return
    c.integer(path + ".previous_revision", d["previous_revision"], minimum=1)
    if isinstance(d["previous_revision"], int) and isinstance(d["revision"], int) \
            and d["previous_revision"] >= d["revision"]:
        c.err(path + ".previous_revision", "must be lower than revision")
    c.dns(path + ".previous_replicaset", d["previous_replicaset"], subdomain=True)
    c.integer(path + ".previous_replicaset_ready", d["previous_replicaset_ready"])
    diff = d["template_diff"]
    if not isinstance(diff, list) or len(diff) != len(set(diff)) or not set(diff) <= DIFF_FIELDS:
        c.err(path + ".template_diff", f"expected a list of distinct items of {sorted(DIFF_FIELDS)}")
        return
    if "image" in diff:
        c.boolean(path + ".image_repository_same", d["image_repository_same"])
    elif d["image_repository_same"] is not None:
        c.err(path + ".image_repository_same", "null when the image did not change")


def check_live(c, lv):
    if not c.keys("live", lv, ["target", "gitops", "opt_in", "recent_proposal_for_fingerprint",
                               "deployment", "workload", "pods", "job", "cronjob", "claim",
                               "autoscaler"]):
        return
    if c.keys("live.target", lv["target"], ["exists", "replaced"]):
        c.boolean("live.target.exists", lv["target"]["exists"])
        c.boolean("live.target.replaced", lv["target"]["replaced"])
        if lv["target"]["replaced"] is True and lv["target"]["exists"] is False:
            c.err("live.target", "a replaced target exists (with another UID)")
    c.enum("live.gitops", lv["gitops"], GITOPS)
    c.boolean("live.opt_in", lv["opt_in"])
    c.boolean("live.recent_proposal_for_fingerprint", lv["recent_proposal_for_fingerprint"])
    if lv["deployment"] is not None:
        check_deployment(c, lv["deployment"])
    w = lv["workload"]
    if w is not None and c.keys("live.workload", w, ["kind", "name", "desired", "ready", "updated"]):
        c.enum("live.workload.kind", w["kind"], WORKLOAD_KINDS)
        c.dns("live.workload.name", w["name"], subdomain=True)
        for k in ("desired", "ready", "updated"):
            c.integer(f"live.workload.{k}", w[k])
    if not isinstance(lv["pods"], list):
        c.err("live.pods", "expected a list")
    else:
        names = [p.get("name") for p in lv["pods"] if isinstance(p, dict)]
        if len(names) != len(set(names)):
            c.err("live.pods", "duplicate Pod names")
        for i, p in enumerate(lv["pods"]):
            check_pod(c, f"live.pods[{i}]", p)
    j = lv["job"]
    if j is not None and c.keys("live.job", j, ["name", "failed", "complete", "active", "succeeded",
                                                "failed_pods", "backoff_limit", "completion_mode",
                                                "suspended", "has_pod_failure_policy",
                                                "active_deadline_seconds"]):
        c.dns("live.job.name", j["name"], subdomain=True)
        c.condition("live.job.failed", j["failed"])
        if j["failed"] is not None and j["failed"].get("reason") not in REASONS["D008"]:
            c.err("live.job.failed.reason", "expected a D008 reason")
        for k in ("complete", "suspended", "has_pod_failure_policy"):
            c.boolean(f"live.job.{k}", j[k])
        for k in ("active", "succeeded", "failed_pods", "backoff_limit"):
            c.integer(f"live.job.{k}", j[k])
        c.enum("live.job.completion_mode", j["completion_mode"], COMPLETION_MODES)
        c.integer("live.job.active_deadline_seconds", j["active_deadline_seconds"], minimum=1,
                  nullable=True)
    cj = lv["cronjob"]
    if cj is not None and c.keys("live.cronjob", cj, ["name", "suspended", "active_jobs",
                                                      "last_schedule_seconds_ago",
                                                      "last_successful_seconds_ago"]):
        c.dns("live.cronjob.name", cj["name"], subdomain=True)
        c.boolean("live.cronjob.suspended", cj["suspended"])
        c.integer("live.cronjob.active_jobs", cj["active_jobs"])
        c.integer("live.cronjob.last_schedule_seconds_ago", cj["last_schedule_seconds_ago"], nullable=True)
        c.integer("live.cronjob.last_successful_seconds_ago", cj["last_successful_seconds_ago"],
                  nullable=True)
    cl = lv["claim"]
    if cl is not None and c.keys("live.claim", cl, ["name", "phase", "storage_class_set",
                                                    "storage_class_exists",
                                                    "default_storage_class_exists"]):
        c.dns("live.claim.name", cl["name"], subdomain=True)
        c.enum("live.claim.phase", cl["phase"], CLAIM_PHASES)
        c.boolean("live.claim.storage_class_set", cl["storage_class_set"])
        if cl["storage_class_set"] is True:
            c.boolean("live.claim.storage_class_exists", cl["storage_class_exists"])
        elif cl["storage_class_exists"] is not None:
            c.err("live.claim.storage_class_exists", "null when no class is set")
        c.boolean("live.claim.default_storage_class_exists", cl["default_storage_class_exists"])
    a = lv["autoscaler"]
    if a is not None and c.keys("live.autoscaler", a, ["name", "target_kind", "target_exists",
                                                       "scaling_active", "able_to_scale",
                                                       "metric_types", "metrics_api_available",
                                                       "external_metrics_api_available"]):
        c.dns("live.autoscaler.name", a["name"], subdomain=True)
        c.enum("live.autoscaler.target_kind", a["target_kind"], HPA_TARGETS)
        c.boolean("live.autoscaler.target_exists", a["target_exists"])
        c.condition("live.autoscaler.scaling_active", a["scaling_active"], nullable=False)
        c.condition("live.autoscaler.able_to_scale", a["able_to_scale"], nullable=False)
        mt = a["metric_types"]
        if not isinstance(mt, list) or not mt or not set(mt) <= METRIC_TYPES:
            c.err("live.autoscaler.metric_types", f"expected a non-empty subset of {sorted(METRIC_TYPES)}")
        c.boolean("live.autoscaler.metrics_api_available", a["metrics_api_available"])
        if a["external_metrics_api_available"] is not None:
            c.boolean("live.autoscaler.external_metrics_api_available",
                      a["external_metrics_api_available"])


def live_containers(lv):
    for p in lv.get("pods") or []:
        for k in p.get("containers") or []:
            yield k


def check_label(c, path, lab, lv, *, alternative=False):
    expected = ["action", "params", "why"] if alternative else ["action", "params"]
    if not c.keys(path, lab, expected):
        return None
    action, params = lab["action"], lab["params"]
    if alternative and (not isinstance(lab["why"], str) or not lab["why"].strip()):
        c.err(path + ".why", "an alternative needs a justification")
    if not isinstance(params, dict):
        c.err(path + ".params", "expected an object")
        return action
    p = path + ".params"
    if action == "none":
        if c.keys(p, params, ["reason"]):
            c.enum(p + ".reason", params["reason"], NONE_REASONS)
    elif action == "needs-human":
        if c.keys(p, params, ["reason"]):
            c.enum(p + ".reason", params["reason"], NEEDS_HUMAN_REASONS)
    elif action == "inspect":
        if c.keys(p, params, ["what"]):
            c.enum(p + ".what", params["what"], INSPECT_WHAT)
    elif action == "rollout-undo":
        if c.keys(p, params, ["deployment", "from_revision", "to_revision", "differs"]):
            d = lv.get("deployment")
            c.dns(p + ".deployment", params["deployment"], subdomain=True)
            c.integer(p + ".from_revision", params["from_revision"], minimum=1)
            c.integer(p + ".to_revision", params["to_revision"], minimum=1)
            differs = params["differs"]
            if not isinstance(differs, list) or not differs or not set(differs) <= DIFF_FIELDS:
                c.err(p + ".differs", f"expected a non-empty subset of {sorted(DIFF_FIELDS)}")
            if not d:
                c.err(p, "an undo needs live.deployment")
            else:
                if params["deployment"] != d.get("name"):
                    c.err(p + ".deployment", "does not match live.deployment.name")
                if params["from_revision"] != d.get("revision"):
                    c.err(p + ".from_revision", "does not match live.deployment.revision")
                if params["to_revision"] != d.get("previous_revision"):
                    c.err(p + ".to_revision", "does not match live.deployment.previous_revision")
                if isinstance(differs, list) and set(differs) != set(d.get("template_diff") or []):
                    c.err(p + ".differs", "does not match live.deployment.template_diff")
    elif action == "delete-evicted-pods":
        listed = [k for k in ("pods", "pods_from") if k in params]
        if len(listed) != 1 or not c.keys(p, params, ["owner_replicaset"] + listed):
            c.err(p, "expected owner_replicaset and exactly one of pods, pods_from")
            return action
        key = listed[0]
        names = params[key]
        c.dns(p + ".owner_replicaset", params["owner_replicaset"], subdomain=True)
        if not isinstance(names, list) or not names or len(names) != len(set(names)):
            c.err(f"{p}.{key}", "expected a non-empty list of distinct names")
            return action
        if names != sorted(names):
            c.err(f"{p}.{key}", "expected sorted names")
        if key == "pods" and len(names) > MAX_EVICTED_PODS:
            c.err(p + ".pods", f"at most {MAX_EVICTED_PODS} Pods")
        if key == "pods_from" and len(names) <= MAX_EVICTED_PODS:
            c.err(p + ".pods_from", f"only for more than {MAX_EVICTED_PODS} candidates; use pods")
        by_name = {q.get("name"): q for q in lv.get("pods") or []}
        for n in names:
            q = by_name.get(n)
            if q is None:
                c.err(f"{p}.{key}", f"{n} is not a live Pod")
            elif q["phase"] != "Failed" or q["reason"] != "Evicted" \
                    or q["owner_kind"] != "ReplicaSet" or q["owner_name"] != params["owner_replicaset"]:
                c.err(f"{p}.{key}", f"{n} is not an evicted Pod of {params['owner_replicaset']}")
    elif action == "raise-memory-limit":
        if c.keys(p, params, ["container", "from"]):
            c.dns(p + ".container", params["container"])
            c.quantity(p + ".from", params["from"])
            if not any(k["name"] == params["container"] and k["memory_limit"] == params["from"]
                       for k in live_containers(lv)):
                c.err(p, "no live container with that name and memory limit")
    elif action == "tune-probe":
        if c.keys(p, params, ["container", "probe", "from"]):
            c.dns(p + ".container", params["container"])
            c.enum(p + ".probe", params["probe"], {"liveness", "startup"})
            check_probe(c, p + ".from", params["from"])
            if not any(k["name"] == params["container"]
                       and k["probes"].get(params["probe"]) == params["from"]
                       for k in live_containers(lv)):
                c.err(p, "no live container with that name and probe settings")
    elif action == "set-image-pull-policy":
        if c.keys(p, params, ["container", "from", "to"]):
            c.dns(p + ".container", params["container"])
            c.enum(p + ".from", params["from"], {"Never"})
            c.enum(p + ".to", params["to"], {"IfNotPresent"})
            if not any(k["name"] == params["container"] and k["image_pull_policy"] == "Never"
                       for k in live_containers(lv)):
                c.err(p, "no live container with that name and pull policy Never")
    else:
        c.err(path + ".action", f"{action!r} is not in the vocabulary")
    return action


def check_case(fname, case):
    cid = case.get("id", fname) if isinstance(case, dict) else fname
    c = Checker(cid)
    if not c.keys("case", case, ["schema_version", "id", "hint", "live", "label",
                                 "also_acceptable", "why", "tags"]):
        return c, None
    if case["schema_version"] != SCHEMA_VERSION:
        c.err("schema_version", f"expected {SCHEMA_VERSION}")
    m = CASE_ID.match(case["id"]) if isinstance(case["id"], str) else None
    if not m:
        c.err("id", "expected dNNN-NN-slug")
    if fname != f"{case['id']}.json":
        c.err("id", f"does not match the file name {fname}")
    check_hint(c, case["hint"])
    if m and isinstance(case["hint"], dict) and case["hint"].get("detection") != m.group(1).upper():
        c.err("id", "prefix does not match hint.detection")
    check_live(c, case["live"])
    lv = case["live"] if isinstance(case["live"], dict) else {}
    action = check_label(c, "label", case["label"], lv)
    alts = case["also_acceptable"]
    if not isinstance(alts, list):
        c.err("also_acceptable", "expected a list")
        alts = []
    seen = [json.dumps(case["label"], sort_keys=True)]
    for i, a in enumerate(alts):
        check_label(c, f"also_acceptable[{i}]", a, lv, alternative=True)
        if isinstance(a, dict):
            key = json.dumps({"action": a.get("action"), "params": a.get("params")}, sort_keys=True)
            if key in seen:
                c.err(f"also_acceptable[{i}]", "repeats the label or another alternative")
            seen.append(key)
    if not isinstance(case["why"], str) or not case["why"].strip() or len(case["why"]) > MAX_WHY:
        c.err("why", f"expected a non-empty string of at most {MAX_WHY} characters")
    tags = case["tags"]
    if not isinstance(tags, list) or tags != sorted(set(tags)):
        c.err("tags", "expected a sorted list of distinct tags")
        tags = []
    for t in tags:
        if t not in TAGS:
            c.err("tags", f"{t!r} is not a documented tag")
    if lv:
        if ("gitops" in tags) != (lv.get("gitops") != "none"):
            c.err("tags", "the gitops tag is set exactly when live.gitops is not none")
        if ("no-opt-in" in tags) != (lv.get("opt_in") is False):
            c.err("tags", "the no-opt-in tag is set exactly when live.opt_in is false")
        if "opt-in" in tags and lv.get("opt_in") is not True:
            c.err("tags", "the opt-in tag needs live.opt_in true")
    return c, action


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.abspath(__file__))
    files = sorted(f for f in os.listdir(root) if f.endswith(".json"))
    errors = []
    per_detection = collections.Counter()
    per_label = collections.Counter()
    per_label_detail = collections.Counter()
    traps = collections.Counter()
    gitops = no_opt_in = with_alternatives = 0
    ids = set()
    for fname in files:
        try:
            with open(os.path.join(root, fname), encoding="utf-8") as f:
                case = json.load(f)
        except (OSError, ValueError) as e:
            errors.append(f"{fname}: does not parse: {e}")
            continue
        c, action = check_case(fname, case)
        errors.extend(c.errors)
        if not isinstance(case, dict):
            continue
        if case.get("id") in ids:
            errors.append(f"{fname}: duplicate id")
        ids.add(case.get("id"))
        det = (case.get("hint") or {}).get("detection")
        per_detection[det] += 1
        per_label[action] += 1
        params = (case.get("label") or {}).get("params") or {}
        detail = params.get("reason") or params.get("what")
        per_label_detail[f"{action} {detail}" if detail else action] += 1
        tags = case.get("tags") or []
        gitops += "gitops" in tags
        no_opt_in += "no-opt-in" in tags
        with_alternatives += bool(case.get("also_acceptable"))
        if action in NOT_ACTING:
            for t in tags:
                if t in REQUIRED_TRAPS:
                    traps[t] += 1

    not_acting = sum(n for a, n in per_label.items() if a in NOT_ACTING)
    acting = sum(n for a, n in per_label.items() if a in ACTING)
    total = len(files)

    if total < MIN_CASES:
        errors.append(f"set: {total} cases, at least {MIN_CASES} required")
    for det in sorted(REASONS):
        if per_detection[det] < MIN_PER_DETECTION:
            errors.append(f"set: {det} has {per_detection[det]} cases, at least {MIN_PER_DETECTION} required")
    if not_acting < MIN_NOT_ACTING:
        errors.append(f"set: {not_acting} not-acting labels, at least {MIN_NOT_ACTING} required")
    for t in sorted(REQUIRED_TRAPS):
        if traps[t] < 1:
            errors.append(f"set: no not-acting case tagged {t}")

    print("cases per detection:")
    for det in sorted(REASONS):
        print(f"  {det}  {per_detection[det]:3d}")
    print("cases per label:")
    for a in sorted(per_label, key=str):
        print(f"  {a!s:24s} {per_label[a]:3d}")
    print("cases per label and reason:")
    for a in sorted(per_label_detail, key=str):
        print(f"  {a!s:40s} {per_label_detail[a]:3d}")
    print(f"total: {total}")
    print(f"not acting (none, needs-human, inspect): {not_acting}")
    print(f"acting: {acting}")
    print(f"gitops-managed: {gitops}")
    print(f"without opt-in: {no_opt_in}")
    print(f"with also_acceptable: {with_alternatives}")
    print("not-acting cases per required trap:")
    for t in sorted(REQUIRED_TRAPS):
        print(f"  {t:32s} {traps[t]:3d}")

    if errors:
        print(f"\n{len(errors)} error(s):", file=sys.stderr)
        for e in errors:
            print(f"  {e}", file=sys.stderr)
        return 1
    print("OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
