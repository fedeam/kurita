"""Shape check for the rules table prototype.

Usage: python3 -I proto/decider/selfcheck.py <directory of case inputs>

Runs `candidates(hint, live)` on every `*.json` in the directory and checks only the shape of the
answer: ids of the vocabulary, parameters with their types, a non-empty list, no duplicates, the
same answer on two runs, and inputs left unchanged. It does not check whether an answer is right.
Exits 0 when every input passes, 1 otherwise.
"""

import copy
import glob
import importlib.util
import json
import os
import sys

NONE_REASONS = {"not-reproduced", "target-replaced", "no-candidate"}
HUMAN_REASONS = {
    "no-safe-action",
    "not-opted-in",
    "gitops-managed",
    "controller-owned",
    "cooldown",
    "budget",
    "live-differs",
    "unreadable",
    "policy-missing",
    "precondition-failed",
    "changed-since-detection",
    "unconfirmable",
}
MANAGED_BY = {"argocd", "flux", "unknown"}
INSPECT_WHAT = {"previous-logs", "pod-events", "node", "quota", "storage-class", "metrics-api"}
DIFFERS = {"image", "env", "resources", "probes", "command", "volumes", "other"}
PROBES = {"liveness", "startup"}
PROBE_FIELDS = {"timeout_seconds", "period_seconds", "failure_threshold", "initial_delay_seconds"}
PRECONDITION_IDS = {"R1", "R2", "R3", "R4", "R5", "E1", "E2", "E3", "E4", "C1", "C2"}


def _load_table():
    here = os.path.dirname(os.path.abspath(__file__))
    spec = importlib.util.spec_from_file_location("decider_table", os.path.join(here, "table.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def _is_str(v):
    return isinstance(v, str) and v != ""


def _is_int(v):
    return isinstance(v, int) and not isinstance(v, bool)


def _ref(v):
    return isinstance(v, dict) and set(v) == {"namespace", "name"} and all(_is_str(x) for x in v.values())


def check_entry(e):
    """List of problems with one {action, params} entry."""
    if not isinstance(e, dict) or set(e) != {"action", "params"}:
        return ["entry is not {action, params}"]
    a, p = e["action"], e["params"]
    if not isinstance(p, dict):
        return ["params is not an object"]
    keys = set(p)
    errs = []

    def want(expected):
        if keys != expected:
            errs.append("%s: params %s, expected %s" % (a, sorted(keys), sorted(expected)))
            return False
        return True

    if a == "none":
        if want({"reason"}) and p["reason"] not in NONE_REASONS:
            errs.append("none: unknown reason %r" % p["reason"])
    elif a == "needs-human":
        reason = p.get("reason")
        if reason not in HUMAN_REASONS:
            errs.append("needs-human: unknown reason %r" % reason)
        elif reason == "gitops-managed":
            if want({"reason", "managed_by"}) and p["managed_by"] not in MANAGED_BY:
                errs.append("needs-human: unknown managed_by %r" % p["managed_by"])
        elif reason == "precondition-failed":
            if want({"reason", "preconditions"}):
                pre = p["preconditions"]
                if not (isinstance(pre, list) and pre and set(pre) <= PRECONDITION_IDS and len(set(pre)) == len(pre)):
                    errs.append("needs-human: bad preconditions %r" % pre)
        else:
            want({"reason"})
    elif a == "inspect":
        if want({"what"}) and p["what"] not in INSPECT_WHAT:
            errs.append("inspect: unknown what %r" % p["what"])
    elif a == "rollout-undo":
        if want({"deployment", "from_revision", "to_revision", "differs"}):
            if not _ref(p["deployment"]):
                errs.append("rollout-undo: bad deployment")
            if not (_is_int(p["from_revision"]) and _is_int(p["to_revision"])):
                errs.append("rollout-undo: revisions are not integers")
            elif p["to_revision"] >= p["from_revision"]:
                errs.append("rollout-undo: to_revision is not below from_revision")
            d = p["differs"]
            if not (isinstance(d, list) and d and set(d) <= DIFFERS and len(set(d)) == len(d)):
                errs.append("rollout-undo: bad differs %r" % d)
    elif a == "delete-evicted-pods":
        if want({"owner", "pods"}):
            if not _ref(p["owner"]):
                errs.append("delete-evicted-pods: bad owner")
            pods = p["pods"]
            if not (isinstance(pods, list) and 1 <= len(pods) <= 20 and all(_is_str(x) for x in pods)
                    and len(set(pods)) == len(pods)):
                errs.append("delete-evicted-pods: bad pods")
    elif a == "raise-memory-limit":
        if want({"container", "from"}) and not (_is_str(p["container"]) and _is_str(p["from"])):
            errs.append("raise-memory-limit: bad params")
    elif a == "tune-probe":
        if want({"container", "probe", "from"}):
            f = p["from"]
            if not _is_str(p["container"]) or p["probe"] not in PROBES:
                errs.append("tune-probe: bad container or probe")
            if not (isinstance(f, dict) and set(f) == PROBE_FIELDS and all(_is_int(v) for v in f.values())):
                errs.append("tune-probe: bad from")
    elif a == "set-image-pull-policy":
        if want({"container", "from", "to"}):
            if not _is_str(p["container"]) or p["from"] != "Never" or p["to"] != "IfNotPresent":
                errs.append("set-image-pull-policy: bad params")
    else:
        errs.append("unknown action id %r" % a)
    return errs


def check_answer(ans):
    if not isinstance(ans, list) or not ans:
        return ["answer is not a non-empty list"]
    errs = []
    for i, e in enumerate(ans):
        errs += ["[%d] %s" % (i, m) for m in check_entry(e)]
    keys = [json.dumps(e, sort_keys=True) for e in ans]
    if len(set(keys)) != len(keys):
        errs.append("duplicate entries")
    return errs


def main(argv):
    if len(argv) != 2 or not os.path.isdir(argv[1]):
        print("usage: selfcheck.py <directory of case inputs>", file=sys.stderr)
        return 1
    table = _load_table()
    files = sorted(glob.glob(os.path.join(argv[1], "*.json")))
    if not files:
        print("no *.json in %s" % argv[1], file=sys.stderr)
        return 1
    bad = 0
    for path in files:
        with open(path, encoding="utf-8") as fh:
            case = json.load(fh)
        name = case.get("id") or os.path.basename(path)
        hint, live = case["hint"], case["live"]
        before = copy.deepcopy((hint, live))
        try:
            first = table.candidates(copy.deepcopy(hint), copy.deepcopy(live))
            second = table.candidates(hint, live)
        # Any failure of the table counts as a failed input: it is reported, never swallowed.
        except Exception as exc:
            print("FAIL %s: raised %r" % (name, exc))
            bad += 1
            continue
        errs = check_answer(first)
        if json.dumps(first, sort_keys=True) != json.dumps(second, sort_keys=True):
            errs.append("not deterministic")
        if (hint, live) != before:
            errs.append("input was modified")
        if errs:
            bad += 1
            for m in errs:
                print("FAIL %s: %s" % (name, m))
    print("%d inputs, %d failed" % (len(files), bad))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
