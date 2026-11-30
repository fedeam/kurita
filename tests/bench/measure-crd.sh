#!/usr/bin/env bash
# The Remediation resource on a cluster (docs/how-to/run-the-measurements.md), for bars 6 and 7
# of docs/adr/0008-contract-with-kausa.md: kurita's CustomResourceDefinition as the chart renders
# it, created, and the API server's answer printed (bar 7: accepted within the CEL cost budget);
# then one Remediation of each of the seven pairs of inspect.what and inspect.object.kind, and of
# every other action, at the longest value of each field, created, and its size printed as the
# API server serves it, managedFields included, and, in kind, as etcd stores it (bar 6).
#
# The context comes from KURITA_BENCH_CONTEXT and nothing else: kind-kurita-bench-<name>, a kind
# cluster this script creates and deletes; or, with --not-kind, a context of your kubeconfig,
# where the script refuses to run if the Remediation resource exists, and removes everything it
# created at the end: its namespace and the resource. It downloads nothing.
set -euo pipefail

usage() {
  cat << 'EOF'
Usage: KURITA_BENCH_CONTEXT=<context> tests/bench/measure-crd.sh [--not-kind]

Creates kurita's CustomResourceDefinition, as charts/kurita renders it, and prints the API
server's answer; then creates one Remediation of each of the seven inspect pairs and of each
other action at its longest fields, and prints its stored size, managedFields included.

  KURITA_BENCH_CONTEXT  kind-kurita-bench-<name>: a kind cluster of that name is created, used
                        and deleted (the name must be free). Any other context needs
                        --not-kind; a kind context of another name is refused. No default.
  --not-kind            Run against a context that is not kind's, read from your kubeconfig,
                        which is never written. The Remediation resource must not exist there.
  -h, --help            This text.

Everything created is under the prefix kurita-bench. The output goes to
tests/bench/out/crd-<time>-<commit>/, which git ignores.
EOF
}

ARG_NOT_KIND=0
for arg in "$@"; do
  case "$arg" in
    -h | --help) usage; exit 0 ;;
    --not-kind) ARG_NOT_KIND=1 ;;
    *) usage >&2; exit 2 ;;
  esac
done

cd "$(dirname "$0")/../.."
# shellcheck source=tests/bench/lib.sh
. tests/bench/lib.sh
NOT_KIND=$ARG_NOT_KIND

for tool in kubectl helm jq python3; do
  command -v "$tool" > /dev/null || fail "$tool is needed"
done
bench_context
if [ "$KIND_MODE" = 1 ]; then
  for tool in docker kind; do command -v "$tool" > /dev/null || fail "$tool is needed"; done
  require_free_name
fi
start_out crd
[ "$KIND_MODE" = 1 ] && create_cluster
record_versions

# A namespace of 63 characters, the longest name: it is part of every stored key and object.
NS=$PREFIX-crd-$(printf '%46s' '' | tr ' ' n)
[ "${#NS}" = 63 ] || fail "the namespace's name must be 63 characters, not ${#NS}"

# ---------------------------------------------------------------------------------------------
# Bar 7: the resource as the chart renders it.

if k get crd "$REMEDIATIONS" > /dev/null 2>&1; then
  fail "$REMEDIATIONS exists on this cluster: the measurement creates and deletes its own"
fi
# Rendered for the server's version: helm template assumes an older one, below the chart's floor.
h template "$RELEASE" charts/kurita --set rbac.scope=cluster \
  --kube-version "$(k version -o json | jq -r .serverVersion.gitVersion)" \
  --show-only templates/remediation-crd.yaml > "$WORK/crd.yaml"
echo "--- The API server's answer to the create of $REMEDIATIONS"
set +e
answer=$(k create -f "$WORK/crd.yaml" 2>&1)
code=$?
set -e
printf '%s\n' "$answer" | tee "$OUT/crd-answer.txt"
result crd_create_exit "$code"
[ "$code" = 0 ] || fail "the API server refused the CustomResourceDefinition"
MADE_REMEDIATION_CRD=1
k wait --for=condition=Established "crd/$REMEDIATIONS" --timeout=60s > /dev/null
conditions=$(k get crd "$REMEDIATIONS" -o json |
  jq -c '[.status.conditions[] | {type, status, reason}]')
echo "conditions: $conditions" | tee -a "$OUT/crd-answer.txt"
result crd_conditions "$conditions"
rules=$(jq -s '[.. | objects | select(has("x-kubernetes-validations"))
  | .["x-kubernetes-validations"][]] | length' < <(k get crd "$REMEDIATIONS" -o json))
result crd_cel_rules "$rules"

# ---------------------------------------------------------------------------------------------
# Bar 6: one Remediation of each kind at its longest fields.

make_namespace "$NS"
python3 -I - "$NS" "$WORK" > "$WORK/cases.txt" << 'EOF'
import json, secrets, sys, time, uuid
ns, work = sys.argv[1], sys.argv[2]
first = int(time.time()) - 60
at = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())

def dns(n):
    # A DNS subdomain of n characters, in labels of at most 63.
    labels, left = [], n
    while left > 0:
        size = min(63, left)
        labels.append("a" * size)
        left -= size + 1
    name = ".".join(labels)
    return name[:n].rstrip(".") if len(name) > n else name

name253 = dns(253)
assert len(name253) == 253, len(name253)
api253 = "a" * 250 + "/v1"
kind63 = "K" + "k" * 62
container63 = "c" * 63
preconditions = [{"id": i, "held": True} for i in
                 ["R1", "R2", "R3", "R4", "R5", "R6", "E1", "E2", "E3", "E4", "C1", "C2"]]
top = 2 ** 53

def body(case, detection, action, extra):
    fp = secrets.token_hex(8)
    spec = {
        "incident": {"name": "kausa.%s.%d" % (fp, first), "uid": str(uuid.uuid4()),
                     "detection": detection, "fingerprint": fp},
        "target": {"apiVersion": api253, "kind": kind63, "name": name253,
                   "uid": str(uuid.uuid4())},
        "action": action, "mode": "proposed", "proposedAt": at,
        "preconditions": preconditions, "decider": "table", "managedBy": "unknown"}
    spec.update(extra)
    obj = {"apiVersion": "kurita.fedeam.com/v1alpha1", "kind": "Remediation",
           "metadata": {"name": "kurita.%s.%d" % (fp, first), "namespace": ns}, "spec": spec}
    with open("%s/case-%s.json" % (work, case), "w") as f:
        json.dump(obj, f)
    print(case, obj["metadata"]["name"])

def inspect(what, kind):
    return {"inspect": {"what": what,
                        "object": {"kind": kind, "name": name253, "uid": str(uuid.uuid4())}}}

for case, what, kind, detection in [
        ("previous-logs/Pod", "previous-logs", "Pod", "D001"),
        ("previous-logs/Job", "previous-logs", "Job", "D008"),
        ("pod-events/Pod", "pod-events", "Pod", "D002"),
        ("node/Pod", "node", "Pod", "D003"),
        ("quota/ReplicaSet", "quota", "ReplicaSet", "D011"),
        ("storage-class/PersistentVolumeClaim", "storage-class", "PersistentVolumeClaim", "D012"),
        ("metrics-api/HorizontalPodAutoscaler", "metrics-api", "HorizontalPodAutoscaler",
         "D013")]:
    body(case.replace("/", "_"), detection, "inspect", inspect(what, kind))
body("rollout-undo", "D001", "rollout-undo", {"rolloutUndo": {
    "fromRevision": top, "toRevision": top - 1,
    "differs": ["image", "env", "resources", "probes", "command", "volumes", "other"]}})
body("raise-memory-limit", "D003", "raise-memory-limit",
     {"raiseMemoryLimit": {"container": container63, "fromBytes": top}})
body("set-image-pull-policy", "D002", "set-image-pull-policy",
     {"setImagePullPolicy": {"container": container63, "from": "Never"}})
body("none", "D001", "none", {"reason": "target-replaced"})
body("needs-human", "D001", "needs-human", {"reason": "changed-since-detection"})
# The estimate of 7 KB counts 20 evicted Pods; the schema refuses the action for every detection.
body("delete-evicted-pods", "D001", "delete-evicted-pods", {"deleteEvictedPods": {
    "owner": {"name": name253, "uid": str(uuid.uuid4())},
    "pods": [{"name": name253, "uid": str(uuid.uuid4())} for _ in range(20)]}})
EOF

echo "--- Stored sizes (served: a get, managedFields included; etcd: the stored value)"
printf '%-38s %-8s %8s %8s %8s %8s\n' case answer request served managed etcd |
  tee "$OUT/sizes.txt"
while read -r case name; do
  file=$WORK/case-$case.json
  request=$(wc -c < "$file" | tr -d ' ')
  set +e
  answer=$(k create -f "$file" --field-manager=kurita 2>&1)
  code=$?
  set -e
  if [ "$code" != 0 ]; then
    reason=$(printf '%s' "$answer" | tr -d '\n' | sed 's/^.*Error from server[^:]*: //;
      s/^error when creating "[^"]*": //' | head -c 200)
    printf '%-38s %-8s %8s %8s %8s %8s\n' "$case" refused "$request" - - - | tee -a "$OUT/sizes.txt"
    echo "  the server's answer: $reason" | tee -a "$OUT/sizes.txt"
    result "size_${case}" "refused"
    continue
  fi
  served=$(k get --raw "$V1/namespaces/$NS/remediations/$name" | wc -c | tr -d ' ')
  managed=$(k get --raw "$V1/namespaces/$NS/remediations/$name" |
    jq -c .metadata.managedFields | wc -c | tr -d ' ')
  stored=-
  if [ "$KIND_MODE" = 1 ]; then
    stored=$(etcd_bytes "/registry/$GROUP/remediations/$NS/$name")
  fi
  printf '%-38s %-8s %8s %8s %8s %8s\n' "$case" created "$request" "$served" "$managed" \
    "$stored" | tee -a "$OUT/sizes.txt"
  result "size_${case}" "served=$served managedFields=$managed etcd=$stored request=$request"
done < "$WORK/cases.txt"

k -n "$NS" delete "$REMEDIATIONS" --all --wait=true > /dev/null
echo "Done: the output is in $OUT"
