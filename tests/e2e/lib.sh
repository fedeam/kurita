# shellcheck shell=bash disable=SC2034 # floor-ok: run.sh, which sources it, uses the constants
# The helpers of the end-to-end tests in kind: sourced by tests/e2e/run.sh from the repository
# root, never run. It defines fail and seen, the constants, k and h (kubectl and helm, always with
# the kind context, never the current one), the cleanup, and the helpers that read the cluster,
# the API server's audit log, kurita's log and its metrics. The functions read the globals when
# they are called. The scripts that source it use the constants it sets, which shellcheck cannot
# see here (SC2034).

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
