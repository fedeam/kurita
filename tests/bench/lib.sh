# shellcheck shell=bash disable=SC2034 # floor-ok: the scripts that source it use the constants
# The helpers of the measurements (docs/how-to/run-the-measurements.md): sourced by
# tests/bench/measure.sh and tests/bench/measure-crd.sh from the repository root, never run. It
# sources tests/e2e/lib.sh, whose functions it reuses, and sets over it the measurements' prefix,
# image and audit policy, the context from KURITA_BENCH_CONTEXT, the run's output directory, and
# the helpers that read memory, age records in kind's etcd and force a relist of kurita's watch.

# The operator's kubeconfig, before tests/e2e/lib.sh points KUBECONFIG at the run's own: read,
# never written, and only for a context that is not kind's (--not-kind).
OPERATOR_KUBECONFIG=${KUBECONFIG:-$HOME/.kube/config}
# shellcheck source=tests/e2e/lib.sh
. tests/e2e/lib.sh

# Every name the measurements create starts with this prefix: the kind cluster, the namespaces,
# the release namespace and the image built for kind.
PREFIX=kurita-bench
SCOPE=cluster
SYSTEM=$PREFIX-system
SUBJECT=system:serviceaccount:$SYSTEM:$SA
IMAGE=$PREFIX/kurita:bench
AUDIT_POLICY=tests/bench/audit-policy.yaml
# The context, from one variable, never defaulted: kind-kurita-bench-<name>, a kind cluster the
# script creates and deletes, or with --not-kind any other context of the operator's kubeconfig.
CONTEXT=${KURITA_BENCH_CONTEXT:-}
CLUSTER=
KIND_MODE=0
NOT_KIND=0
OUT=
# The namespaces this run created, deleted by the cleanup on a cluster that is not kind's; and
# the Incident resource, deleted only when this run installed it.
MADE_NAMESPACES=()
MADE_INCIDENT_CRD=0
MADE_REMEDIATION_CRD=0
INSTALLED=0
SAMPLER=

# The context checked, and the kubeconfig chosen for it.
bench_context() {
  [ -n "$CONTEXT" ] || fail "KURITA_BENCH_CONTEXT must name the context: there is no default"
  case "$CONTEXT" in
    kind-"$PREFIX"-*)
      [ "$NOT_KIND" = 0 ] || fail "--not-kind is for a context that is not kind-$PREFIX-*"
      CLUSTER=${CONTEXT#kind-}
      [[ "$CLUSTER" =~ ^[a-z0-9]([-a-z0-9]{0,40}[a-z0-9])?$ ]] ||
        fail "the kind cluster's name must be a short DNS label, not $CLUSTER"
      KIND_MODE=1
      ;;
    kind-*)
      fail "a kind context must be kind-$PREFIX-<name>: the script creates that cluster" \
        "and deletes it, and touches no other"
      ;;
    *)
      [ "$NOT_KIND" = 1 ] ||
        fail "$CONTEXT is not a context kind-$PREFIX-<name>: pass --not-kind to measure it"
      export KUBECONFIG="$OPERATOR_KUBECONFIG"
      kubectl config get-contexts -o name | grep -qxF "$CONTEXT" ||
        fail "the context $CONTEXT is not in the kubeconfig"
      ;;
  esac
}

# The run's output directory: tests/bench/out/<mode>-<UTC time>-<commit>/, ignored by git, with
# run.txt (the commit, the date, the context's kind, the server's version and the nodes' versions,
# never a name or an address) and results.txt (one key=value a line).
start_out() {
  stamp=$(date -u +%Y%m%dT%H%M%SZ)
  commit=$(git rev-parse HEAD)
  OUT=$PWD/tests/bench/out/$1-$stamp-${commit:0:12}
  mkdir -p "$OUT"
  state=clean
  git diff --quiet HEAD -- || state="with uncommitted changes"
  {
    echo "mode=$1"
    echo "commit=$commit ($state)"
    echo "date=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "prefix=$PREFIX"
    if [ "$KIND_MODE" = 1 ]; then
      echo "cluster=kind $(kind version | awk '{print $2}'), node image $KIND_NODE_IMAGE"
    else
      echo "cluster=not kind (--not-kind)"
    fi
  } > "$OUT/run.txt"
  echo "Output: $OUT"
  echo "Everything this run creates is under the prefix $PREFIX."
}
# The server's and the nodes' versions, once the cluster answers.
record_versions() {
  {
    echo "server=$(k version -o json | jq -r .serverVersion.gitVersion)"
    echo "kubectl=$(kubectl version --client -o json | jq -r .clientVersion.gitVersion)"
    echo "helm=$(helm version --template '{{.Version}}')"
    echo "nodes=$(k get nodes -o json | jq -c '[.items[].status.nodeInfo | {architecture,
      osImage, kernelVersion, kubeletVersion, containerRuntimeVersion}] | group_by(.)
      | map(.[0] + {count: length})')"
    echo "node_capacity=$(k get nodes -o json | jq -c '[.items[].status.capacity
      | {cpu, memory}] | group_by(.) | map(.[0] + {count: length})')"
  } >> "$OUT/run.txt"
}
# One result: a key and its value, printed and kept.
result() {
  echo "RESULT: $1=$2"
  echo "$1=$2" >> "$OUT/results.txt"
}

# The cleanup of tests/e2e/lib.sh, kept under another name and called last: before it, the run's
# files are copied to the output directory, the sampler is stopped and, on a cluster that is not
# kind's, what this run installed is removed.
eval "e2e_cleanup() $(declare -f cleanup | tail -n +2)"
cleanup() {
  status=$?
  set +e
  [ -n "$SAMPLER" ] && kill "$SAMPLER" 2> /dev/null
  if [ -n "$OUT" ] && [ -d "$OUT" ]; then
    save_logs
    cp "$WORK"/log-*.txt "$OUT"/ 2> /dev/null
    cp "$WORK/seen.txt" "$OUT/seen.txt" 2> /dev/null
    if [ "$KIND_MODE" = 1 ] && [ "$CREATED" = 1 ]; then
      audit_all > "$OUT/audit-kurita.jsonl" 2> /dev/null
    fi
    echo "status=$status" >> "$OUT/run.txt"
  fi
  if [ "$KIND_MODE" = 0 ]; then
    [ "$INSTALLED" = 1 ] && h uninstall "$RELEASE" -n "$SYSTEM" --wait > /dev/null 2>&1
    for ns in ${MADE_NAMESPACES[@]+"${MADE_NAMESPACES[@]}"}; do
      k delete namespace "$ns" --wait=false > /dev/null 2>&1
    done
    [ "$MADE_INCIDENT_CRD" = 1 ] && k delete -f tests/e2e/incident-crd.yaml > /dev/null 2>&1
    [ "$MADE_REMEDIATION_CRD" = 1 ] && k delete crd "$REMEDIATIONS" > /dev/null 2>&1
  fi
  (exit "$status")
  e2e_cleanup
}

# A namespace of the run, recorded for the cleanup.
make_namespace() {
  k create namespace "$1" > /dev/null
  MADE_NAMESPACES+=("$1")
}

# The time now, in seconds with three decimals.
now() { python3 -I -c 'import time; print("%.3f" % time.time())'; }
# $1 - $2 in seconds, three decimals.
since() { python3 -I -c 'import sys; print("%.3f" % (float(sys.argv[1]) - float(sys.argv[2])))' \
  "$1" "$2"; }

# The sum of the leader's samples of metric family $1 whose labels hold $2 (all, without $2).
msum() {
  endpoint "$(holder)" metrics | awk -v m="$1" -v f="${2:-}" '
    ($1 == m || index($1, m "{") == 1) && (f == "" || index($1, f) > 0) { s += $2 }
    END { printf "%d\n", s }'
}
# The leader's metrics, kept as $OUT/metrics-$1.txt.
snapshot() { endpoint "$(holder)" metrics > "$OUT/metrics-$1.txt" 2> /dev/null || true; }

# The leader ready, with its ledger and its Incident source.
term_ready() {
  leader_ready && [ "$(lmetric kurita_ledger_ready 2> /dev/null)" = 1 ] &&
    [ "$(lmetric kurita_incident_source_ready 2> /dev/null)" = 1 ]
}

# The resident memory of kurita's process in each Pod running now, from the node's /proc in kind
# (VmHWM is the process's peak since it started, VmRSS its memory now), appended to
# $OUT/rss.txt with $1, the moment. Read before a process goes away, since its peak goes with it.
rss_read() {
  [ "$KIND_MODE" = 1 ] || return 0
  local pod pid line hwm rss
  for pod in $(kurita_pods); do
    pid=$(kurita_pid "$pod")
    line=$(docker exec "$CLUSTER-control-plane" cat "/proc/$pid/status" |
      awk '/^VmHWM:/ {h = $2} /^VmRSS:/ {r = $2} END {print h, r}')
    read -r hwm rss <<< "$line"
    echo "$1 pod=${pod##*-} VmHWM_kB=$hwm VmRSS_kB=$rss" >> "$OUT/rss.txt"
  done
}
# The highest VmHWM read in this run, in KiB.
rss_peak() {
  if [ -s "$OUT/rss.txt" ]; then
    sed -n 's/.*VmHWM_kB=\([0-9]*\).*/\1/p' "$OUT/rss.txt" | sort -n | tail -n 1
  else
    echo 0
  fi
}
# On a cluster that is not kind's: the kubelet's summary of kurita's container, its rssBytes
# every 2 s, the highest kept in $OUT/rss-sampled.txt. A sample, so the true peak can be higher.
start_sampler() {
  [ "$KIND_MODE" = 0 ] || return 0
  (
    peak=0
    while :; do
      for node in $(k -n "$SYSTEM" get pods -l app.kubernetes.io/name=kurita \
        -o jsonpath='{.items[*].spec.nodeName}' 2> /dev/null); do
        v=$(k get --raw "/api/v1/nodes/$node/proxy/stats/summary" 2> /dev/null |
          jq --arg ns "$SYSTEM" '[.pods[] | select(.podRef.namespace == $ns) | .containers[]
            | select(.name == "kurita") | .memory.rssBytes // 0] | max // 0' 2> /dev/null ||
          echo 0)
        [ "${v:-0}" -gt "$peak" ] && peak=$v && echo "$peak" > "$OUT/rss-sampled.txt"
      done
      sleep 2
    done
  ) &
  SAMPLER=$!
}

# kind only: the process ID, on the node, of kurita's container in Pod $1.
kurita_pid() {
  local id
  id=$(docker exec "$CLUSTER-control-plane" crictl ps -q --label "io.kubernetes.pod.name=$1" \
    --label io.kubernetes.container.name=kurita)
  [ -n "$id" ] || fail "no container kurita in the Pod $1"
  docker exec "$CLUSTER-control-plane" crictl inspect -o json "$id" | jq -r '.info.pid'
}

# kind only: rewrite the creationTimestamp of each etcd key read from standard input to $1 (a
# time as the API writes it), with the etcdctl of kind's own etcd container and the node's etcd
# client certificate. A client cannot set creationTimestamp through the API; this writes the
# stored object as the API server stored it, with only that field changed, and fails on a value
# that is not JSON. The API server sees each write as a change and sends it to its watchers.
# Prints how many it rewrote. The script goes to the node as an argument, so the keys keep
# docker exec's standard input.
age_keys() {
  local node id pid script
  node=$CLUSTER-control-plane
  id=$(docker exec "$node" crictl ps -q --name '^etcd$')
  [ -n "$id" ] || fail "no etcd container on the node"
  pid=$(docker exec "$node" crictl inspect -o json "$id" | jq -r '.info.pid')
  # read, not $(cat ...): bash 3.2 misparses a case pattern's ) inside $(...).
  IFS= read -r -d '' script << 'EOF' || true
set -eu
E=/proc/$1/root/usr/local/bin/etcdctl
P=/etc/kubernetes/pki/etcd
ctl() {
  "$E" --endpoints=https://127.0.0.1:2379 --cacert=$P/ca.crt \
    --cert=$P/healthcheck-client.crt --key=$P/healthcheck-client.key "$@"
}
n=0
while read -r key; do
  [ -n "$key" ] || continue
  v=$(ctl get --print-value-only "$key" < /dev/null)
  case "$v" in
    '{'*) ;;
    *) echo "the value of $key is not JSON" >&2; exit 1 ;;
  esac
  printf '%s' "$v" | sed "s/\"creationTimestamp\":\"[^\"]*\"/\"creationTimestamp\":\"$2\"/" |
    ctl put "$key" > /dev/null
  n=$((n + 1))
done
echo "$n"
EOF
  docker exec -i "$node" sh -c "$script" sh "$pid" "$1"
}
# kind only: the etcd keys under the prefix $1, one a line.
etcd_keys() {
  local node id pid
  node=$CLUSTER-control-plane
  id=$(docker exec "$node" crictl ps -q --name '^etcd$')
  pid=$(docker exec "$node" crictl inspect -o json "$id" | jq -r '.info.pid')
  docker exec "$node" sh -c 'P=/etc/kubernetes/pki/etcd; \
    "/proc/$1/root/usr/local/bin/etcdctl" --endpoints=https://127.0.0.1:2379 \
    --cacert=$P/ca.crt --cert=$P/healthcheck-client.crt --key=$P/healthcheck-client.key \
    get --prefix --keys-only "$2" | grep -v "^$"' sh "$pid" "$1"
}
# kind only: the bytes etcd stores for the key $1.
etcd_bytes() {
  local node id pid
  node=$CLUSTER-control-plane
  id=$(docker exec "$node" crictl ps -q --name '^etcd$')
  pid=$(docker exec "$node" crictl inspect -o json "$id" | jq -r '.info.pid')
  docker exec "$node" sh -c 'P=/etc/kubernetes/pki/etcd; \
    "/proc/$1/root/usr/local/bin/etcdctl" --endpoints=https://127.0.0.1:2379 \
    --cacert=$P/ca.crt --cert=$P/healthcheck-client.crt --key=$P/healthcheck-client.key \
    get --print-value-only "$2" | head -c -1 | wc -c' sh "$pid" "$1" | tr -d ' '
}

# kind only: a relist of kurita's watch of Incidents, forced from outside kurita. Docker
# Desktop's kernel is built without CONFIG_INET_DIAG_DESTROY, so `ss -K` closes no socket there,
# and an open watch with nothing to deliver sends no packet that a rule could reset. The cut is
# timed on the watch's own end instead. The leader's open watch ends at its timeoutSeconds, read
# from its request in the audit log. From 4 s before that end to 9 s after it, every connection
# of the leader's container to the API server's service address is refused with a TCP reset
# (iptables, in the container's network namespace, entered from the node). The renewal fails,
# the restart 5 s later fails before any event, and the stream lists again from its first page
# after its 60-second retry (docs/reference/incident-source.md). 13 s is under the Lease's renew
# deadline of 20 s, so the term goes on. Nothing in kurita is changed or signalled. Sets CUT_MS,
# the cut's start in milliseconds since the epoch, and records the watch's timeout.
force_relist() {
  local node pod pid ip rule watch wait_s
  node=$CLUSTER-control-plane
  pod=$(holder)
  pid=$(kurita_pid "$pod")
  ip=$(k -n default get service kubernetes -o jsonpath='{.spec.clusterIP}')
  [ -n "$ip" ] || fail "the service kubernetes has no cluster address"
  wait_s=-1
  for _ in 1 2 3; do
    watch=$(audit_all | jq -rs --arg p "$pod" '[.[] | select(.verb == "watch"
        and .objectRef.resource == "incidents" and .stage == "ResponseStarted"
        and (.user.extra["authentication.kubernetes.io/pod-name"][0] // "") == $p)]
      | last // empty
      | [.requestReceivedTimestamp, (.requestURI | capture("timeoutSeconds=(?<t>[0-9]+)").t)]
      | @tsv')
    [ -n "$watch" ] || fail "no watch of Incidents by $pod in the audit log"
    # Seconds until 4 s before the watch's end, both times in the node's clock.
    wait_s=$(python3 -I -c '
import datetime, sys
at, timeout = sys.argv[1].split("\t")
at = at.rstrip("Z")
fmt = "%Y-%m-%dT%H:%M:%S.%f" if "." in at else "%Y-%m-%dT%H:%M:%S"
t = datetime.datetime.strptime(at, fmt).replace(tzinfo=datetime.timezone.utc).timestamp()
print("%.3f" % (t + int(timeout) - 4 - float(sys.argv[2])))' \
      "$watch" "$(docker exec "$node" date +%s.%N)")
    # Too close to the end: the next watch's request is in the log 20 s from now.
    python3 -I -c 'import sys; sys.exit(0 if float(sys.argv[1]) >= 1 else 1)' "$wait_s" && break
    sleep 20
  done
  python3 -I -c 'import sys; sys.exit(0 if float(sys.argv[1]) >= 1 else 1)' "$wait_s" ||
    fail "no watch of Incidents by $pod far enough from its end"
  result relist_cut \
    "watch timeoutSeconds=${watch##*$'\t'}, cut from 4 s before its end to 9 s after it"
  sleep "$wait_s"
  rule=(OUTPUT -d "$ip" -p tcp -j REJECT --reject-with tcp-reset)
  CUT_MS=$(now_ms)
  docker exec "$node" nsenter -t "$pid" -n iptables -I "${rule[@]}"
  sleep 13
  docker exec "$node" nsenter -t "$pid" -n iptables -D "${rule[@]}"
}

# The Incident resource, the pinned copy of kausa's, unless the cluster has one: on a cluster
# that is not kind's, an existing one is used and never removed.
install_incident_crd() {
  if k get crd "$INCIDENTS" > /dev/null 2>&1; then
    [ "$KIND_MODE" = 0 ] || fail "a new kind cluster must not have $INCIDENTS"
    echo "The cluster's own $INCIDENTS is used, and left in place."
    return 0
  fi
  k apply -f tests/e2e/incident-crd.yaml > /dev/null
  MADE_INCIDENT_CRD=1
  k wait --for=condition=Established "crd/$INCIDENTS" --timeout=60s > /dev/null
}

# A List of $2 copies of the Incident in the JSON file $1, each with a new fingerprint and the
# name that goes with it, written to $3.
incident_copies() {
  python3 -I - "$1" "$2" > "$3" << 'EOF'
import copy, json, secrets, sys
base = json.load(open(sys.argv[1]))
first = base["metadata"]["name"].rsplit(".", 1)[1]
items = []
for _ in range(int(sys.argv[2])):
    item = copy.deepcopy(base)
    fp = secrets.token_hex(8)
    item["metadata"]["name"] = "kausa.%s.%s" % (fp, first)
    item["spec"]["fingerprint"] = fp
    items.append(item)
print(json.dumps({"apiVersion": "v1", "kind": "List", "items": items}))
EOF
}

# A List of $2 valid Remediations in namespace $1, created now by the operator, each a `none`
# with its own fingerprint and name, written to $3.
remediation_list() {
  python3 -I - "$1" "$2" > "$3" << 'EOF'
import json, secrets, sys, time, uuid
ns, n = sys.argv[1], int(sys.argv[2])
first = int(time.time()) - 60
at = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
items = []
for _ in range(n):
    fp = secrets.token_hex(8)
    items.append({
        "apiVersion": "kurita.fedeam.com/v1alpha1", "kind": "Remediation",
        "metadata": {"name": "kurita.%s.%d" % (fp, first), "namespace": ns},
        "spec": {
            "incident": {"name": "kausa.%s.%d" % (fp, first), "uid": str(uuid.uuid4()),
                         "detection": "D001", "fingerprint": fp},
            "target": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"},
            "action": "none", "reason": "not-reproduced", "mode": "proposed",
            "proposedAt": at, "preconditions": [], "decider": "table",
            "managedBy": "unknown"}})
print(json.dumps({"apiVersion": "v1", "kind": "List", "items": items}))
EOF
}

# The audit log's lines of the API server in kind, all of them (the policy keeps kurita's
# requests and the creates of Incidents).
audit_raw() {
  docker exec "$CLUSTER-control-plane" cat /var/log/kubernetes/audit.log 2> /dev/null || true
}
# jq's definition of ms: an audit time, with its microseconds, in milliseconds since the epoch.
JQ_MS='def ms: capture("^(?<s>[^.Z]+)(\\.(?<f>[0-9]+))?Z$")
  | ((.s + "Z" | fromdate) * 1000 + ((((.f // "0") + "000000")[0:6] | tonumber) / 1000));'
