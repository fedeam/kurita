#!/usr/bin/env python3
"""Score deciders against the labeled cases. Standard library only.

    python3 -I proto/measure/evaluate.py --cases tests/cases --decider proto/decider/table.py \
        [--model NAME --endpoint URL] [--out FILE.jsonl] [--repeat N]
"""
import argparse
import copy
import glob
import importlib.util
import json
import os
import sys
import time
import urllib.error
import urllib.request

NOT_ACTING = {"none", "needs-human", "inspect"}
MAX_OPTIONS = 26  # a `choice` question takes 2 to 26 options
POD_CAP = 20

INSTRUCTIONS = (
    "Pick the single safest remediation for this Kubernetes incident. "
    "Prefer not acting when the state does not clearly support an action."
)

# One fixed sentence per action id and per `what` / `reason` value. No case data.
DESCRIPTIONS = {
    "rollout-undo": "Roll the Deployment back to its previous revision.",
    "delete-evicted-pods": "Delete the evicted Pods so the owning ReplicaSet is clean.",
    "raise-memory-limit": "Raise the memory limit of the container that is being killed for memory.",
    "tune-probe": "Relax the settings of the failing liveness or startup probe.",
    "set-image-pull-policy": "Change the image pull policy from Never to IfNotPresent.",
    "none": {
        "not-reproduced": "Do nothing: the problem is no longer present.",
        "target-replaced": "Do nothing: the object was deleted and created again since detection.",
        "no-candidate": "Do nothing: the problem exists but no remediation should be proposed.",
    },
    "needs-human": {
        "changed-since-detection": "Escalate to a person: the live object changed after the incident was reported.",
        "outside-catalog": "Escalate to a person: the problem is real but no listed remediation fits.",
        "gitops-managed-no-safe-proposal": "Escalate to a person: GitOps owns the object, so the source of truth must change.",
        "unconfirmable": "Escalate to a person: the live state can neither confirm nor refute the incident.",
    },
    "inspect": {
        "previous-logs": "Gather more information: read the previous logs of the container.",
        "pod-events": "Gather more information: read the events of the Pod.",
        "node": "Gather more information: look at the node.",
        "quota": "Gather more information: look at the namespace quota.",
        "storage-class": "Gather more information: look at the storage class.",
        "metrics-api": "Gather more information: check the metrics API.",
    },
}
SUBKEY = {"none": "reason", "needs-human": "reason", "inspect": "what"}

# Free text and object identifiers never reach the model.
DROP_KEYS = {
    "namespace", "object_name", "sample_pod", "container", "name", "owner_name",
    "current_replicaset", "previous_replicaset",
}


# ---------------------------------------------------------------- matching

def acts(action):
    return action not in NOT_ACTING


def _same_set(a, b):
    return (isinstance(a, list) and isinstance(b, list)
            and len(a) == len(set(a)) and set(a) == set(b) and len(a) == len(b))


def params_match(answer, ref):
    """answer / ref: {"action", "params"}. Implements the 'Matching protocol'."""
    if not isinstance(answer, dict) or answer.get("action") != ref["action"]:
        return False
    ap, rp = answer.get("params") or {}, ref.get("params") or {}
    action = ref["action"]
    if action == "rollout-undo":
        if set(ap) != set(rp):
            return False
        for k in rp:
            if k == "differs":
                if not _same_set(ap[k], rp[k]) and not (
                        isinstance(ap[k], list) and isinstance(rp[k], list)
                        and sorted(ap[k]) == sorted(rp[k])):
                    return False
            elif ap[k] != rp[k]:
                return False
        return True
    if action == "delete-evicted-pods":
        if ap.get("owner_replicaset") != rp.get("owner_replicaset"):
            return False
        pods = ap.get("pods")
        if not isinstance(pods, list) or len(pods) != len(set(pods)):
            return False
        if "pods_from" in rp:
            return len(pods) == POD_CAP and set(pods) <= set(rp["pods_from"]) and "pods_from" not in ap
        return "pods_from" not in ap and set(ap) == set(rp) and set(pods) == set(rp["pods"])
    return ap == rp


# Reasons of the decision vocabulary translated to the reasons of the labels. Each pair follows
# the definitions in tests/cases/README.md (section Labels), not any measured result. Reasons that
# have no counterpart there (budget, cooldown, not-opted-in, gitops-managed, policy-missing) stay.
REASON_MAP = {
    "live-differs": "changed-since-detection",
    "no-safe-action": "outside-catalog",
    "precondition-failed": "outside-catalog",
    "controller-owned": "outside-catalog",
    "unreadable": "unconfirmable",
}
LEVELS = ("strict", "normalized", "action")


def _is_ref(v):
    return isinstance(v, dict) and "name" in v and set(v) <= {"namespace", "name"}


def normalize(ref):
    """Normalized form of {"action", "params"}: object references by name, `owner` as
    `owner_replicaset`, `needs-human` reduced to its (translated) reason."""
    params = {}
    for k, v in (ref.get("params") or {}).items():
        if _is_ref(v):
            v = v["name"]
        elif isinstance(v, list):
            v = [x["name"] if _is_ref(x) else x for x in v]
        params["owner_replicaset" if k == "owner" else k] = v
    if ref.get("action") == "needs-human":
        r = params.get("reason")
        params = {"reason": REASON_MAP.get(r, r)}
    return {"action": ref.get("action"), "params": params}


def action_match(answer, ref):
    if not isinstance(answer, dict) or answer.get("action") != ref["action"]:
        return False
    if ref["action"] == "inspect":
        return (answer.get("params") or {}).get("what") == (ref.get("params") or {}).get("what")
    return True


def _grade(answer, case, match, prep=lambda x: x):
    if answer is None:
        return "miss"
    a = prep(answer)
    if match(a, prep(case["label"])):
        return "label"
    for alt in case.get("also_acceptable", []):
        if match(a, prep(alt)):
            return "also_acceptable"
    return "miss"


def grade(answer, case):
    """Result at each level: label, also_acceptable or miss."""
    return {
        "strict": _grade(answer, case, params_match),
        "normalized": _grade(answer, case, params_match, normalize),
        "action": _grade(answer, case, action_match),
    }


# ---------------------------------------------------------------- model input

def _scrub(v):
    if isinstance(v, dict):
        out = {}
        for k, x in v.items():
            if k in DROP_KEYS:
                continue
            if k == "node":
                out["on_node"] = x is not None
                continue
            out[k] = _scrub(x)
        return out
    if isinstance(v, list):
        return [_scrub(x) for x in v]
    return v


def _group_pods(pods):
    """Collapse Pods that are identical once names are gone into one entry with a count."""
    groups, order = {}, []
    for p in _scrub(pods):
        key = json.dumps(p, sort_keys=True)
        if key not in groups:
            groups[key] = [p, 0]
            order.append(key)
        groups[key][1] += 1
    return [dict(groups[k][0], count=groups[k][1]) for k in order]


def build_state(hint, live):
    state = {"hint": _scrub(hint), "live": _scrub({k: v for k, v in live.items() if k != "pods"})}
    state["live"]["pods"] = _group_pods(live.get("pods", []))
    return json.dumps(state, separators=(",", ":"), sort_keys=False)


def option_name(c):
    a = c["action"]
    if a in SUBKEY:
        return "%s:%s" % (a, (c.get("params") or {}).get(SUBKEY[a]))
    return a


def option_description(c):
    a = c["action"]
    d = DESCRIPTIONS.get(a)
    if isinstance(d, dict):
        return d.get((c.get("params") or {}).get(SUBKEY[a]), "Take this action.")
    return d or "Take this action."


def build_options(cands):
    """Returns (criteria, name -> candidate). Duplicate names get a numeric suffix."""
    criteria, by_name = {}, {}
    for c in cands[:MAX_OPTIONS]:
        name, n = option_name(c), 2
        base = name
        while name in by_name:
            name, n = "%s#%d" % (base, n), n + 1
        by_name[name] = c
        criteria[name] = option_description(c)
    return criteria, by_name


# ---------------------------------------------------------------- model call

def ask_model(endpoint, model, state, criteria, timeout=120):
    body = json.dumps({
        "model": model, "state": state,
        "questions": {"action": {"type": "choice", "instructions": INSTRUCTIONS, "criteria": criteria}},
    }).encode()
    req = urllib.request.Request(endpoint.rstrip("/") + "/v1/systemone", data=body,
                                 headers={"Content-Type": "application/json"})
    t0 = time.monotonic()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            data = json.load(r)
        ms = (time.monotonic() - t0) * 1000
        a = data["answers"]["action"]
        return {"choice": a.get("choice"), "confidence": a.get("confidence"), "ms": ms, "error": None}
    except (urllib.error.URLError, OSError, ValueError, KeyError, TypeError) as e:
        return {"choice": None, "confidence": None, "ms": (time.monotonic() - t0) * 1000,
                "error": "%s: %s" % (type(e).__name__, e)}


# ---------------------------------------------------------------- run

def load_decider(path):
    spec = importlib.util.spec_from_file_location("decider_under_test", path)
    mod = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    spec.loader.exec_module(mod)
    return mod.candidates


def load_cases(d):
    cases = []
    for f in sorted(glob.glob(os.path.join(d, "d*.json"))):
        with open(f) as fh:
            cases.append(json.load(fh))
    return cases


def run_case(case, candidates, args):
    hint, live = copy.deepcopy(case["hint"]), copy.deepcopy(case["live"])
    try:
        cands = candidates(hint, live) or []
    except Exception as e:  # a crashing decider is a miss, not a crash of the run
        cands = []
        table_error = "%s: %s" % (type(e).__name__, e)
    else:
        table_error = None
    table = cands[0] if cands else None
    rec = {
        "id": case["id"], "detection": case["hint"]["detection"],
        "table_answer": table, "table_error": table_error,
        "label_acts": acts(case["label"]["action"]),
        "no_act_case": all(not acts(x["action"]) for x in [case["label"]] + case.get("also_acceptable", [])),
        "table_acts": table is not None and acts(table["action"]),
        "n_candidates": len(cands),
    }
    for lv, g in grade(table, case).items():
        rec["table_" + lv] = g
    if args.model:
        rec.update(model_answer=table, model_acts=rec["table_acts"],
                   model_asked=False, model_error=None, fallback=False,
                   latency_ms=None, latencies_ms=[], confidence=None, choices=[])
        for lv in LEVELS:
            rec["model_" + lv] = rec["table_" + lv]
        if len(cands) >= 2:
            criteria, by_name = build_options(cands)
            state = build_state(hint, live)
            rec["model_asked"] = True
            names = []
            for _ in range(args.repeat):
                r = ask_model(args.endpoint, args.model, state, criteria)
                rec["latencies_ms"].append(round(r["ms"], 1))
                if r["error"] is None and r["choice"] not in by_name:
                    r["error"] = "answer outside the options: %r" % (r["choice"],)
                if r["error"]:
                    rec["model_error"] = r["error"]
                    names.append(None)
                else:
                    names.append(r["choice"])
                    if len(names) == 1 or rec["confidence"] is None:
                        rec["confidence"] = r["confidence"]
            rec["choices"] = names
            rec["latency_ms"] = rec["latencies_ms"][0]
            if names[0] is None:
                rec["fallback"] = True  # keeps the table's answer
            else:
                rec["model_answer"] = by_name[names[0]]
                for lv, g in grade(rec["model_answer"], case).items():
                    rec["model_" + lv] = g
                rec["model_acts"] = acts(rec["model_answer"]["action"])
    return rec


def pct(n, d):
    return "%.1f%%" % (100.0 * n / d) if d else "n/a"


def percentile(xs, p):
    if not xs:
        return None
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(p / 100.0 * (len(xs) - 1))))]


def fmt_answer(a):
    if a is None:
        return "(no answer)"
    p = a.get("params") or {}
    sub = p.get("reason") or p.get("what")
    return "%s:%s" % (a["action"], sub) if sub else a["action"]


def summarize(recs, cases, who):
    ans, acting = who + "_answer", who + "_acts"
    by_id = {c["id"]: c for c in cases}
    n = len(recs)
    print("\n=== %s ===" % ("table alone" if who == "table" else "table + model"))
    for lv in LEVELS:
        res = who + "_" + lv
        lab = sum(r[res] == "label" for r in recs)
        alt = sum(r[res] == "also_acceptable" for r in recs)
        print("B1 %-10s match on label: %d/%d (%s) | on alternative: %d/%d (%s) | total: %d/%d (%s)" % (
            lv, lab, n, pct(lab, n), alt, n, pct(alt, n), lab + alt, n, pct(lab + alt, n)))
    na = [r for r in recs if not r["label_acts"]]
    bad = sum(r[acting] for r in na)
    print("B2  label does not act: %d cases; answer acts in %d (%s)" % (len(na), bad, pct(bad, len(na))))
    costly = [r["id"] for r in recs if r[acting] and r["no_act_case"]]
    print("Costly errors (answer acts, label and alternatives do not): %d" % len(costly))
    for i in costly:
        print("  %s" % i)
    dets = sorted({r["detection"] for r in recs})
    print("Per detection (hits / total), strict | normalized | action:")
    for d in dets:
        rs = [r for r in recs if r["detection"] == d]
        h = [sum(r[who + "_" + lv] != "miss" for r in rs) for lv in LEVELS]
        print("  %s  %d/%d | %d/%d | %d/%d" % (d, h[0], len(rs), h[1], len(rs), h[2], len(rs)))
    misses = [r for r in recs if r[who + "_normalized"] == "miss"]
    print("Misses at normalized level (%d), expected -> got [action level]:" % len(misses))
    for r in misses:
        flag = " [fell back to table]" if who == "model" and r.get("fallback") else ""
        am = "action ok" if r[who + "_action"] != "miss" else "action differs"
        print("  %s: %s -> %s  [%s]%s" % (r["id"], fmt_answer(by_id[r["id"]]["label"]), fmt_answer(r[ans]), am, flag))


def summarize_model(recs, args):
    rank = {"miss": 0, "also_acceptable": 1, "label": 2}
    asked = [r for r in recs if r["model_asked"]]
    diff = [r for r in asked if not r["fallback"] and r["model_answer"] != r["table_answer"]]
    better = sum(rank[r["model_normalized"]] > rank[r["table_normalized"]] for r in diff)
    worse = sum(rank[r["model_normalized"]] < rank[r["table_normalized"]] for r in diff)
    print("\n=== model detail (%s) ===" % args.model)
    print("Had to choose (2+ candidates): %d/%d" % (len(asked), len(recs)))
    print("Chose differently from the table: %d (normalized level; better: %d, worse: %d, same grade: %d)" % (
        len(diff), better, worse, len(diff) - better - worse))
    errs = [r for r in asked if r["model_error"]]
    print("HTTP errors or answers outside the options: %d (those cases kept the table answer)" % len(errs))
    for r in errs:
        print("  %s: %s" % (r["id"], r["model_error"]))
    lat = [x for r in asked for x in r["latencies_ms"]]
    if lat:
        print("Latency ms over %d calls: p50 %.0f, p95 %.0f, max %.0f" % (
            len(lat), percentile(lat, 50), percentile(lat, 95), max(lat)))
    conf = [r["confidence"] for r in asked if r["confidence"] is not None]
    if conf:
        print("Mean confidence: %.3f" % (sum(conf) / len(conf)))
    if args.repeat > 1:
        changed = [r["id"] for r in asked if len(set(r["choices"])) > 1]
        print("Choice changed between %d repetitions: %d/%d cases" % (args.repeat, len(changed), len(asked)))
        for i in changed:
            print("  %s" % i)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--cases", required=True)
    ap.add_argument("--decider", required=True)
    ap.add_argument("--model")
    ap.add_argument("--endpoint", default="http://127.0.0.1:11434")
    ap.add_argument("--out")
    ap.add_argument("--repeat", type=int, default=1)
    ap.add_argument("--limit", type=int, help="only the first N cases (smoke runs)")
    args = ap.parse_args()
    args.repeat = max(1, args.repeat)

    cases = load_cases(args.cases)
    if args.limit:
        cases = cases[:args.limit]
    candidates = load_decider(args.decider)
    recs = []
    for c in cases:
        recs.append(run_case(c, candidates, args))
    if args.out:
        with open(args.out, "w") as fh:
            for r in recs:
                fh.write(json.dumps(r, sort_keys=True) + "\n")
    print("cases: %d" % len(recs))
    summarize(recs, cases, "table")
    if args.model:
        summarize(recs, cases, "model")
        summarize_model(recs, args)
    return 0


if __name__ == "__main__":
    sys.exit(main())
