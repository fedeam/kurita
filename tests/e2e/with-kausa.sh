#!/usr/bin/env bash
# The end-to-end tests with kausa (docs/how-to/run-the-kind-tests.md, "With kausa"): kurita next to
# the project that detects the failures and writes the Incidents, in a kind cluster this script
# creates and deletes. kausa is installed from its own chart and image, given by two variables:
#
#   KAUSA_SRC    a checkout of kausa; its chart (charts/kausa) and its webhook receiver
#                (tests/e2e/fake_endpoint.py) are used as they are, never changed
#   KAUSA_IMAGE  kausa's image of that checkout, repository:tag, in the local Docker daemon; loaded
#                into kind, never pulled or built here
#
# kausa runs with incidents.enabled, incidents.reportRemediations and its json notifications on,
# posted to its own receiver, run unchanged in the cluster: it only records what it gets; the
# checks turn incidents.reportEnd on too (kausa's ADR 0029, the closed and outcome messages). Then
# kurita is installed as tests/e2e/run.sh installs it. tests/e2e/incident-crd.yaml is not applied:
# the Incident resource comes from kausa's chart, and the run fails if its schema differs from
# that file's.
#
# Usage: with-kausa.sh            the checks, in the scope of KURITA_E2E_SCOPE (cluster, namespaced)
#        with-kausa.sh bar10 [--jobs N] [--interval S]
#                                 ADR 0008's bar 10, cluster scope only: about 2 h 10 min with the
#                                 defaults (520 Jobs a phase, one every 6 s)
#
# It touches nothing but the kind cluster kurita-e2e-kausa-<scope> (kurita-e2e-kausa-bar10 for
# bar10), through its context passed to every kubectl and helm, and the images kurita:e2e,
# kurita-e2e/python:pinned and KAUSA_IMAGE. A cluster of that name that exists already is an
# error, never deleted. The cluster is deleted at the end, and on failure.
set -euo pipefail

cd "$(dirname "$0")/../.."
# shellcheck source=tests/e2e/lib.sh
. tests/e2e/lib.sh

MODE=checks
JOBS=520
INTERVAL=6
number() { [[ ${2:-} =~ ^[1-9][0-9]*$ ]] || fail "$1 needs a positive whole number"; }
while [ $# -gt 0 ]; do
  case $1 in
    bar10) MODE=bar10 ;;
    --jobs) number "$1" "${2:-}"; JOBS=$2; shift ;;
    --interval) number "$1" "${2:-}"; INTERVAL=$2; shift ;;
    *) fail "unknown argument $1: with-kausa.sh [bar10 [--jobs N] [--interval S]]" ;;
  esac
  shift
done

case "$SCOPE" in
  cluster | namespaced) ;;
  *) fail "KURITA_E2E_SCOPE must be cluster or namespaced, not $SCOPE" ;;
esac
if [ "$MODE" = bar10 ]; then
  [ "$SCOPE" = cluster ] || fail "bar10 runs in the cluster scope only"
  CLUSTER=$PREFIX-kausa-bar10
else
  CLUSTER=$PREFIX-kausa-$SCOPE
fi
CONTEXT=kind-$CLUSTER
for tool in docker kind kubectl helm jq curl python3 git; do
  command -v "$tool" > /dev/null || fail "$tool is needed"
done

KAUSA_SRC=${KAUSA_SRC:-}
KAUSA_IMAGE=${KAUSA_IMAGE:-}
[ -n "$KAUSA_SRC" ] || fail "KAUSA_SRC must name a checkout of kausa"
[ -n "$KAUSA_IMAGE" ] || fail "KAUSA_IMAGE must name kausa's image, repository:tag"
[[ "$KAUSA_IMAGE" =~ ^[a-z0-9./_-]+:[A-Za-z0-9._-]+$ ]] ||
  fail "KAUSA_IMAGE must be repository:tag"
KAUSA_CHART=$KAUSA_SRC/charts/kausa
RECEIVER_SCRIPT=$KAUSA_SRC/tests/e2e/fake_endpoint.py
[ -f "$KAUSA_CHART/Chart.yaml" ] || fail "no kausa chart at $KAUSA_CHART"
[ -f "$RECEIVER_SCRIPT" ] || fail "no kausa receiver at $RECEIVER_SCRIPT"
KAUSA_COMMIT=$(git -C "$KAUSA_SRC" rev-parse HEAD)
# The version kausa's messages carry: its chart's appVersion, the binary's.
KAUSA_VERSION=$(sed -n 's/^appVersion: *"\{0,1\}\([^"]*\)"\{0,1\}$/\1/p' "$KAUSA_CHART/Chart.yaml")
[ -n "$KAUSA_VERSION" ] || fail "no appVersion in $KAUSA_CHART/Chart.yaml"

KAUSA_NS=$PREFIX-kausa
KAUSA_SUBJECT=system:serviceaccount:$KAUSA_NS:kausa
INCIDENT_READER=kausa-incident-reader
SCENARIO_SA=scenario
SCENARIO=system:serviceaccount:$SHOP:$SCENARIO_SA
JOBS_NS=$PREFIX-jobs
# The namespace of the end report's checks, which both watch in the namespaced scope.
ENDS=$PREFIX-ends
WATCHED+=("$ENDS")
ALL_NAMESPACES+=("$ENDS")
# kausa's bounds this run checks (kausa's ADR 0028): its table of created Incidents, the sweep's
# deadline, and how long an Event is fresh enough to be detected after a start.
TABLE=500
SWEEP_TIME=30
FRESH=600
# kausa sweeps the Incidents at the start of each term and then once SWEEP_INTERVAL has passed
# since the last sweep began (kausa's SWEEP_INTERVAL); a sweep that deletes nothing logs nothing.
SWEEP_INTERVAL=3600
# The timing constraint of bar10: a phase's Jobs, after the 60 s that follow a restart of kausa,
# end inside kausa's hour between sweeps, so that a count past 500 is read before any sweep can
# run (job_phase), and the sweep that brings it back is seen wherever it runs (restart_kausa).
[ "$MODE" != bar10 ] || [ $((60 + JOBS * INTERVAL)) -lt "$SWEEP_INTERVAL" ] ||
  fail "bar10: 60 s plus --jobs times --interval must stay under $SWEEP_INTERVAL s"

# The cleanup of tests/e2e/lib.sh, called last: before it, on failure, kausa's log.
eval "e2e_cleanup() $(declare -f cleanup | tail -n +2)"
cleanup() {
  status=$?
  set +e
  if [ "$status" -ne 0 ] && [ "$CREATED" = 1 ]; then
    echo "--- kausa's log" >&2
    k -n "$KAUSA_NS" logs deployment/kausa --tail=100 >&2
    echo "--- Incidents" >&2
    k get "$INCIDENTS" -A >&2
  fi
  (exit "$status")
  e2e_cleanup
}

# ---------------------------------------------------------------------------------------------
# kausa, its receiver, and what they say.

# kausa's receiver, run unchanged from KAUSA_SRC in kausa's namespace: it answers the first
# notification 503 and every later one 200, and appends each to /work/hooks.jsonl.
install_receiver() {
  k -n "$KAUSA_NS" create configmap receiver --from-file=fake_endpoint.py="$RECEIVER_SCRIPT" \
    > /dev/null
  jq -n --arg ns "$KAUSA_NS" --arg image "$PYTHON_IMAGE" '[{
      apiVersion: "apps/v1", kind: "Deployment", metadata: {name: "receiver", namespace: $ns},
      spec: {replicas: 1, selector: {matchLabels: {app: "receiver"}},
        template: {metadata: {labels: {app: "receiver"}},
          spec: {securityContext: {runAsNonRoot: true, runAsUser: 65532, runAsGroup: 65532},
            containers: [{name: "receiver", image: $image, imagePullPolicy: "Never",
              command: ["python3", "-I", "/receiver/fake_endpoint.py", "--port", "8080",
                "--log", "/work/requests.jsonl", "--hook-log", "/work/hooks.jsonl"],
              ports: [{containerPort: 8080}],
              readinessProbe: {tcpSocket: {port: 8080}, periodSeconds: 2},
              resources: {requests: {cpu: "5m", memory: "16Mi"}, limits: {memory: "64Mi"}},
              volumeMounts: [{name: "script", mountPath: "/receiver", readOnly: true},
                {name: "work", mountPath: "/work"}]}],
            volumes: [{name: "script", configMap: {name: "receiver"}},
              {name: "work", emptyDir: {}}]}}}},
    {apiVersion: "v1", kind: "Service", metadata: {name: "receiver", namespace: $ns},
      spec: {selector: {app: "receiver"}, ports: [{port: 8080, targetPort: 8080}]}}]
    | {apiVersion: "v1", kind: "List", items: .}' | k apply -f - > /dev/null
  k -n "$KAUSA_NS" rollout status deployment/receiver --timeout 120s > /dev/null
  # The webhook's URL goes from a file into the Secret, never to the output.
  printf 'http://receiver.%s.svc:8080/hook/e2e' "$KAUSA_NS" > "$WORK/notify-url"
  k -n "$KAUSA_NS" create secret generic kausa-notify --from-file=url="$WORK/notify-url" \
    > /dev/null
}

# kausa's chart from KAUSA_SRC with KAUSA_IMAGE, in the run's scope: in the namespaced scope over
# the namespaces kurita watches. $@ more helm arguments.
install_kausa() {
  args=(--namespace "$KAUSA_NS" --set "image.repository=${KAUSA_IMAGE%:*}"
    --set "image.tag=${KAUSA_IMAGE##*:}" --set image.pullPolicy=Never --set "rbac.scope=$SCOPE"
    --set incidents.enabled=true --set incidents.reportRemediations=true
    --set notifications.enabled=true --set notifications.format=json
    --set notifications.existingSecret=kausa-notify --set notifications.allowHttp=true
    --set settleSeconds=10)
  if [ "$SCOPE" = namespaced ]; then
    args+=(--set "rbac.namespaces={$(IFS=,; echo "${WATCHED[*]}")}")
  fi
  h upgrade --install kausa "$KAUSA_CHART" "${args[@]}" "$@" --wait --timeout 180s > /dev/null
}

# kausa's running Pod that is not going away.
kausa_pod() {
  k -n "$KAUSA_NS" get pods -l app.kubernetes.io/name=kausa \
    --field-selector=status.phase=Running -o json |
    jq -r '[.items[] | select(.metadata.deletionTimestamp == null)
      | .metadata.name] | first // ""'
}
kausa_metrics() {
  k get --raw "/api/v1/namespaces/$KAUSA_NS/pods/$(kausa_pod):9090/proxy/metrics"
}
# The sum of the samples of metric family $1 whose line holds $2 (all of them without $2), read
# from the standard input.
fsum() {
  awk -v m="$1" -v f="${2:-}" '($1 == m || index($1, m "{") == 1) && (f == "" ||
    index($1, f) > 0) { s += $2 } END { printf "%d\n", s }'
}
ksum() { kausa_metrics | fsum "$@"; }
# The same of the leader of kurita.
rsum() { endpoint "$(holder)" metrics | fsum "$@"; }
kausa_log() { k -n "$KAUSA_NS" logs "pod/$(kausa_pod)"; }
# The number of lines of kausa's log whose msg is $1.
kausa_lines() { kausa_log | jq -c --arg m "$1" 'select(.msg == $m)' 2> /dev/null | wc -l |
  tr -d ' '; }

# The receiver's hook log, and the bodies it answered 200, one a line.
hooks_all() { k -n "$KAUSA_NS" exec deployment/receiver -- cat /work/hooks.jsonl 2> /dev/null ||
  true; }
hook_bodies() { hooks_all | jq -c 'select(.status == 200) | .body | fromjson' 2> /dev/null ||
  true; }
# The bodies of type $1 about the object named $3 in namespace $2.
hooks_of() {
  hook_bodies | jq -c --arg t "$1" --arg ns "$2" --arg n "$3" \
    'select(.type == $t and .object.namespace == $ns and .object.name == $n)'
}
hooks_count() { hooks_of "$@" | wc -l | tr -d ' '; }
has_hook() { [ "$(hooks_count "$@")" -ge 1 ]; }

# kausa's Incident about the object named $2 in namespace $1, when there is exactly one, written
# to $WORK/kincident-$2.json.
incident_about() {
  k -n "$1" get "$INCIDENTS" -o json |
    jq -e --arg n "$2" '[.items[] | select(.spec.object.name == $n)] | select(length == 1)
      | .[0]' > "$WORK/kincident-$2.json" 2> /dev/null
}
incidents_about() {
  k -n "$1" get "$INCIDENTS" -o json |
    jq --arg n "$2" '[.items[] | select(.spec.object.name == $n)] | length'
}
# kubectl auth can-i as kausa's service account, strict as lib.sh's can.
can_kausa() { SUBJECT=$KAUSA_SUBJECT can "$@"; }

# A Remediation as kurita's schema takes it, proposing needs-human, about the Incident in the
# file $1, in namespace $2, at time $3; with $4 and $5, the fingerprint and the UID of an
# Incident kausa never created, in place of the file's.
hand_record() {
  jq --arg ns "$2" --arg at "$3" --arg fp "${4:-}" --arg uid "${5:-}" '
    (if $fp == "" then .metadata.name
     else "kausa.\($fp).\(.metadata.name | split(".") | last)" end) as $iname
    | {apiVersion: "kurita.fedeam.com/v1alpha1", kind: "Remediation",
      metadata: {name: ("kurita." + ($iname | ltrimstr("kausa."))), namespace: $ns},
      spec: {incident: {name: $iname,
          uid: (if $uid == "" then .metadata.uid else $uid end),
          detection: .spec.detection,
          fingerprint: (if $fp == "" then .spec.fingerprint else $fp end)},
        target: .spec.object, action: "needs-human", reason: "no-safe-action",
        mode: "proposed", proposedAt: $at, preconditions: [], decider: "table"}}' "$1"
}

# Seconds since $1 (Unix seconds).
took() { echo $(($(date +%s) - $1)); }

# ---------------------------------------------------------------------------------------------
# The checks.

# The Incident resource is kausa's chart's: its schema must equal tests/e2e/incident-crd.yaml's.
check_crd() {
  k get crd "$INCIDENTS" -o json | jq -S '[.spec.versions[] | {name, schema}]' \
    > "$WORK/crd-live.json"
  k create --dry-run=client -o json -f tests/e2e/incident-crd.yaml |
    jq -S '[.spec.versions[] | {name, schema}]' > "$WORK/crd-file.json"
  if ! diff -q "$WORK/crd-live.json" "$WORK/crd-file.json" > /dev/null; then
    jq -n -c --slurpfile a "$WORK/crd-live.json" --slurpfile b "$WORK/crd-file.json" \
      '[($a[0] | paths(scalars)) as $p | select(($a[0] | getpath($p)) != ($b[0] | getpath($p)))
        | $p] + [($b[0] | paths(scalars)) as $p | select(($a[0] | getpath($p))
        != ($b[0] | getpath($p))) | $p] | unique | .[:10]' >&2
    fail "the schema of $INCIDENTS from kausa's chart differs from tests/e2e/incident-crd.yaml's"
  fi
  seen "crd: the schema of $INCIDENTS from kausa's chart at ${KAUSA_COMMIT:0:7} equals" \
    "tests/e2e/incident-crd.yaml's ($(jq '.[0].schema | tostring | length' \
    "$WORK/crd-live.json") bytes of JSON)"
}

source_ready() { [ "$(ksum kausa_remediation_source_ready)" = 1 ]; }

# kausa before kurita's resource exists, and after kurita's install.
check_source() {
  [ "$(ksum kausa_remediation_source_ready)" = 0 ] ||
    fail "kausa_remediation_source_ready must be 0 before kurita's resource exists"
  missing=$(kausa_lines "remediation source missing")
  t=$(date +%s)
  # One replica: check_by_hand stops it and starts it again.
  install_kurita --set replicaCount=1
  installed=$(took "$t")
  t=$(date +%s)
  wait_for 90 leader_ready || fail "no replica of kurita became leader and ready"
  ready=$(took "$t")
  t=$(date +%s)
  wait_for 60 source_ready ||
    fail "kausa_remediation_source_ready must be 1 within 60 s of kurita's install"
  seen "source: before kurita, kausa_remediation_source_ready 0 and $missing 'remediation" \
    "source missing' line(s); kurita installed in ${installed} s, leader ready ${ready} s" \
    "later; kausa's gauge 1 after $(took "$t") s more"
}

# Who may write what: kurita never an Incident, kausa never a Remediation, neither a Secret or a
# ConfigMap; with a row each that must be yes, so that a no is a refusal and not a broken probe.
check_writers() {
  can list "$INCIDENTS" -n "$SHOP" || fail "kurita must list incidents in $SHOP"
  can_kausa create "$INCIDENTS" -n "$SHOP" || fail "kausa must create incidents in $SHOP"
  can_kausa list "$REMEDIATIONS" -n "$SHOP" || fail "kausa must list remediations in $SHOP"
  rows=0
  for where in "$SHOP" "$SYSTEM" "$KAUSA_NS" all; do
    if [ "$where" = all ]; then w=(-A); else w=(-n "$where"); fi
    for v in create update patch delete deletecollection; do
      ! can "$v" "$INCIDENTS" "${w[@]}" || fail "kurita must not $v incidents (${w[*]})"
      ! can_kausa "$v" "$REMEDIATIONS" "${w[@]}" ||
        fail "kausa must not $v remediations (${w[*]})"
      rows=$((rows + 2))
    done
    for v in update patch; do
      ! can "$v" "$INCIDENTS" --subresource=status "${w[@]}" ||
        fail "kurita must not $v incidents/status (${w[*]})"
      ! can_kausa "$v" "$REMEDIATIONS" --subresource=status "${w[@]}" ||
        fail "kausa must not $v remediations/status (${w[*]})"
      rows=$((rows + 2))
    done
    for r in secrets configmaps; do
      for v in get list watch; do
        ! can "$v" "$r" "${w[@]}" || fail "kurita must not $v $r (${w[*]})"
        ! can_kausa "$v" "$r" "${w[@]}" || fail "kausa must not $v $r (${w[*]})"
        rows=$((rows + 2))
      done
    done
  done
  seen "writers ($SCOPE): $rows rows no: kurita create/update/patch/delete/deletecollection" \
    "incidents and update/patch incidents/status, kausa the same on remediations, neither" \
    "get/list/watch secrets or configmaps, in the workload's, kurita's and kausa's namespaces" \
    "and across all; kurita lists incidents, kausa creates incidents and lists remediations"
}

# The rules of the ClusterRole $1 about kausa.fedeam.com; holds: they are $2.
about() {
  k get clusterrole "$1" -o json | jq -c '[.rules[] | select((.apiGroups // [])
    | index("kausa.fedeam.com"))] | unique'
}
holds() { [ "$(about "$1")" = "$2" ]; }

# view, edit and admin reach Incidents through kausa's aggregated role: get, list, watch only.
check_readers() {
  want='[{"apiGroups":["kausa.fedeam.com"],"resources":["incidents"],'
  want=$want'"verbs":["get","list","watch"]}]'
  rules=$(k get clusterrole "$INCIDENT_READER" -o json | jq -c '.rules')
  [ "$rules" = "$want" ] || fail "$INCIDENT_READER must hold one rule: $want, got $rules"
  labels=$(k get clusterrole "$INCIDENT_READER" -o json | jq -c '.metadata.labels
    | with_entries(select(.key | startswith("rbac.authorization.k8s.io/")))')
  [ "$labels" = '{"rbac.authorization.k8s.io/aggregate-to-view":"true"}' ] ||
    fail "$INCIDENT_READER must aggregate to view only, got $labels"
  for role in view edit admin; do
    wait_for 30 holds "$role" "$want" ||
      fail "the rules of $role about kausa.fedeam.com must be $want, got $(about "$role")"
    k -n "$PROBE" create serviceaccount "$role" > /dev/null
    k -n "$PROBE" create rolebinding "$role" --clusterrole="$role" \
      --serviceaccount="$PROBE:$role" > /dev/null
  done
  for role in view edit admin; do
    as=system:serviceaccount:$PROBE:$role
    for v in get list watch; do
      wait_for 30 k auth can-i "$v" "$INCIDENTS" -n "$PROBE" --as "$as" > /dev/null ||
        fail "$role must $v incidents through $INCIDENT_READER"
    done
    for v in create update patch delete deletecollection; do
      if k auth can-i "$v" "$INCIDENTS" -n "$PROBE" --as "$as" > /dev/null 2>&1; then
        fail "$role must not $v incidents"
      fi
    done
    for v in get update patch; do
      if k auth can-i "$v" "$INCIDENTS" --subresource=status -n "$PROBE" --as "$as" \
        > /dev/null 2>&1; then
        fail "$role must not $v incidents/status"
      fi
    done
  done
  seen "readers: $INCIDENT_READER one rule get,list,watch, label aggregate-to-view only;" \
    "view, edit and admin each hold exactly that rule about kausa.fedeam.com; bound in a" \
    "namespace, get/list/watch yes, create/update/patch/delete/deletecollection and status no"
}

# A crash-looping Deployment, nothing made by hand: kausa's Incident, kurita's Remediation and
# Proposed Event, kausa's remediation message; each timed from the Deployment's create.
check_scenario() {
  t0=$(date +%s)
  crashloop "$SHOP" web app
  wait_for 300 incident_about "$SHOP" web ||
    fail "kausa must create one Incident about the Deployment web in $SHOP"
  t_inc=$(took "$t0")
  inc=$WORK/kincident-web.json
  name=$(jq -r .metadata.name "$inc")
  jq -e '.spec.detection == "D001" and .spec.object.kind == "Deployment"
    and .spec.object.name == "web"' "$inc" > /dev/null ||
    fail "kausa's Incident must be a D001 about the Deployment web"
  rec=kurita.${name#kausa.}
  wait_for 120 k -n "$SHOP" get "$REMEDIATIONS" "$rec" > /dev/null 2>&1 ||
    fail "kurita must create the Remediation $rec"
  t_rec=$(took "$t0")
  k -n "$SHOP" get "$REMEDIATIONS" "$rec" -o json > "$WORK/record-web.json"
  jq -e --slurpfile i "$inc" '.spec.incident == {name: $i[0].metadata.name,
      uid: $i[0].metadata.uid, detection: $i[0].spec.detection,
      fingerprint: $i[0].spec.fingerprint}
    and .spec.target == $i[0].spec.object and .spec.mode == "proposed"' \
    "$WORK/record-web.json" > /dev/null ||
    fail "the Remediation must name kausa's Incident, its UID, and its object"
  action=$(jq -r .spec.action "$WORK/record-web.json")
  what=$(jq -r '.spec.inspect.what // "none"' "$WORK/record-web.json")
  wait_for 60 k -n "$SHOP" get event "$rec.proposed" > /dev/null 2>&1 ||
    fail "kurita must create the Event $rec.proposed"
  t_ev=$(took "$t0")
  k -n "$SHOP" get event "$rec.proposed" -o json | jq -e '.reason == "Proposed"
    and .type == "Normal" and .source.component == "kurita"
    and .involvedObject.kind == "Deployment" and .involvedObject.name == "web"' > /dev/null ||
    fail "the Event must be a Normal Proposed Event of kurita about the Deployment web"
  wait_for 180 has_hook remediation "$SHOP" web ||
    fail "kausa must post a remediation message about the Deployment web"
  t_msg=$(took "$t0")
  [ "$(hooks_count remediation "$SHOP" web)" = 1 ] || fail "exactly one remediation message"
  hooks_of remediation "$SHOP" web > "$WORK/message-web.json"
  # Typed fields only: the documented keys, kurita's action id and time, kausa's own the rest.
  jq -e --slurpfile i "$inc" --slurpfile r "$WORK/record-web.json" --arg ns "$SHOP" '
    (keys == ["detection", "fingerprint", "kausa_version", "object", "remediation", "schema",
      "type"])
    and .schema == "kausa.fedeam.com/notification/v2" and .type == "remediation"
    and (.detection | keys) == ["id", "name"] and .detection.id == "D001"
    and .object == {apiVersion: "apps/v1", kind: "Deployment", namespace: $ns, name: "web"}
    and .fingerprint == $i[0].spec.fingerprint
    and .remediation == {action: $r[0].spec.action, result: "proposed",
      time: $r[0].spec.proposedAt}' "$WORK/message-web.json" > /dev/null ||
    fail "the remediation message must hold the typed fields only: $(jq -c '{keys: keys,
      remediation: (.remediation | keys), object: (.object | keys)}' "$WORK/message-web.json")"
  # kausa adds the outcomes of remediation messages to its counter after the send, not at it.
  t5=$(date +%s)
  wait_for 60 above kausa_remediation_notifications_total 'outcome="sent"' 0 ||
    fail "kausa_remediation_notifications_total{sent} must count the message"
  counted=$(took "$t5")
  sent=$(ksum kausa_remediation_notifications_total 'outcome="sent"')
  first=$(hooks_all | head -n 1 | jq -c '{status, type: (.body | fromjson | .type)}')
  seen "scenario: from the Deployment's create, kausa's Incident (D001) after ${t_inc} s," \
    "kurita's Remediation ($action${what:+ $what}) naming it and its UID after ${t_rec} s," \
    "its Proposed Event after ${t_ev} s, kausa's remediation message after ${t_msg} s"
  seen "scenario: the message's keys detection, fingerprint, kausa_version, object," \
    "remediation{action,result,time}, schema, type; action and time are the record's," \
    "result proposed; kausa_remediation_notifications_total{sent} $sent, ${counted} s after the" \
    "message; the receiver's first hook $first (answered 503 on purpose, retried)"
}

# The same failure again within kausa's window of 6 hours: nothing more from either.
check_again() {
  inc0=$(ksum kausa_incidents_total D001)
  refused0=$(ksum kausa_incidents_refused_total)
  dup0=$(ksum kausa_remediations_ignored_total 'reason="duplicate"')
  detected0=$(hooks_count detected "$SHOP" web)
  creates0=$(rsum kurita_remediation_creates_total)
  pod=$(k -n "$SHOP" get pods -l app=web -o jsonpath='{.items[0].metadata.name}')
  t0=$(date +%s)
  k -n "$SHOP" delete pod "$pod" --wait=true > /dev/null
  wait_for 150 crashlooping "$SHOP" web || fail "the new Pod of web did not crash-loop"
  looped=$(took "$t0")
  # kausa's settle time is 10 s; a minute more.
  sleep 70
  [ "$(incidents_about "$SHOP" web)" = 1 ] || fail "the same failure again: a second Incident"
  [ "$(remediations_in "$SHOP")" = 1 ] || fail "the same failure again: a second Remediation"
  [ "$(kurita_events_in "$SHOP")" = 1 ] || fail "the same failure again: a second Event"
  [ "$(hooks_count remediation "$SHOP" web)" = 1 ] ||
    fail "the same failure again: a second remediation message"
  detected1=$(hooks_count detected "$SHOP" web)
  [ "$detected1" = "$detected0" ] || fail "the same failure again: a second detected message"
  seen "again: the Pod replaced, crash-looping after ${looped} s, then 70 s: Incidents 1," \
    "Remediations 1, Proposed Events 1, remediation messages 1, detected messages" \
    "$detected0 -> $detected1; kausa_incidents_total{D001} $inc0 -> $(ksum kausa_incidents_total \
    D001), refused $refused0 -> $(ksum kausa_incidents_refused_total), ignored{duplicate}" \
    "$dup0 -> $(ksum kausa_remediations_ignored_total 'reason="duplicate"'); kurita's creates" \
    "$creates0 -> $(rsum kurita_remediation_creates_total)"
}

kurita_gone() { [ -z "$(k -n "$SYSTEM" get pods -l app.kubernetes.io/name=kurita -o name)" ]; }
# kausa's sum of family $1 with $2 above $3.
above() { [ "$(ksum "$1" "$2")" -gt "$3" ]; }
# kurita's handling of a claim taken first: one of its two counters moved.
claim_seen() {
  [ "$(rsum kurita_remediation_creates_total 'result="exists"')" -gt 0 ] ||
    [ "$(rsum kurita_incidents_skipped_total 'reason="claimed"')" -gt 0 ]
}

# A Remediation written by hand in the workload's namespace by a subject that is not kurita: the
# scenario's own service account, bound to edit. What kausa reports is recorded against ADR
# 0008's trust statement; nothing is decided here.
check_by_hand() {
  k -n "$SHOP" create serviceaccount "$SCENARIO_SA" > /dev/null
  k -n "$SHOP" create rolebinding scenario-edit --clusterrole=edit \
    --serviceaccount="$SHOP:$SCENARIO_SA" > /dev/null
  wait_for 30 k auth can-i get "$INCIDENTS" -n "$SHOP" --as "$SCENARIO" > /dev/null ||
    fail "edit must read incidents"
  fp=$(new_fp)
  uuid=$(python3 -I -c 'import uuid; print(uuid.uuid4())')
  hand_record "$WORK/kincident-web.json" "$SHOP" "$(iso $(($(date +%s) - 2)))" "$fp" "$uuid" \
    > "$WORK/hand-unknown.json"
  # With edit alone: refused.
  if k create -f "$WORK/hand-unknown.json" --as "$SCENARIO" > /dev/null 2> "$WORK/hand.err"; then
    fail "edit alone must not create a Remediation"
  fi
  grep -q Forbidden "$WORK/hand.err" || fail "edit alone: expected Forbidden, got" \
    "$(head -c 200 "$WORK/hand.err")"
  seen "by hand, edit alone: the create of a Remediation in $SHOP is Forbidden"

  # A writer of Remediations in the namespace (the trust statement's): edit and create on
  # remediations. kurita is stopped first, so that the record by hand comes before kurita's.
  k -n "$SHOP" create role remediation-writer --verb=create --resource="$REMEDIATIONS" > /dev/null
  k -n "$SHOP" create rolebinding remediation-writer --role=remediation-writer \
    --serviceaccount="$SHOP:$SCENARIO_SA" > /dev/null
  save_logs
  k -n "$SYSTEM" scale deployment -l app.kubernetes.io/name=kurita --replicas=0 > /dev/null
  wait_for 90 kurita_gone || fail "kurita's Pods did not go"
  t0=$(date +%s)
  crashloop "$SHOP" api app
  wait_for 300 incident_about "$SHOP" api ||
    fail "kausa must create one Incident about the Deployment api"
  t_inc=$(took "$t0")
  # The writer reads the Incident (edit reads it through the aggregated role) and writes.
  k -n "$SHOP" get "$INCIDENTS" "$(jq -r .metadata.name "$WORK/kincident-api.json")" -o json \
    --as "$SCENARIO" > "$WORK/kincident-api-as.json"
  hand_record "$WORK/kincident-api-as.json" "$SHOP" "$(iso $(($(date +%s) - 2)))" \
    > "$WORK/hand-api.json"
  ignored0=$(ksum kausa_remediations_ignored_total)
  unknown0=$(ksum kausa_remediations_ignored_total 'reason="incident-unknown"')
  k create -f "$WORK/hand-api.json" --as "$SCENARIO" > /dev/null
  t1=$(date +%s)
  if wait_for 120 has_hook remediation "$SHOP" api; then
    reported="one remediation message after $(took "$t1") s: $(hooks_of remediation "$SHOP" api |
      jq -c '{remediation, object: .object.name, detection: .detection.id}')"
  else
    reported="no remediation message within 120 s"
  fi
  k create -f "$WORK/hand-unknown.json" --as "$SCENARIO" > /dev/null
  wait_for 90 above kausa_remediations_ignored_total 'reason="incident-unknown"' "$unknown0" ||
    true
  unknown1=$(ksum kausa_remediations_ignored_total 'reason="incident-unknown"')
  ignored1=$(ksum kausa_remediations_ignored_total)
  seen "by hand, a writer of Remediations (edit and create on remediations) in $SHOP, kurita" \
    "stopped: kausa's Incident about api after ${t_inc} s; for a needs-human record naming it," \
    "kausa sent $reported"
  seen "by hand, a record naming an Incident kausa never created: ignored{incident-unknown}" \
    "$unknown0 -> $unknown1, ignored in all $ignored0 -> $ignored1, remediation messages" \
    "about it $(hooks_count remediation "$SHOP" api) (the one above)"

  # kurita again: the record by hand holds the name kurita would claim.
  k -n "$SYSTEM" scale deployment -l app.kubernetes.io/name=kurita --replicas=1 > /dev/null
  t2=$(date +%s)
  wait_for 120 leader_ready || fail "kurita did not become leader and ready again"
  ready=$(took "$t2")
  wait_for 60 claim_seen || true
  handled=$(took "$t2")
  # Anything late from either.
  sleep 20
  exists=$(rsum kurita_remediation_creates_total 'result="exists"')
  claimed=$(rsum kurita_incidents_skipped_total 'reason="claimed"')
  hand_name=$(jq -r .metadata.name "$WORK/hand-api.json")
  owner=$(k -n "$SHOP" get "$REMEDIATIONS" "$hand_name" -o json | jq -r .spec.action)
  events_api=$({ k -n "$SHOP" get event "$hand_name.proposed" -o name 2> /dev/null || true; } |
    wc -l | tr -d ' ')
  codes=$(audit | jq -s -c --arg n "$SHOP" '[.[] | select(.verb == "create"
    and .objectRef.resource == "remediations" and .objectRef.namespace == $n)
    | .responseStatus.code] | group_by(.) | map({code: .[0], n: length})')
  seen "by hand, kurita started again (leader after $ready s, counters read at $handled s" \
    "and 20 s later):" \
    "creates{exists} $exists, skipped{claimed} $claimed; the record of api is still the one" \
    "by hand ($owner), Proposed Events for it $events_api, remediation messages about api" \
    "$(hooks_count remediation "$SHOP" api); kurita's creates in $SHOP by status $codes"
}

# ---------------------------------------------------------------------------------------------
# kausa's end report (kausa's ADR 0029, points 1 to 4): its closed and outcome messages.

# Every time of the two messages (0029 point 4), and the five results of an outcome (point 2).
TIME_RE='^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$'
RESULTS='["observed", "not-observed", "no-pods", "not-checkable", "source-lost"]'

# kausa's outcome window in minutes, as its Pod runs it (--outcome-window-minutes).
kausa_window() {
  k -n "$KAUSA_NS" get deployment kausa -o json | jq -r '[.spec.template.spec.containers[]
    | (.args // []) as $a | ($a | index("--outcome-window-minutes")) as $i
    | select($i != null) | $a[$i + 1]] | first // ""'
}

# The Deployment pull in ENDS: one Pod whose image no node holds, under imagePullPolicy Never
# (kausa's D002, the kubelet's ErrImageNeverPull); the image's host is under .example, which never
# resolves. Its Pod is replaced with no surge, so a change of the template leaves no old Pod.
seed_pull() {
  jq -n --arg ns "$ENDS" '{apiVersion: "apps/v1", kind: "Deployment",
    metadata: {name: "pull", namespace: $ns},
    spec: {replicas: 1, selector: {matchLabels: {app: "pull"}},
      strategy: {type: "RollingUpdate", rollingUpdate: {maxSurge: 0, maxUnavailable: 1}},
      template: {metadata: {labels: {app: "pull"}},
        spec: {terminationGracePeriodSeconds: 0,
          containers: [{name: "app", image: "kurita-e2e.example/absent:1",
            imagePullPolicy: "Never", command: ["sleep", "86400"],
            resources: {requests: {cpu: "5m", memory: "8Mi"}, limits: {memory: "32Mi"}}}]}}}}' |
    k apply -f - > /dev/null
}

# When the field manager $1 last wrote the Deployment pull, in seconds since the epoch, as the
# API server recorded it. kausa's times come from the cluster's clock, which can drift from the
# host's (a load on the host can hold the Docker VM's clock back): its times are compared with
# these, never with the host's.
written_at() {
  k -n "$ENDS" get deployment pull -o json --show-managed-fields |
    jq -er --arg m "$1" '[.metadata.managedFields[]
    | select(.manager == $m) | .time | fromdateiso8601] | max'
}

# kurita's proposal for pull's D002; the change it proposes, made by hand as an operator who acts
# on it would (kurita v0.1 executes nothing); kausa's outcome message. Then the failure itself
# fixed by hand, the image set to one the node holds, for check_closed.
check_outcome() {
  wait_for 300 incident_about "$ENDS" pull ||
    fail "kausa must create one Incident about the Deployment pull in $ENDS"
  inc=$WORK/kincident-pull.json
  # Timed by their creates, on the cluster's clock: the checks before this one ran while they came.
  created=$(k -n "$ENDS" get deployment pull -o json |
    jq -r '.metadata.creationTimestamp | fromdateiso8601')
  t_inc=$(($(jq -r '.metadata.creationTimestamp | fromdateiso8601' "$inc") - created))
  jq -e '.spec.detection == "D002" and .spec.object.kind == "Deployment"
    and .spec.object.name == "pull"' "$inc" > /dev/null ||
    fail "kausa's Incident must be a D002 about the Deployment pull"
  name=$(jq -r .metadata.name "$inc")
  rec=kurita.${name#kausa.}
  wait_for 120 k -n "$ENDS" get "$REMEDIATIONS" "$rec" > /dev/null 2>&1 ||
    fail "kurita must create the Remediation $rec"
  k -n "$ENDS" get "$REMEDIATIONS" "$rec" -o json > "$WORK/record-pull.json"
  t_rec=$(($(jq -r '.metadata.creationTimestamp | fromdateiso8601' "$WORK/record-pull.json") -
    created))
  jq -e --slurpfile i "$inc" '.spec.incident.uid == $i[0].metadata.uid
    and .spec.mode == "proposed" and .spec.action == "set-image-pull-policy"' \
    "$WORK/record-pull.json" > /dev/null ||
    fail "kurita must propose set-image-pull-policy for $name, got" \
      "$(jq -c '{action: .spec.action, mode: .spec.mode}' "$WORK/record-pull.json")"
  wait_for 180 has_hook remediation "$ENDS" pull ||
    fail "kausa must post a remediation message about the Deployment pull"
  # kausa takes the baseline when it accepts the record, before it queues the message; two ticks
  # more all the same, as kausa's own measurement waits before its acts.
  sleep 10
  t_act=$(date +%s)
  k -n "$ENDS" patch deployment pull --field-manager=kurita-e2e-policy --type=json -p '[{"op":
    "replace", "path": "/spec/template/spec/containers/0/imagePullPolicy",
    "value": "IfNotPresent"}]' > /dev/null
  acted=$(written_at kurita-e2e-policy) || fail "no time of the policy's change on pull"
  skew=$((t_act - acted))
  wait_for 120 has_hook outcome "$ENDS" pull ||
    fail "kausa must post an outcome message about pull within 120 s of the change"
  t_out=$(took "$t_act")
  [ "$(hooks_count outcome "$ENDS" pull)" = 1 ] || fail "exactly one outcome message about pull"
  hooks_of outcome "$ENDS" pull > "$WORK/outcome-pull.json"
  window=$(kausa_window)
  [[ $window =~ ^[1-9][0-9]*$ ]] || fail "kausa must run with --outcome-window-minutes: '$window'"
  jq -e --slurpfile i "$inc" --slurpfile r "$WORK/record-pull.json" --arg ns "$ENDS" \
    --arg v "$KAUSA_VERSION" --arg re "$TIME_RE" --argjson results "$RESULTS" \
    --argjson w "$((window * 60))" '
    (keys == ["detection", "fingerprint", "first_seen", "kausa_version", "object", "outcome",
      "schema", "type"])
    and .schema == "kausa.fedeam.com/notification/v2" and .type == "outcome"
    and .kausa_version == $v
    and (.detection | keys) == ["id", "name"] and .detection.id == "D002"
    and .object == {apiVersion: "apps/v1", kind: "Deployment", namespace: $ns, name: "pull"}
    and .fingerprint == $i[0].spec.fingerprint and .first_seen == $i[0].spec.firstSeen
    and (.outcome | keys) == ["action", "condition", "ended_at", "result", "result_of_record",
      "time", "window_seconds"]
    and .outcome.action == $r[0].spec.action and .outcome.result_of_record == "proposed"
    and .outcome.time == $r[0].spec.proposedAt and .outcome.condition == "pull-policy-not-never"
    and .outcome.window_seconds == $w and (.outcome.result | IN($results[]))
    and ([.first_seen, .outcome.time, .outcome.ended_at] | all(test($re)))' \
    "$WORK/outcome-pull.json" > /dev/null ||
    fail "the outcome message must hold 0029's fields, the record's action and time, and one" \
      "of the five results: $(jq -c '{keys: keys, outcome}' "$WORK/outcome-pull.json")"
  result=$(jq -r .outcome.result "$WORK/outcome-pull.json")
  ended=$(jq -r '.outcome.ended_at | fromdateiso8601' "$WORK/outcome-pull.json")
  [ "$result" = observed ] && [ "$ended" -ge "$acted" ] ||
    fail "the change made, the outcome must be observed at or after it: $result," \
      "$((ended - acted)) s from the change on the cluster's clock (host $skew s ahead)"
  T_FIX=$(date +%s)
  k -n "$ENDS" set image deployment/pull --field-manager=kurita-e2e-image "app=$PYTHON_IMAGE" \
    > /dev/null
  FIXED=$(written_at kurita-e2e-image) || fail "no time of the image's change on pull"
  # The host's lead over the cluster's clock, at the policy's change and at the fix: a step
  # between them is the clock's, not kausa's, and makes kausa's times not comparable.
  step=$((T_FIX - FIXED - skew))
  [ "${step#-}" -le 15 ] ||
    fail "the cluster's clock stepped $((-step)) s against the host's between the policy's" \
      "change and the fix: kausa's times are not comparable; run again on a host less loaded"
  k -n "$ENDS" rollout status deployment/pull --timeout 120s > /dev/null ||
    fail "the Deployment pull did not roll out with $PYTHON_IMAGE"
  fixed=$(took "$T_FIX")
  seen "outcome: from pull's create (an image the node does not hold, imagePullPolicy Never)," \
    "kausa's Incident (D002, $(jq -r .spec.facts.reason "$inc")) created ${t_inc} s after," \
    "kurita's Remediation (set-image-pull-policy) ${t_rec} s after; kausa's remediation message" \
    "posted"
  seen "outcome: the policy set to IfNotPresent by hand 10 s later; kausa's outcome message" \
    "${t_out} s after it: action the record's, condition pull-policy-not-never, window" \
    "${window} min, result $result, ended $((ended - acted)) s after the change on the" \
    "cluster's clock (the host's $skew s ahead of it); then the image" \
    "set to one the node holds, rolled out in ${fixed} s"
}

# pull's incident closed: kausa drops a state at the first tick more than 330 s after the last one
# that counted it (0029 point 1), here the last before the fix. 0029's "at most 335 s" assumes
# ticks 5 s apart, and says a late tick moves the closing as late: the gap is printed, not bounded
# above.
check_closed() {
  inc=$WORK/kincident-pull.json
  # A deadline on the host's clock, not a count of tries: each try also costs a kubectl exec.
  # 1800 s covers the closings seen on a loaded host (618, 1,038 and 1,113 s after the last signal).
  deadline=$((T_FIX + 1800))
  until has_hook closed "$ENDS" pull; do
    [ "$(date +%s)" -lt "$deadline" ] ||
      fail "kausa must post a closed message about pull within 1800 s of the fix"
    sleep 1
  done
  [ "$(hooks_count closed "$ENDS" pull)" = 1 ] || fail "exactly one closed message about pull"
  hooks_of closed "$ENDS" pull > "$WORK/closed-pull.json"
  # The host's lead over the cluster's clock again, as at the fix (check_outcome).
  t_now=$(date +%s)
  k -n "$ENDS" annotate deployment pull --field-manager=kurita-e2e-clock --overwrite \
    "kurita-e2e/clock=$t_now" > /dev/null
  clock=$(written_at kurita-e2e-clock) || fail "no time of the clock's annotation on pull"
  step=$((t_now - clock - (T_FIX - FIXED)))
  [ "${step#-}" -le 15 ] ||
    fail "the cluster's clock stepped $((-step)) s against the host's between the fix and the" \
      "closing: kausa's times are not comparable; run again on a host less loaded"
  jq -e --slurpfile i "$inc" --slurpfile r "$WORK/record-pull.json" --arg ns "$ENDS" \
    --arg v "$KAUSA_VERSION" --arg re "$TIME_RE" '
    (keys == ["closed", "detection", "fingerprint", "first_seen", "kausa_version", "object",
      "remediation", "schema", "type"])
    and .schema == "kausa.fedeam.com/notification/v2" and .type == "closed"
    and .kausa_version == $v
    and (.detection | keys) == ["id", "name"] and .detection.id == "D002"
    and .object == {apiVersion: "apps/v1", kind: "Deployment", namespace: $ns, name: "pull"}
    and .fingerprint == $i[0].spec.fingerprint and .first_seen == $i[0].spec.firstSeen
    and (.closed | keys) == ["at", "basis", "how", "last_seen", "pods_now"]
    and .closed.how == "stopped-observing" and .closed.basis == "state"
    and .closed.pods_now == 1
    and .remediation == {recorded: "yes", action: $r[0].spec.action, result: "proposed",
      time: $r[0].spec.proposedAt}
    and ([.first_seen, .closed.last_seen, .closed.at] | all(test($re)))' \
    "$WORK/closed-pull.json" > /dev/null ||
    fail "the closed message must hold 0029's fields and the record's action and time:" \
      "$(jq -c '{keys: keys, closed, remediation}' "$WORK/closed-pull.json")"
  last=$(jq -r '.closed.last_seen | fromdateiso8601' "$WORK/closed-pull.json")
  at=$(jq -r '.closed.at | fromdateiso8601' "$WORK/closed-pull.json")
  # More than 330 s between the two ticks; each time is cut to the second.
  gap=$((at - last))
  [ "$gap" -ge 330 ] ||
    fail "kausa must close more than 330 s after the last signal: $gap s"
  [ "$last" -ge $((FIXED - 6)) ] ||
    fail "the last signal must be the failure's, up to the fix: $((FIXED - last)) s before it"
  seen "closed: kausa's closed message: stopped-observing, basis state, closed.at $gap s after" \
    "last_seen (0029: 331 to 335 with on-time ticks) and $((at - FIXED)) s after the fix," \
    "last_seen $((last - FIXED)) s from the fix, pods_now 1, remediation recorded yes with the" \
    "record's action and time"
  seen "ends: kausa_incident_ends_total stopped-observing" \
    "$(ksum kausa_incident_ends_total 'result="stopped-observing"'), no-incident" \
    "$(ksum kausa_incident_ends_total 'result="no-incident"'), observed" \
    "$(ksum kausa_incident_ends_total 'result="observed"'); kausa_end_notifications_total sent" \
    "$(ksum kausa_end_notifications_total 'outcome="sent"'), failed, dropped or capped" \
    "$(($(ksum kausa_end_notifications_total) - $(ksum kausa_end_notifications_total \
    'outcome="sent"')))"
}

# ---------------------------------------------------------------------------------------------
# ADR 0008's bar 10 (kausa's ADR 0028's bar 8): more than 500 fingerprints inside an hour.

# A Job named $1 in JOBS_NS that fails at once with DeadlineExceeded (kausa's D008): its Pod asks
# for a node label no node has, so its image, kurita's, is never pulled or run.
job_manifest() {
  jq -n --arg name "$1" --arg ns "$JOBS_NS" --arg image "$IMAGE" '{apiVersion: "batch/v1",
    kind: "Job", metadata: {name: $name, namespace: $ns},
    spec: {activeDeadlineSeconds: 1, backoffLimit: 0, template: {spec: {restartPolicy: "Never",
      nodeSelector: {"kurita-e2e.example/no-such-node": "true"},
      containers: [{name: "app", image: $image, imagePullPolicy: "Never"}]}}}}'
}
incidents_in_jobs() { k -n "$JOBS_NS" get "$INCIDENTS" -o name | wc -l | tr -d ' '; }

# kausa's log in the file $1, read by mode $2: "started", the seconds since the epoch of its first
# started line; "sweeps", one line per "incidents swept" line after it but the first $3: where it
# ran ("start" inside the first SWEEP_INTERVAL of the process, else "hourly"), its seconds from
# the start of the process or from its last whole SWEEP_INTERVAL after it, and the count deleted.
# A sweep begins no earlier than that instant, so the seconds are a bound on how long it took.
kausa_sweeps() {
  python3 -I - "$1" "$2" "${3:-0}" "$SWEEP_INTERVAL" << 'EOF'
import datetime, json, sys
path, mode, skip, interval = sys.argv[1], sys.argv[2], int(sys.argv[3]), float(sys.argv[4])
def t(s):
    head, _, rest = s.rstrip("Z").partition(".")
    at = datetime.datetime.fromisoformat(head).replace(tzinfo=datetime.timezone.utc)
    return at.timestamp() + float("0." + (rest or "0"))
start, n = None, 0
for line in open(path):
    try:
        e = json.loads(line)
    except ValueError:
        continue
    if not isinstance(e, dict):
        continue
    if e.get("msg") == "started" and start is None:
        start = t(e["ts"])
        if mode == "started":
            print("%d" % start)
            sys.exit(0)
    elif e.get("msg") == "incidents swept" and start is not None and mode == "sweeps":
        n += 1
        if n <= skip:
            continue
        since = t(e["ts"]) - start
        hours = int(since // interval)
        print("%s %.3f %d" % ("hourly" if hours else "start", since - hours * interval,
                              int(e.get("deleted_by_cap", 0)) + int(e.get("deleted_by_age", 0))))
if start is None:
    sys.exit("no started line in kausa's log")
EOF
}
# The seconds since kausa's started line in its log in the file $1.
kausa_up() {
  local started
  started=$(kausa_sweeps "$1" started) || fail "bar10: kausa's log has no started line"
  echo $(($(date +%s) - started))
}

# JOBS Jobs named $1-NNNN, one every INTERVAL seconds; then until each is an incident, and 600 s
# more, until the last one's Events are no longer fresh, so that a restart detects none again.
# $2 the Incidents expected in JOBS_NS once each is an incident: the count is read then, before
# the FRESH wait, so that it comes before any sweep of kausa's process can run (the timing
# constraint above); a sweep that runs in the wait is the one restart_kausa looks for. Sets
# SWEPT_AT_READ, the sweep lines in kausa's log when the count was read.
job_phase() {
  name=$1 expected=$2
  kausa_metrics > "$WORK/m-$name-0.txt"
  start=$(date +%s)
  for ((i = 0; i < JOBS; i++)); do
    job_manifest "$(printf '%s-%04d' "$name" "$i")" | k create -f - > /dev/null
    while [ "$(date +%s)" -lt $((start + (i + 1) * INTERVAL)) ]; do sleep 1; done
  done
  created=$(took "$start")
  before=$(fsum kausa_incidents_total D008 < "$WORK/m-$name-0.txt")
  wait_for 600 above kausa_incidents_total D008 $((before + JOBS - 1)) || true
  settled=$(took "$start")
  held=$(incidents_in_jobs)
  kausa_log > "$WORK/kausa-$name-read.log"
  read_at=$(kausa_up "$WORK/kausa-$name-read.log")
  SWEPT_AT_READ=$(kausa_sweeps "$WORK/kausa-$name-read.log" sweeps | wc -l | tr -d ' ')
  sleep "$FRESH"
  kausa_metrics > "$WORK/m-$name-1.txt"
  d() { echo $(($(fsum "$1" "${2:-}" < "$WORK/m-$name-1.txt") -
    $(fsum "$1" "${2:-}" < "$WORK/m-$name-0.txt"))); }
  incidents=$(d kausa_incidents_total D008)
  full=$(d kausa_incidents_refused_total 'reason="table-full"')
  other=$(($(d kausa_incidents_refused_total) - full))
  errors=$(d kausa_incident_write_errors_total)
  events=$(d kausa_events_written_total Detected)
  ev_errors=$(d kausa_event_write_errors_total)
  dropped=$(d kausa_facts_dropped_total)
  sent=$(d kausa_notifications_total 'outcome="sent"')
  failed=$(d kausa_notifications_total 'outcome="failed"')
  capped=$(d kausa_notifications_total 'outcome="capped"')
  ndropped=$(d kausa_notifications_total 'outcome="dropped"')
  posted=$(hook_bodies | jq -s --arg ns "$JOBS_NS" --arg p "$name-" '[.[] | select(.type ==
    "detected" and .object.namespace == $ns and (.object.name | startswith($p)))
    | .fingerprint] | unique | length')
  seen "bar10 $name: $JOBS Jobs in ${created} s, D008 incidents $incidents after ${settled} s;" \
    "Incidents in the namespace $held (expected $expected), read ${read_at} s after kausa's" \
    "started line; refused table-full $full, other $other, write errors $errors; Detected" \
    "Events $events (errors $ev_errors, facts dropped $dropped); detected messages sent $sent" \
    "failed $failed dropped $ndropped capped $capped, answered 200 for distinct fingerprints" \
    "$posted"
  [ "$incidents" = "$JOBS" ] || fail "bar10 $name: $JOBS D008 incidents expected"
  [ "$held" = "$expected" ] || fail "bar10 $name: $expected Incidents expected, $held, read" \
    "$read_at s after kausa's start (a sweep may run from $SWEEP_INTERVAL s)"
  [ "$errors" = 0 ] && [ "$other" = 0 ] || fail "bar10 $name: no other refusal or error"
  [ "$events" = "$JOBS" ] || fail "bar10 $name: a Detected Event for each incident"
  [ "$posted" = "$JOBS" ] && [ "$capped" = 0 ] ||
    fail "bar10 $name: each detected message posted within --notify-max-per-hour"
}

# kausa restarted after a phase whose count, read by job_phase, was $2; $1 the label. The sweep
# that brings a count past TABLE back to TABLE is the first that deletes after the read: the
# hourly one of the old process, if the FRESH wait reached its hour, or else the new process's at
# its start. Exactly one such sweep, deleting what was past TABLE within SWEEP_TIME of the
# instant it was due, and the count at TABLE 60 s after the restart; with no count past TABLE, no
# sweep that deletes. A restart that would come within 90 s of an hourly sweep waits until that
# sweep has ended, so that the old process's log, read just before the restart, holds it.
restart_kausa() {
  label=$1 read=$2
  deleted=$((read > TABLE ? read - TABLE : 0))
  after=$((read < TABLE ? read : TABLE))
  kausa_log > "$WORK/kausa-$label-0.log"
  up=$(kausa_up "$WORK/kausa-$label-0.log")
  off=$((up % SWEEP_INTERVAL))
  if [ "$up" -ge $((SWEEP_INTERVAL - 90)) ] &&
    { [ "$off" -ge $((SWEEP_INTERVAL - 90)) ] || [ "$off" -lt $((SWEEP_TIME + 90)) ]; }; then
    sleep $(((SWEEP_TIME + 90 - off + SWEEP_INTERVAL) % SWEEP_INTERVAL))
  fi
  kausa_log > "$WORK/kausa-$label-before.log"
  k -n "$KAUSA_NS" rollout restart deployment/kausa > /dev/null
  k -n "$KAUSA_NS" rollout status deployment/kausa --timeout 180s > /dev/null
  sleep 60
  kausa_log > "$WORK/kausa-$label-after.log"
  held=$(incidents_in_jobs)
  sweeps=$({
    kausa_sweeps "$WORK/kausa-$label-before.log" sweeps "$SWEPT_AT_READ" | sed 's/^/old-/'
    kausa_sweeps "$WORK/kausa-$label-after.log" sweeps | sed 's/^/new-/'
  })
  count=$(printf '%s' "$sweeps" | grep -c . || true)
  seen "bar10 $label: kausa restarted; the sweeps that deleted since the count of $read" \
    "(process-where, seconds from when it was due, deleted): ${sweeps:-none};" \
    "Incidents in the namespace $held (expected $after); relists" \
    "$(ksum kausa_watch_relists_total), sweep errors $(ksum kausa_incident_sweep_errors_total)"
  [ "$held" = "$after" ] || fail "bar10 $label: $after Incidents expected after the sweep, $held"
  if [ "$deleted" = 0 ]; then
    [ "$count" = 0 ] || fail "bar10 $label: no sweep that deletes expected, $count"
    return 0
  fi
  [ "$count" = 1 ] || fail "bar10 $label: one sweep that deletes expected, $count"
  read -r _ seconds n <<< "$sweeps"
  [ "$n" = "$deleted" ] || fail "bar10 $label: the sweep deleted $n, $deleted expected"
  awk -v s="$seconds" -v b="$SWEEP_TIME" 'BEGIN { exit !(s <= b) }' ||
    fail "bar10 $label: the sweep took longer than $SWEEP_TIME s"
}

bar10() {
  install_receiver
  install_kausa --set notifications.maxPerHour=3600
  for ns in "$SYSTEM" "$JOBS_NS"; do k create namespace "$ns" > /dev/null; done
  install_kurita --set replicaCount=1
  wait_for 90 leader_ready || fail "no replica of kurita became leader and ready"
  first=$((JOBS < TABLE ? JOBS : TABLE))
  job_phase job "$first"
  restart_kausa restart-1 "$first"
  second=$((first + (JOBS < TABLE ? JOBS : TABLE)))
  job_phase job2 "$second"
  restart_kausa restart-2 "$second"
  seen "bar10 kurita: decisions $(rsum kurita_decisions_total), creates" \
    "$(rsum kurita_remediation_creates_total 'result="created"') created," \
    "skipped{claimed-full} $(rsum kurita_incidents_skipped_total 'reason="claimed-full"')," \
    "relists $(rsum kurita_watch_relists_total), watch restarts" \
    "$(rsum kurita_watch_restarts_total), Remediations in the namespace" \
    "$(remediations_in "$JOBS_NS")"
}

main() {
  require_free_name
  build_images
  create_cluster
  load_images
  kind load docker-image --name "$CLUSTER" "$KAUSA_IMAGE" > /dev/null
  seen "kausa: commit $KAUSA_COMMIT, image $KAUSA_IMAGE loaded into kind"
  started=$(date +%s)
  k create namespace "$KAUSA_NS" > /dev/null
  if [ "$MODE" = bar10 ]; then
    bar10
    seen "bar10 passed in $(took "$started") s"
    return 0
  fi
  for ns in "${ALL_NAMESPACES[@]}"; do k create namespace "$ns" > /dev/null; done
  install_receiver
  install_kausa --set incidents.reportEnd=true
  seed_pull
  check_crd
  check_source
  check_writers
  check_readers
  check_scenario
  check_again
  check_outcome
  check_by_hand
  check_closed
  seen "all checks with kausa passed ($SCOPE scope) in $(took "$started") s after the cluster"
}

main "$@"
