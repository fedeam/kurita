# shellcheck shell=bash disable=SC2034 # floor-ok: run.sh, which sources it, uses the constants
# The helpers of the end-to-end tests in kind: sourced by tests/e2e/run.sh, by
# tests/e2e/with-kausa.sh and by the measurements' tests/bench/lib.sh, from the repository root,
# never run. It defines fail and seen, the constants, k and h (kubectl and helm, always with the
# kind context, never the current one), the cleanup, the helpers that read the cluster, the API
# server's audit log, kurita's log and its metrics, and those that build kurita's image, create
# the kind cluster, install kurita's chart and make the crash-looping workloads and their
# Incidents. The functions read the globals when they are called. The scripts that source it use
# the constants it sets, which shellcheck cannot see here (SC2034).

fail() { echo "FAIL: $*" >&2; exit 1; }

# What a check saw: one line each, kept for the run's summary. Status codes, the shape of bodies
# and their reason, never their free text.
seen() {
  echo "SEEN: $*"
  echo "$*" >> "$WORK/seen.txt"
}

# Every name the tests create starts with this prefix: the cluster, the namespaces and the
# images built or tagged for the cluster.
PREFIX=kurita-e2e
SCOPE=${KURITA_E2E_SCOPE:-cluster}
CLUSTER=$PREFIX-$SCOPE
CONTEXT=kind-$CLUSTER
# The node image of kind v0.33.0, by digest, as kausa pins it (.github/workflows/e2e.yml).
NODE_DIGEST=sha256:099e049362a1526b2db71494e1947aae99bd16290d7c895f2b7ea312e3cbfaed
KIND_NODE_IMAGE=${KIND_NODE_IMAGE:-kindest/node:v1.36.4@$NODE_DIGEST}
# kurita's image, built from this checkout, and the helper image of the slow client and the Job
# of the inspect commands (python 3.12 on Alpine, by the digest of its multi-architecture index).
IMAGE=kurita:e2e
PYTHON_DIGEST=sha256:c5ba3deef00c7758561a0f03c26f44f10589263d40e732b8748e0d1f38f6dd89
PYTHON_PINNED=python:3.12-alpine@$PYTHON_DIGEST
PYTHON_IMAGE=$PREFIX/python:pinned
# The pull policy of the crash-looping Deployments, which run kurita's image: loaded into kind,
# never pulled.
PULL_POLICY=Never

# The API server's audit policy of the cluster create_cluster makes, from the repository root.
AUDIT_POLICY=tests/e2e/audit-policy.yaml

RELEASE=kurita
SYSTEM=$PREFIX-system
SA=kurita
SUBJECT=system:serviceaccount:$SYSTEM:$SA
LEASE=kurita-leader
READER=kurita-remediation-reader
GROUP=kurita.fedeam.com
REMEDIATIONS=remediations.$GROUP
INCIDENTS=incidents.kausa.fedeam.com
LEASES=leases.coordination.k8s.io
V1=/apis/$GROUP/v1alpha1

# The namespaces of the checks. In the namespaced scope kurita lists all of them but OTHER.
SHOP=$PREFIX-shop
GITOPS=$PREFIX-gitops
HOSTILE=$PREFIX-hostile
QUOTA=$PREFIX-quota
FORGED=$PREFIX-forged
WRITES=$PREFIX-writes
INSPECT=$PREFIX-inspect
INSPECTQ=$PREFIX-inspect-quota
BIG=$PREFIX-big
OTHER=$PREFIX-other
PROBE=$PREFIX-probe
NAMES=$PREFIX-names
WATCHED=("$SHOP" "$GITOPS" "$HOSTILE" "$QUOTA" "$FORGED" "$WRITES" "$INSPECT")
ALL_NAMESPACES=("$SYSTEM" "${WATCHED[@]}" "$INSPECTQ" "$BIG" "$OTHER" "$PROBE")

# The timings of the reference pages: docs/reference/leader-election.md (a crashed leader is
# replaced within 40 s) and docs/reference/incident-source.md (a missing resource is listed again
# after 60 s).
TAKEOVER_BOUND=40
SOURCE_RETRY=60

CREATED=0
SERVER=
WORK=$(mktemp -d)
# From here any exit, a failed check of a tool or a failed build too, runs the cleanup: it removes
# the temporary directory, and the cluster only if this run created it.
trap cleanup EXIT
trap 'exit 130' INT TERM
# A kubeconfig of the run's own, removed with the temporary directory: kind writes the cluster's
# context to it, not to yours, and leaves your current context alone.
export KUBECONFIG="$WORK/kubeconfig"

# The context must be the kind cluster's own: the name the tests build, present in the
# kubeconfig, and a cluster whose nodes kind made.
require_context() {
  case "$CONTEXT" in
    kind-"$PREFIX"-*) ;;
    *) fail "the context must be kind-$PREFIX-<scope>, not $CONTEXT" ;;
  esac
  kubectl config get-contexts -o name | grep -qxF "$CONTEXT" ||
    fail "the context $CONTEXT is not in the kubeconfig"
  provider=$(kubectl --context "$CONTEXT" get nodes \
    -o jsonpath='{range .items[*]}{.spec.providerID}{"\n"}{end}')
  [ -n "$provider" ] || fail "the cluster of $CONTEXT has no node"
  if printf '%s\n' "$provider" | grep -qv '^kind://'; then
    fail "the cluster of $CONTEXT is not a kind cluster (a node's providerID is not kind://)"
  fi
}

k() { kubectl --context "$CONTEXT" "$@"; }
h() { helm --kube-context "$CONTEXT" "$@"; }

save_logs() {
  for p in $(k -n "$SYSTEM" get pods -l app.kubernetes.io/name=kurita -o name 2>/dev/null); do
    k -n "$SYSTEM" logs "$p" > "$WORK/log-${p#pod/}.txt" 2>/dev/null || true
  done
}

cleanup() {
  status=$?
  if [ "$status" -ne 0 ] && [ "$CREATED" = 1 ]; then
    for p in $(k -n "$SYSTEM" get pods -l app.kubernetes.io/name=kurita -o name 2>/dev/null); do
      echo "--- kurita's log: $p" >&2
      k -n "$SYSTEM" logs "$p" --tail=100 >&2 || true
    done
    echo "--- Remediations" >&2
    k get "$REMEDIATIONS" -A >&2 || true
  fi
  # Only the cluster this run created: one that existed before is never deleted.
  if [ "$CREATED" = 1 ]; then
    kind delete cluster --name "$CLUSTER" >/dev/null 2>&1 || true
  fi
  if [ -s "$WORK/seen.txt" ]; then
    echo "--- What the checks saw ($SCOPE scope)"
    cat "$WORK/seen.txt"
  fi
  rm -rf "$WORK"
  exit "$status"
}

# A time as the API writes it, from Unix seconds.
iso() {
  python3 -I -c 'import sys, time
print(time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(int(sys.argv[1]))))' "$1"
}
# A new fingerprint: 16 lowercase hexadecimal digits.
new_fp() { python3 -I -c 'import secrets; print(secrets.token_hex(8))'; }

# Wait up to $1 seconds for the command after it to succeed.
wait_for() {
  limit=$1
  shift
  for _ in $(seq 1 "$limit"); do
    "$@" && return 0
    sleep 1
  done
  return 1
}

# kurita's Pods, by name.
kurita_pods() {
  k -n "$SYSTEM" get pods -l app.kubernetes.io/name=kurita \
    --field-selector=status.phase=Running -o jsonpath='{.items[*].metadata.name}'
}
holder() { k -n "$SYSTEM" get lease "$LEASE" -o jsonpath='{.spec.holderIdentity}'; }

# A Pod's endpoint, through the API server's proxy: $1 the Pod, $2 the path.
endpoint() { k get --raw "/api/v1/namespaces/$SYSTEM/pods/$1:9090/proxy/$2"; }
# The value of a sample of the Pod $1's metrics: $2 the name with its labels, as exposed.
metric() {
  endpoint "$1" metrics |
    awk -v m="$2" '$1 == m { print $2; found = 1 } END { if (!found) print 0 }'
}
# The leader's metric, for the checks that run with one replica.
lmetric() { metric "$(holder)" "$1"; }

# kurita's log, from every Pod running now and every log saved before a Pod went away.
kurita_log() {
  save_logs
  cat "$WORK"/log-*.txt 2>/dev/null || true
}
# The lines of kurita's log whose msg is $1.
log_lines() { kurita_log | jq -c --arg m "$1" 'select(.msg == $m)' 2>/dev/null || true; }

# The API server's audit log (tests/e2e/audit-policy.yaml): the requests sent with a token of the
# release namespace's service accounts. audit keeps kurita's own, by its user and without the
# requests the checks send with its token through curl.
audit_all() {
  docker exec "$CLUSTER-control-plane" cat /var/log/kubernetes/audit.log 2>/dev/null |
    jq -c --arg u "$SUBJECT" 'select(.user.username == $u)'
}
audit() { audit_all | jq -c 'select((.userAgent // "") | startswith("curl/") | not)'; }
# kurita's requests of verb $1 on resource $2, optionally in namespace $3 and with status $4.
audit_count() {
  audit | jq -s --arg v "$1" --arg r "$2" --arg n "${3:-}" --arg c "${4:-}" \
    '[.[] | select(.verb == $v and .objectRef.resource == $r
        and ($n == "" or .objectRef.namespace == $n)
        and ($c == "" or ((.responseStatus.code // 0) | tostring) == $c))] | length'
}

# The Remediations and the Events kurita wrote in namespace $1.
remediations_in() { k -n "$1" get "$REMEDIATIONS" -o json | jq '.items | length'; }
kurita_events_in() {
  k -n "$1" get events -o json |
    jq '[.items[] | select(.source.component == "kurita" and .reason == "Proposed")] | length'
}

# Requests sent as kurita's service account, straight to the API server with curl, for the checks
# that need the raw status and body of a request and its URL exactly as written: a token of the
# service account in a header file, never on a command line, and the cluster's CA.
start_api() {
  SERVER=$(kubectl config view -o "jsonpath={.clusters[?(@.name==\"$CONTEXT\")].cluster.server}")
  [ -n "$SERVER" ] || fail "the kubeconfig names no server for $CONTEXT"
  k -n default get configmap kube-root-ca.crt -o 'jsonpath={.data.ca\.crt}' > "$WORK/ca.crt"
  umask 077
  token=$(k -n "$SYSTEM" create token "$SA" --duration=1h)
  printf 'Authorization: Bearer %s\n' "$token" > "$WORK/auth.header"
  token=
  umask 022
}
# One request: $1 the method, $2 the path and query, $3 a body file or "". Prints the status, then
# writes the body to $WORK/body.json.
raw() {
  set -- "$1" "$2" "${3:-}"
  if [ -n "$3" ]; then
    curl -sS --cacert "$WORK/ca.crt" -H "@$WORK/auth.header" -o "$WORK/body.json" \
      -w '%{http_code}' -X "$1" -H 'Content-Type: application/json' --data-binary "@$3" \
      "$SERVER$2"
  else
    curl -sS --cacert "$WORK/ca.crt" -H "@$WORK/auth.header" -o "$WORK/body.json" \
      -w '%{http_code}' -X "$1" "$SERVER$2"
  fi
}
# The shape of the last body: its kind, its keys, and a Status's reason and code, and the reasons
# of its causes.
body_shape() {
  jq -c '{kind, keys: keys, reason: (.reason // null), code: (.code // null),
    causes: ([.details.causes[]?.reason] | unique)}' "$WORK/body.json" 2>/dev/null ||
    echo '"not JSON"'
}
# The messages of the last body's causes, one a line.
body_messages() { jq -r '.details.causes[]?.message' "$WORK/body.json" 2>/dev/null || true; }

# kubectl auth can-i as kurita's service account: true on `yes`, false on `no`. Anything else, an
# error, an empty answer or a resource the server does not have, fails the run with what it got:
# a row the API server could not answer is not a refusal.
can() {
  ans=$(k auth can-i "$@" --as "$SUBJECT" 2> "$WORK/can.err") || true
  if grep -q "doesn't have a resource type" "$WORK/can.err"; then
    fail "can-i $*: the server has no such resource: $(tr '\n' ' ' < "$WORK/can.err" |
      head -c 200)"
  fi
  case "$ans" in
    yes) return 0 ;;
    no) return 1 ;;
    *) fail "can-i $*: neither yes nor no, got '${ans:-nothing}':" \
      "$(tr '\n' ' ' < "$WORK/can.err" | head -c 200)" ;;
  esac
}

# ---------------------------------------------------------------------------------------------
# The cluster and the workloads, shared by tests/e2e/run.sh and tests/bench/.

# The scope's cluster name must be free: a cluster of that name that exists already is an error,
# never deleted. kind's own answer is checked first, so a kind that cannot list its clusters stops
# the run rather than passing for an empty list.
require_free_name() {
  if ! clusters=$(kind get clusters 2> "$WORK/kind.err"); then
    fail "kind get clusters failed: $(tr '\n' ' ' < "$WORK/kind.err" | head -c 200)"
  fi
  if grep -qxF "$CLUSTER" <<< "$clusters"; then
    fail "a kind cluster named $CLUSTER exists: delete it, the tests create their own"
  fi
}

create_cluster() {
  # Again, since the image build takes minutes.
  require_free_name
  cat > "$WORK/kind.yaml" << EOF
kind: Cluster
apiVersion: kind.x-k8s.io/v1alpha4
nodes:
  - role: control-plane
    extraMounts:
      - hostPath: $PWD/$AUDIT_POLICY
        containerPath: /etc/kubernetes/policies/audit-policy.yaml
        readOnly: true
    kubeadmConfigPatches:
      - |
        kind: ClusterConfiguration
        apiServer:
          extraArgs:
            - name: audit-log-path
              value: /var/log/kubernetes/audit.log
            - name: audit-policy-file
              value: /etc/kubernetes/policies/audit-policy.yaml
          extraVolumes:
            - name: audit-policies
              hostPath: /etc/kubernetes/policies
              mountPath: /etc/kubernetes/policies
              readOnly: true
              pathType: DirectoryOrCreate
            - name: audit-logs
              hostPath: /var/log/kubernetes
              mountPath: /var/log/kubernetes
              readOnly: false
              pathType: DirectoryOrCreate
EOF
  kind create cluster --name "$CLUSTER" --image "$KIND_NODE_IMAGE" --config "$WORK/kind.yaml" \
    --wait 180s
  # Only now, after a create that succeeded, is the cluster this run's to delete.
  CREATED=1
  require_context
  node=$(k get nodes -o jsonpath='{.items[0].status.nodeInfo.kubeletVersion}')
  client=$(kubectl version --client -o json | jq -r .clientVersion.gitVersion)
  seen "cluster: kind node $node, kubectl client $client"
}

leader_ready() {
  p=$(holder)
  [ -n "$p" ] && [ "$(endpoint "$p" readyz 2> /dev/null)" = ready ]
}

# kurita's image, built from this checkout, and the helper image, tagged for the cluster. The
# helper image is pulled by its digest only when the daemon does not hold it.
build_images() {
  docker build --target runtime -t "$IMAGE" .
  if ! docker image inspect "$PYTHON_PINNED" > /dev/null 2>&1; then
    docker pull --quiet "$PYTHON_PINNED" > /dev/null
  fi
  docker tag "$PYTHON_PINNED" "$PYTHON_IMAGE"
}

load_images() {
  kind load docker-image --name "$CLUSTER" "$IMAGE" "$PYTHON_IMAGE"
}

# The chart, from this checkout, with the image built above.
install_kurita() {
  args=(--namespace "$SYSTEM" --set image.repository=kurita --set image.tag=e2e
    --set image.pullPolicy=Never --set "rbac.scope=$SCOPE")
  if [ "$SCOPE" = namespaced ]; then
    args+=(--set "rbac.namespaces={$(IFS=,; echo "${WATCHED[*]}")}")
  fi
  h upgrade --install "$RELEASE" charts/kurita "${args[@]}" "$@" --wait --timeout 180s > /dev/null
}

# A Deployment whose one container exits at once, kurita's own image given an argument it does
# not take: $1 namespace, $2 name, $3 container, $4 the Deployment's annotations, $5 and $6 the
# Pod's extra labels and annotations (JSON objects).
crashloop() {
  # The empty object from a variable: bash 3.2, macOS's, keeps the backslash of "${4:-{\}}".
  none='{}'
  jq -n --arg ns "$1" --arg name "$2" --arg c "$3" --arg image "$IMAGE" --arg pull "$PULL_POLICY" \
    --argjson da "${4:-$none}" --argjson pl "${5:-$none}" --argjson pa "${6:-$none}" '{
      apiVersion: "apps/v1", kind: "Deployment",
      metadata: {name: $name, namespace: $ns, annotations: $da},
      spec: {replicas: 1, selector: {matchLabels: {app: $name}},
        template: {metadata: {labels: ({app: $name} + $pl), annotations: $pa},
          spec: {containers: [{name: $c, image: $image, imagePullPolicy: $pull,
            args: ["e2e-no-such-argument"],
            resources: {requests: {cpu: "5m", memory: "8Mi"}, limits: {memory: "32Mi"}}}]}}}}' |
    k apply -f - > /dev/null
}

# The Pod of Deployment $2 in $1 crash-looping as kausa's D001 and kurita's live check see it:
# waiting in CrashLoopBackOff after an exit, or terminated, not Completed, after a restart. On
# kind's v1.36.4 node the kubelet can leave the container `terminated` for the whole back-off,
# for minutes, rather than `waiting` in CrashLoopBackOff.
crashlooping() {
  k -n "$1" get pods -l "app=$2" -o json | jq -e '[.items[] | select(.metadata.deletionTimestamp
    == null) | .status.containerStatuses[]? | select((.state.waiting.reason == "CrashLoopBackOff"
    and .lastState.terminated.exitCode != null) or (.state.terminated.reason // "Completed"
    | . != "Completed") and .restartCount >= 1)] | length == 1' > /dev/null
}

# A D001 Incident about Deployment $2 in $1, from its crash-looping Pod as it is now, with
# fingerprint $3 and the Incident's extra metadata $4 (a JSON object). Writes it to
# $WORK/incident-$1.json and prints nothing.
incident_for() {
  ns=$1 name=$2 fp=$3 meta=${4:-'{}'}
  pod=$(k -n "$ns" get pods -l "app=$name" -o json |
    jq -c '[.items[] | select(.metadata.deletionTimestamp == null)][0]')
  rs=$(jq -r '.metadata.ownerReferences[0].name' <<< "$pod")
  rev=$(k -n "$ns" get rs "$rs" -o json |
    jq -r '.metadata.annotations["deployment.kubernetes.io/revision"]')
  dep_uid=$(k -n "$ns" get deployment "$name" -o 'jsonpath={.metadata.uid}')
  first=$(($(date +%s) - 120))
  jq -n --arg ns "$ns" --arg fp "$fp" --arg first "$first" --arg fs "$(iso "$first")" \
    --arg st "$(iso $((first + 30)))" --arg dep "$name" --arg duid "$dep_uid" \
    --arg rev "$rev" --argjson pod "$pod" --argjson meta "$meta" '{
      apiVersion: "kausa.fedeam.com/v1alpha1", kind: "Incident",
      metadata: ({name: "kausa.\($fp).\($first)", namespace: $ns} + $meta),
      spec: {detection: "D001", fingerprint: $fp, firstSeen: $fs, settledAt: $st,
        object: {apiVersion: "apps/v1", kind: "Deployment", name: $dep, uid: $duid},
        facts: {reason: "CrashLoopBackOff",
          exitCode: $pod.status.containerStatuses[0].lastState.terminated.exitCode,
          container: $pod.status.containerStatuses[0].name,
          podsSeen: 1, podsSeenIsMinimum: false, podsNow: 1},
        sample: {pod: {name: $pod.metadata.name, uid: $pod.metadata.uid},
          controller: {kind: "ReplicaSet", uid: $pod.metadata.ownerReferences[0].uid,
            revision: ($rev | tonumber)}},
        missing: []}}' > "$WORK/incident-$ns.json"
}
incident_name() { jq -r .metadata.name "$WORK/incident-$1.json"; }
record_name() { incident_name "$1" | sed 's/^kausa\./kurita./'; }

# A crash-looping Deployment in $1 and its Incident, created; waits for the Pod to crash-loop.
crash_and_report() {
  ns=$1 container=$2 dep_annotations=$3 pod_labels=$4 pod_annotations=$5 meta=$6
  crashloop "$ns" web "$container" "$dep_annotations" "$pod_labels" "$pod_annotations"
  if ! wait_for 150 crashlooping "$ns" web; then
    k -n "$ns" get deployment,replicaset,pods -o wide >&2 || true
    k -n "$ns" get pods -o json | jq -c '.items[] | {name: .metadata.name,
      statuses: [.status.containerStatuses[]? | {state, lastState, restartCount}]}' >&2 || true
    k -n "$ns" get events -o json | jq -c '.items[] | {reason, message}' | tail -n 20 >&2 || true
    fail "the Deployment web in $ns did not crash-loop"
  fi
  incident_for "$ns" web "$(new_fp)" "$meta"
  k create -f "$WORK/incident-$ns.json" > /dev/null
}

# A copy of the object in the JSON file $1, named $2, with $3 long labels added, written to
# $WORK/big.json: the largest objects the API server takes.
big_body() {
  python3 -I - "$1" "$2" "$3" > "$WORK/big.json" << 'EOF'
import json, sys
base = json.load(open(sys.argv[1]))
n = int(sys.argv[3])
base["metadata"]["name"] = sys.argv[2]
base["metadata"]["labels"] = {
    "l%05d.%s.example/%s" % (i, "p" * 40, "n" * 60): "v" * 63 for i in range(n)}
print(json.dumps(base))
EOF
}
