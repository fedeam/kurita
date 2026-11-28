#!/usr/bin/env bash
# The end-to-end tests in kind (docs/how-to/run-the-kind-tests.md): kurita's image, built from this
# checkout, and its chart in a kind cluster this script creates and deletes, with kausa's Incident
# resource (tests/e2e/incident-crd.yaml, a copy of kausa's) and hand-made Incidents. One run per
# chart rbac.scope: KURITA_E2E_SCOPE=cluster (the default) or namespaced.
#
# It touches nothing but the kind cluster kurita-e2e-<scope>, through its context kind-kurita-e2e-
# <scope> passed to every kubectl and helm, and the images kurita:e2e and kurita-e2e/python:pinned.
# A cluster of that name that exists already is an error, never deleted. The cluster is deleted at
# the end, and on failure.
#
# Each check is a function that fails with what it expected. What a check saw (status codes, the
# shape of bodies and their reason, counts, times) is printed at the end.
set -euo pipefail

cd "$(dirname "$0")/../.."
# shellcheck source=tests/e2e/lib.sh
. tests/e2e/lib.sh

case "$SCOPE" in
  cluster | namespaced) ;;
  *) fail "KURITA_E2E_SCOPE must be cluster or namespaced, not $SCOPE" ;;
esac
for tool in docker kind kubectl helm jq curl python3; do
  command -v "$tool" > /dev/null || fail "$tool is needed"
done

NOT_INSTALLED="kausa's Incident resource is not installed:"
NOT_INSTALLED="$NOT_INSTALLED install kausa with incidents.enabled=true"
TOKEN=zq8hostile

# ---------------------------------------------------------------------------------------------
# The cluster, the images and the chart.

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
      - hostPath: $PWD/tests/e2e/audit-policy.yaml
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

build_images() {
  docker build --target runtime -t "$IMAGE" .
  docker pull --quiet "$PYTHON_PINNED" > /dev/null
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

leader_ready() {
  p=$(holder)
  [ -n "$p" ] && [ "$(endpoint "$p" readyz 2> /dev/null)" = ready ]
}

# ---------------------------------------------------------------------------------------------
# Workloads and Incidents.

# A Deployment whose one container exits at once, kurita's own image given an argument it does
# not take: $1 namespace, $2 name, $3 container, $4 the Deployment's annotations, $5 and $6 the
# Pod's extra labels and annotations (JSON objects).
crashloop() {
  jq -n --arg ns "$1" --arg name "$2" --arg c "$3" --arg image "$IMAGE" \
    --argjson da "${4:-{\}}" --argjson pl "${5:-{\}}" --argjson pa "${6:-{\}}" '{
      apiVersion: "apps/v1", kind: "Deployment",
      metadata: {name: $name, namespace: $ns, annotations: $da},
      spec: {replicas: 1, selector: {matchLabels: {app: $name}},
        template: {metadata: {labels: ({app: $name} + $pl), annotations: $pa},
          spec: {containers: [{name: $c, image: $image, imagePullPolicy: "Never",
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

record_json() { k -n "$1" get "$REMEDIATIONS" "$(record_name "$1")" -o json; }
event_json() { k -n "$1" get event "$(record_name "$1").proposed" -o json; }

# ---------------------------------------------------------------------------------------------
# The checks.

# Installed with no Incident resource: kurita runs, says so, and writes nothing.
check_not_installed() {
  wait_for 90 leader_ready || fail "no replica became leader and ready"
  pod=$(holder)
  [ "$(endpoint "$pod" readyz)" = ready ] || fail "/readyz must answer 200 ready"
  gauge=$(metric "$pod" kurita_incident_source_ready)
  [ "$gauge" = 0 ] || fail "kurita_incident_source_ready must be 0 with no Incident resource"
  wait_for 30 sh -c "[ \"\$(log_lines \"$NOT_INSTALLED\" | wc -l)\" -ge 1 ]" 2> /dev/null ||
    [ "$(log_lines "$NOT_INSTALLED" | wc -l)" -ge 1 ] ||
    fail "kurita must log that the Incident resource is not installed"
  writes=$(audit | jq -s '[.[] | select(.verb == "create" or .verb == "delete"
    or (.verb == "patch" and .objectRef.resource != "leases"))] | length')
  [ "$writes" = 0 ] || fail "kurita must write nothing with no Incident resource, wrote $writes"
  lists=$(audit | jq -s '[.[] | select(.objectRef.resource == "incidents")
    | "\(.verb) \(.responseStatus.code)"] | unique | join(",")')
  seen "not-installed: /readyz 200 ready; source gauge 0; writes 0; incident requests $lists"
}

# The Incident resource installed after kurita: the source finds it at its next list.
check_source_ready() {
  start=$(date +%s)
  k apply -f tests/e2e/incident-crd.yaml > /dev/null
  k wait --for=condition=Established "crd/$INCIDENTS" --timeout=60s > /dev/null
  pod=$(holder)
  ready() { [ "$(metric "$pod" kurita_incident_source_ready)" = 1 ]; }
  wait_for $((SOURCE_RETRY + 40)) ready ||
    fail "kurita_incident_source_ready must be 1 within $((SOURCE_RETRY + 40)) s of the CRD"
  seen "source: gauge 1 after $(($(date +%s) - start)) s (retry ${SOURCE_RETRY} s);" \
    "'incident source ready' lines $(log_lines 'incident source ready' | wc -l | tr -d ' ')"
}

ALLOWED=(
  "get pods" "get deployments.apps" "get replicasets.apps" "list replicasets.apps"
  "get jobs.batch" "get persistentvolumeclaims" "get horizontalpodautoscalers.autoscaling"
  "create events" "list $INCIDENTS" "watch $INCIDENTS" "create $REMEDIATIONS"
  "list $REMEDIATIONS" "delete $REMEDIATIONS"
)
READS=(pods deployments.apps replicasets.apps jobs.batch persistentvolumeclaims
  horizontalpodautoscalers.autoscaling)
never_rows() {
  for r in secrets configmaps; do
    for v in get list watch create update patch delete deletecollection; do echo "$v $r"; done
  done
  echo "get pods --subresource=log"
  echo "create pods --subresource=exec"
  echo "create pods --subresource=eviction"
  for v in get update patch; do echo "$v deployments.apps --subresource=scale"; done
  for v in get list watch patch update; do echo "$v events"; done
  for v in get list watch create patch update; do echo "$v events.events.k8s.io"; done
  echo "list pods"
  for r in "${READS[@]}"; do
    echo "watch $r"
    for v in create update patch delete deletecollection; do echo "$v $r"; done
  done
  for v in get create update patch delete deletecollection; do echo "$v $INCIDENTS"; done
  for v in get update patch; do echo "$v $INCIDENTS --subresource=status"; done
  for v in get update patch deletecollection watch; do echo "$v $REMEDIATIONS"; done
  for v in get update patch; do echo "$v $REMEDIATIONS --subresource=status"; done
  echo "* *"
  for r in roles.rbac.authorization.k8s.io clusterroles.rbac.authorization.k8s.io; do
    echo "escalate $r"
    echo "bind $r"
  done
  for r in users groups serviceaccounts; do echo "impersonate $r"; done
}
never_cluster_rows() {
  for v in get list watch create update patch delete; do echo "$v nodes"; done
  echo "list namespaces"
}

check_rbac() {
  n=0
  # Every rule of the chart, in a namespace kurita watches; across all namespaces too with the
  # cluster scope, and nowhere else with the namespaced scope.
  for row in "${ALLOWED[@]}"; do
    # A row is words, split with no glob: `* *` stays two asterisks.
    read -ra w <<< "$row"
    can "${w[@]}" -n "$SHOP" || fail "kurita's service account must be allowed: $row in $SHOP"
    if [ "$SCOPE" = cluster ]; then
      can "${w[@]}" -A || fail "kurita's service account must be allowed: $row in all namespaces"
    else
      if can "${w[@]}" -n "$OTHER"; then fail "must be refused outside the namespaces: $row"; fi
      if can "${w[@]}" -A; then fail "must be refused across all namespaces: $row"; fi
    fi
    n=$((n + 1))
  done
  # The Lease: get and patch on the one Lease, nothing else.
  for v in get patch; do
    can "$v" "$LEASES/$LEASE" -n "$SYSTEM" || fail "must be allowed: $v the Lease $LEASE"
    if can "$v" "$LEASES/another" -n "$SYSTEM"; then fail "must be refused: $v another Lease"; fi
    if can "$v" "$LEASES/$LEASE" -n "$SHOP"; then
      fail "must be refused: $v a Lease of that name in another namespace"
    fi
    n=$((n + 3))
  done
  for v in create delete list watch update deletecollection; do
    if can "$v" "$LEASES" -n "$SYSTEM"; then fail "must be refused: $v leases"; fi
    if can "$v" "$LEASES/$LEASE" -n "$SYSTEM"; then fail "must be refused: $v the Lease"; fi
    n=$((n + 2))
  done
  # The never list.
  while read -ra w; do
    row="${w[*]}"
    for ns in "$SHOP" "$SYSTEM"; do
      if can "${w[@]}" -n "$ns"; then
        fail "kurita's service account must be refused: $row in $ns"
      fi
      n=$((n + 1))
    done
  done < <(never_rows)
  while read -ra w; do
    row="${w[*]}"
    if can "${w[@]}"; then fail "kurita's service account must be refused: $row"; fi
    n=$((n + 1))
  done < <(never_cluster_rows)
  # No binding names the service account but the chart's.
  bindings=$(k get clusterrolebindings,rolebindings -A -o json | jq -c --arg ns "$SYSTEM" \
    --arg sa "$SA" '[.items[] | select(any(.subjects[]?; .kind == "ServiceAccount"
      and .name == $sa and .namespace == $ns))
      | "\(.kind)/\(.metadata.namespace // "")/\(.metadata.name)"] | sort')
  if [ "$SCOPE" = cluster ]; then
    want=$(jq -cn --arg s "$SYSTEM" \
      '["ClusterRoleBinding//kurita", "RoleBinding/\($s)/kurita-leader"] | sort')
  else
    want=$(printf '%s\n' "${WATCHED[@]}" | jq -cRn --arg s "$SYSTEM" \
      '[inputs | "RoleBinding/\(.)/kurita"] + ["RoleBinding/\($s)/kurita-leader"] | sort')
  fi
  [ "$bindings" = "$want" ] || fail "the service account's bindings must be the chart's only"
  seen "rbac ($SCOPE): $n can-i answers as expected; bindings $(jq length <<< "$bindings")," \
    "the chart's only"
}

# The reader ClusterRole: get, list and watch on remediations, aggregated into view, edit and
# admin, and nothing else.
check_reader() {
  rules=$(k get clusterrole "$READER" -o json | jq -c '.rules')
  want='[{"apiGroups":["kurita.fedeam.com"],"resources":["remediations"],'
  want=$want'"verbs":["get","list","watch"]}]'
  [ "$rules" = "$want" ] || fail "the reader ClusterRole must hold one rule: $want"
  for role in view edit admin; do
    k -n "$PROBE" create serviceaccount "$role" > /dev/null
    k -n "$PROBE" create rolebinding "$role" --clusterrole="$role" \
      --serviceaccount="$PROBE:$role" > /dev/null
  done
  for role in view edit admin; do
    as=system:serviceaccount:$PROBE:$role
    for v in get list watch; do
      wait_for 30 k auth can-i "$v" "$REMEDIATIONS" -n "$PROBE" --as "$as" > /dev/null ||
        fail "$role must $v remediations through the reader ClusterRole"
    done
    for v in create update patch delete deletecollection; do
      if k auth can-i "$v" "$REMEDIATIONS" -n "$PROBE" --as "$as" > /dev/null 2>&1; then
        fail "$role must not $v remediations"
      fi
    done
    for v in get update patch; do
      if k auth can-i "$v" "$REMEDIATIONS" --subresource=status -n "$PROBE" --as "$as" \
        > /dev/null 2>&1; then
        fail "$role must not $v remediations/status"
      fi
    done
  done
  if k auth can-i get nodes --as "system:serviceaccount:$PROBE:view" > /dev/null 2>&1; then
    fail "view bound in a namespace must not get Nodes"
  fi
  seen "reader: one rule get,list,watch; view, edit, admin get/list/watch yes," \
    "create/update/patch/delete/deletecollection and status no; view bound in a namespace" \
    "cannot get nodes"
}

# A crash-looping Deployment and its Incident: one Remediation and one Proposed Event; the same
# Incident again: nothing more.
check_scenario() {
  creates0=$(audit_count create remediations "$SHOP")
  crash_and_report "$SHOP" app '{}' '{}' '{}' '{}'
  rec=$(record_name "$SHOP")
  wait_for 60 k -n "$SHOP" get "$REMEDIATIONS" "$rec" > /dev/null 2>&1 ||
    fail "kurita must create the Remediation $rec within 60 s of its Incident"
  wait_for 30 k -n "$SHOP" get event "$rec.proposed" > /dev/null 2>&1 ||
    fail "kurita must create the Event $rec.proposed"
  sleep 10
  [ "$(remediations_in "$SHOP")" = 1 ] || fail "exactly one Remediation in $SHOP"
  [ "$(kurita_events_in "$SHOP")" = 1 ] || fail "exactly one Proposed Event in $SHOP"
  r=$(record_json "$SHOP")
  inc_uid=$(k -n "$SHOP" get incident "$(incident_name "$SHOP")" -o jsonpath='{.metadata.uid}')
  pod_name=$(jq -r .spec.sample.pod.name "$WORK/incident-$SHOP.json")
  pod_uid=$(jq -r .spec.sample.pod.uid "$WORK/incident-$SHOP.json")
  jq -e --arg u "$inc_uid" --arg pn "$pod_name" --arg pu "$pod_uid" '.spec.action == "inspect"
    and .spec.mode == "proposed" and .spec.decider == "table"
    and .spec.incident.uid == $u and .spec.incident.detection == "D001"
    and .spec.target.kind == "Deployment" and .spec.target.name == "web"
    and .spec.inspect == {what: "previous-logs", object: {kind: "Pod", name: $pn, uid: $pu}}
    and (.spec | has("managedBy") | not)' <<< "$r" > /dev/null ||
    fail "the Remediation must be inspect{previous-logs} of the sample Pod, with no managedBy"
  e=$(event_json "$SHOP")
  jq -e '.reason == "Proposed" and .type == "Normal" and .source.component == "kurita"
    and .involvedObject.kind == "Deployment" and .involvedObject.name == "web"' <<< "$e" \
    > /dev/null || fail "the Event must be a Normal Proposed Event of kurita about the target"
  # The command of the Event is the reference's (src/remediation/event.rs).
  want="kubectl logs --previous --all-containers --ignore-errors -n '$SHOP' 'pod/$pod_name'"
  got=$(jq -r '.message | split("To look, run: ") | last' <<< "$e")
  [ "$got" = "$want" ] || fail "the Event's command must be: $want"
  k -n "$SHOP" describe deployment web | grep -q 'Proposed' ||
    fail "kubectl describe of the target must show the Proposed Event"
  k -n "$SHOP" get events --field-selector reason=Proposed -o name |
    grep -qxF "event/$rec.proposed" ||
    fail "kubectl get events must show the Proposed Event"
  codes=$(audit | jq -s -c --arg n "$SHOP" '[.[] | select(.verb == "create"
    and .objectRef.namespace == $n) | "\(.objectRef.resource) \(.responseStatus.code)"]')
  [ "$(audit_count create remediations "$SHOP")" = $((creates0 + 1)) ] ||
    fail "kurita must send one create of the Remediation"
  seen "scenario: creates $codes; record inspect{previous-logs} Pod; Event Proposed Normal" \
    "about Deployment; describe and get events show it"
  line=$(log_lines 'remediation create' | jq -c 'del(.ts)' | tail -n 1)
  seen "scenario: log $line"

  # The Event again, as kurita's service account: 409.
  jq 'del(.metadata.uid, .metadata.resourceVersion, .metadata.creationTimestamp,
    .metadata.managedFields)' <<< "$e" > "$WORK/event-again.json"
  code=$(raw POST "/api/v1/namespaces/$SHOP/events?fieldValidation=Strict" "$WORK/event-again.json")
  [ "$code" = 409 ] || fail "a second create of the Event must get 409, got $code"
  seen "event again (kurita's token): $code $(body_shape)"

  # The same Incident again, deleted and created: no write.
  before=$(audit | jq -s '[.[] | select(.verb == "create")] | length')
  skipped0=$(lmetric 'kurita_incidents_skipped_total{reason="claimed"}')
  k -n "$SHOP" delete incident "$(incident_name "$SHOP")" > /dev/null
  k create -f "$WORK/incident-$SHOP.json" > /dev/null
  sleep 20
  after=$(audit | jq -s '[.[] | select(.verb == "create")] | length')
  [ "$(remediations_in "$SHOP")" = 1 ] && [ "$(kurita_events_in "$SHOP")" = 1 ] ||
    fail "the same Incident again must give no second Remediation or Event"
  skipped1=$(lmetric 'kurita_incidents_skipped_total{reason="claimed"}')
  creates=$(audit | jq -s -c --arg n "$SHOP" '[.[] | select(.verb == "create"
    and .objectRef.namespace == $n) | "\(.objectRef.resource) \(.responseStatus.code)"]')
  seen "same incident again: kurita creates $((after - before)) more; records 1, events 1;" \
    "skipped{claimed} $skipped0 -> $skipped1; creates in $SHOP so far $creates"
}

# A GitOps marker on the Deployment: managedBy in the record, and still a proposal.
check_gitops() {
  crash_and_report "$GITOPS" app \
    "{\"argocd.argoproj.io/tracking-id\":\"e2e:apps/Deployment:$GITOPS/web\"}" '{}' '{}' '{}'
  wait_for 60 k -n "$GITOPS" get "$REMEDIATIONS" "$(record_name "$GITOPS")" > /dev/null 2>&1 ||
    fail "kurita must create the Remediation in $GITOPS"
  r=$(record_json "$GITOPS")
  jq -e '.spec.managedBy == "argocd" and .spec.action == "inspect"' <<< "$r" > /dev/null ||
    fail "the record must carry managedBy argocd and still propose inspect"
  wait_for 30 k -n "$GITOPS" get event "$(record_name "$GITOPS").proposed" > /dev/null 2>&1 ||
    fail "a GitOps-managed target must still get its Proposed Event"
  seen "gitops: managedBy $(jq -r .spec.managedBy <<< "$r"), action" \
    "$(jq -r .spec.action <<< "$r"), Event yes"
}

# A forged Detected Event, with no Incident, about a Deployment that does crash-loop: nothing.
# kurita reads no Event at all: its service account gets, lists and watches none, anywhere.
check_forged() {
  crashloop "$FORGED" web app '{}' '{}' '{}'
  wait_for 120 crashlooping "$FORGED" web || fail "the Pod of web in $FORGED must crash-loop"
  now=$(iso "$(date +%s)")
  jq -n --arg ns "$FORGED" --arg now "$now" '{apiVersion: "v1", kind: "Event",
    metadata: {name: "web.forged", namespace: $ns},
    involvedObject: {apiVersion: "apps/v1", kind: "Deployment", name: "web", namespace: $ns},
    reason: "Detected", message: "D001 CrashLoopBackOff", type: "Warning",
    source: {component: "kausa"}, firstTimestamp: $now, lastTimestamp: $now, count: 1}' |
    k create -f - > /dev/null
  sleep 15
  [ "$(remediations_in "$FORGED")" = 0 ] || fail "a forged Event must give no Remediation"
  [ "$(kurita_events_in "$FORGED")" = 0 ] || fail "a forged Event must give no Proposed Event"
  n=$(audit | jq -s --arg n "$FORGED" '[.[] | select(.objectRef.namespace == $n
    and .verb != "list" and .verb != "watch")] | length')
  [ "$n" = 0 ] || fail "kurita must send no request about the forged Event, sent $n"
  # The audit log holds kurita's requests, so the count of its reads of Events below means
  # something: its lists of Incidents are there.
  listed=$(audit | jq -s '[.[] | select(.verb == "list" and .objectRef.resource == "incidents")]
    | length')
  [ "$listed" -gt 0 ] || fail "the audit log must hold kurita's lists of Incidents"
  reads=$(audit | jq -s '[.[] | select(.objectRef.resource == "events"
    and (.verb == "get" or .verb == "list" or .verb == "watch"))] | length')
  [ "$reads" -eq 0 ] || fail "kurita's service account must read no Event, it sent $reads reads"
  seen "forged Detected Event about a crash-looping Deployment: records 0, events 0, kurita" \
    "requests in the namespace 0; its reads of Events anywhere 0 (its lists of Incidents $listed)"
}

# Hostile strings in the Incident's metadata, the Pod's annotations and labels and its container's
# name: none in kurita's log, a Remediation or an Event.
check_hostile() {
  # A newline, a log line of its own, an escape sequence, a bell, a right-to-left override and
  # shell syntax around the marker.
  nasty=$(jq -n --arg t "$TOKEN" '"\($t)\n{\"level\":\"error\",\"msg\":\"\($t)\"}\u001b[31m"
    + "\u0007‮'"'"'$(\($t))`\($t)`"')
  pl=$(jq -nc --arg t "$TOKEN" '{("\($t).example/\($t)"): $t, ($t): "\($t)-v"}')
  pa=$(jq -nc --arg t "$TOKEN" --argjson n "$nasty" '{($t): $n, ("\($t).example/msg"): $n}')
  meta=$(jq -nc --argjson l "$pl" --argjson a "$pa" '{labels: $l, annotations: $a}')
  crash_and_report "$HOSTILE" "$TOKEN" '{}' "$pl" "$pa" "$meta"
  wait_for 60 k -n "$HOSTILE" get "$REMEDIATIONS" "$(record_name "$HOSTILE")" > /dev/null 2>&1 ||
    fail "kurita must decide the Incident with hostile metadata"
  wait_for 30 k -n "$HOSTILE" get event "$(record_name "$HOSTILE").proposed" > /dev/null 2>&1 ||
    fail "kurita must create the Event of the hostile Incident"
  in_log=$(kurita_log | grep -c "$TOKEN" || true)
  in_records=$(k get "$REMEDIATIONS" -A -o json | grep -c "$TOKEN" || true)
  in_events=$(k get events -A -o json |
    jq -c '.items[] | select(.source.component == "kurita")' | grep -c "$TOKEN" || true)
  [ "$in_log" = 0 ] || fail "no hostile string may reach kurita's log ($in_log lines)"
  [ "$in_records" = 0 ] || fail "no hostile string may reach a Remediation"
  [ "$in_events" = 0 ] || fail "no hostile string may reach an Event"
  bad=$(kurita_log | jq -R 'fromjson? // "bad"' | jq -s '[.[] | select(. == "bad")] | length')
  [ "$bad" = 0 ] || fail "every line of kurita's log must be one JSON object"
  seen "hostile: record $(jq -r .spec.action <<< "$(record_json "$HOSTILE")"); the marker in" \
    "log 0, records 0, events 0; log lines all JSON"
}

# A valid Remediation in namespace $1, named for fingerprint $2: a copy of kurita's own in SHOP,
# with its own name. Writes $WORK/rem-$2.json.
rem_body() {
  first=$(($(date +%s) - 60))
  record_json "$SHOP" | jq --arg ns "$1" --arg fp "$2" --arg first "$first" '{apiVersion, kind,
    metadata: {name: "kurita.\($fp).\($first)", namespace: $ns},
    spec: (.spec | .incident.fingerprint = $fp | .incident.name = "kausa.\($fp).\($first)")}' \
    > "$WORK/rem-$2.json"
}
rem_name() { jq -r .metadata.name "$WORK/rem-$1.json"; }

# A ResourceQuota on the count of Remediations: kurita's create is refused.
check_quota() {
  jq -n --arg ns "$QUOTA" --arg r "count/$REMEDIATIONS" '{apiVersion: "v1",
    kind: "ResourceQuota", metadata: {name: "remediations", namespace: $ns},
    spec: {hard: {($r): "1"}}}' | k create -f - > /dev/null
  quota_ready() {
    [ -n "$(k -n "$QUOTA" get resourcequota remediations -o 'jsonpath={.status.hard}')" ]
  }
  wait_for 30 quota_ready || fail "the ResourceQuota must get its status"
  fp=$(new_fp)
  rem_body "$QUOTA" "$fp"
  k create -f "$WORK/rem-$fp.json" > /dev/null || fail "the first Remediation must fit the quota"
  fp2=$(new_fp)
  rem_body "$QUOTA" "$fp2"
  code=$(raw POST "$V1/namespaces/$QUOTA/remediations?fieldValidation=Strict" "$WORK/rem-$fp2.json")
  [ "$code" = 403 ] || fail "a create past the quota must get 403, got $code"
  seen "quota, another create with kurita's token: $code $(body_shape)"

  created0=$(lmetric 'kurita_remediation_creates_total{result="created"}')
  unknown0=$(lmetric 'kurita_remediation_creates_total{result="unknown"}')
  exists0=$(lmetric 'kurita_remediation_creates_total{result="exists"}')
  events0=$(lmetric 'kurita_events_created_total{result="created"}')
  crash_and_report "$QUOTA" app '{}' '{}' '{}' '{}'
  refused() { [ "$(audit_count create remediations "$QUOTA")" -ge 1 ]; }
  wait_for 60 refused || fail "kurita must try its create in $QUOTA"
  sleep 10
  [ "$(remediations_in "$QUOTA")" = 1 ] || fail "the quota must keep the second Remediation out"
  [ "$(kurita_events_in "$QUOTA")" = 0 ] || fail "no Proposed Event without its Remediation"
  answer=$(audit | jq -s -c --arg n "$QUOTA" '[.[] | select(.verb == "create"
    and .objectRef.resource == "remediations" and .objectRef.namespace == $n)
    | {code: .responseStatus.code, reason: (.responseStatus.reason // null),
       body: ((.responseObject // {}) | {kind, reason, code})}]')
  [ "$(jq -r '.[0].code' <<< "$answer")" = 403 ] || fail "kurita's create must get 403"
  line=$(log_lines 'remediation create' | jq -c --arg n "$QUOTA" 'select(.namespace == $n)
    | del(.ts)' | tail -n 1)
  jq -e '.result == "unknown"' <<< "${line:-null}" > /dev/null ||
    fail "kurita's log must say result unknown for the refused create, it says: ${line:-nothing}"
  unknown_up() {
    [ "$(lmetric 'kurita_remediation_creates_total{result="unknown"}')" -eq $((unknown0 + 1)) ]
  }
  wait_for 30 unknown_up || fail "the unknown count must rise by one, from $unknown0"
  seen "quota, kurita's create: $answer"
  seen "quota, kurita's log: $line"
  seen "quota, kurita's counts: creates created $created0 -> $(lmetric \
    'kurita_remediation_creates_total{result="created"}'), unknown $unknown0 -> $(lmetric \
    'kurita_remediation_creates_total{result="unknown"}'), exists $exists0 -> $(lmetric \
    'kurita_remediation_creates_total{result="exists"}'); events created $events0 -> $(lmetric \
    'kurita_events_created_total{result="created"}')"
  k -n "$QUOTA" delete resourcequota remediations > /dev/null
}

# A body that breaks one CEL rule, created with kurita's token: $1 the jq filter on the valid
# body, $2 the rule's message.
cel_case() {
  local cfp
  cfp=$(new_fp)
  rem_body "$WRITES" "$cfp"
  jq "$1" "$WORK/rem-$cfp.json" > "$WORK/cel.json"
  code=$(raw POST "$V1/namespaces/$WRITES/remediations?fieldValidation=Strict" "$WORK/cel.json")
  [ "$code" = 422 ] || fail "a Remediation that breaks '$2' must get 422, got $code"
  body_messages | grep -qF "$2" || fail "the 422 must carry the rule's message: $2"
  CEL_SHAPES+=("$(body_shape)")
}

# The answers of the requests kurita sends, as kurita's service account, with the URLs as kurita
# writes them.
check_writes() {
  CEL_SHAPES=()
  fp=$(new_fp)
  rem_body "$WRITES" "$fp"
  path="$V1/namespaces/$WRITES/remediations"
  code=$(raw POST "$path?fieldValidation=Strict" "$WORK/rem-$fp.json")
  [ "$code" = 201 ] || fail "a create must get 201, got $code"
  name=$(rem_name "$fp")
  seen "writes, create: $code kind $(jq -r .kind "$WORK/body.json")"
  code=$(raw POST "$path?fieldValidation=Strict" "$WORK/rem-$fp.json")
  [ "$code" = 409 ] && [ "$(jq -r .reason "$WORK/body.json")" = AlreadyExists ] ||
    fail "a double create must get 409 AlreadyExists, got $code"
  seen "writes, double create: $code $(body_shape)"

  # Every CEL rule broken, one at a time.
  u=$(new_fp)-0000-4000-8000-000000000000
  u=${u:0:8}-${u:8:4}-4000-8000-${u:12:4}00000000
  cel_case 'del(.spec.inspect)' 'inspect is set exactly when action is inspect'
  cel_case '.spec.rolloutUndo = {fromRevision: 2, toRevision: 1, differs: ["image"]}' \
    'rolloutUndo is set exactly when action is rollout-undo'
  cel_case ".spec.deleteEvictedPods = {owner: {name: \"web\", uid: \"$u\"}, pods: []}" \
    'deleteEvictedPods is set exactly when action is delete-evicted-pods'
  cel_case '.spec.raiseMemoryLimit = {container: "app", fromBytes: 1}' \
    'raiseMemoryLimit is set exactly when action is raise-memory-limit'
  cel_case '.spec.setImagePullPolicy = {container: "app", from: "Never"}' \
    'setImagePullPolicy is set exactly when action is set-image-pull-policy'
  cel_case '.spec.reason = "budget"' 'reason is set only with none or needs-human'
  cel_case '.spec.action = "none" | del(.spec.inspect) | .spec.reason = "budget"' \
    'none needs reason not-reproduced or target-replaced'
  cel_case '.spec.action = "needs-human" | del(.spec.inspect) | .spec.reason = "not-reproduced"' \
    'needs-human needs a reason other than not-reproduced and target-replaced'
  cel_case '.spec.incident.detection = "D008" | .spec.action = "rollout-undo" | del(.spec.inspect)
    | .spec.rolloutUndo = {fromRevision: 2, toRevision: 1, differs: ["image"]}' \
    'rollout-undo is allowed for D001 to D005 and D014'
  cel_case ".spec.action = \"delete-evicted-pods\" | del(.spec.inspect)
    | .spec.deleteEvictedPods = {owner: {name: \"web\", uid: \"$u\"}, pods: []}" \
    'delete-evicted-pods is allowed for no detection'
  cel_case '.spec.action = "raise-memory-limit" | del(.spec.inspect)
    | .spec.raiseMemoryLimit = {container: "app", fromBytes: 1}' \
    'raise-memory-limit is allowed for D003 only'
  cel_case '.spec.action = "set-image-pull-policy" | del(.spec.inspect)
    | .spec.setImagePullPolicy = {container: "app", from: "Never"}' \
    'set-image-pull-policy is allowed for D002 only'
  cel_case '.spec.incident.detection = "D002"' 'inspect.what is not allowed for this detection'
  for what in pod-events node quota storage-class metrics-api; do
    cel_case ".spec.inspect.what = \"$what\"" 'inspect.what is not allowed for this detection'
  done
  cel_case '.spec.incident.detection = "D003" | .spec.inspect.what = "node"
    | .spec.inspect.object.kind = "ReplicaSet"' 'inspect node names a Pod'
  cel_case '.spec.action = "rollout-undo" | del(.spec.inspect)
    | .spec.rolloutUndo = {fromRevision: 2, toRevision: 2, differs: ["image"]}' \
    'rolloutUndo.toRevision is below fromRevision'
  if out=$(k -n "$WRITES" patch "$REMEDIATIONS" "$name" --type=merge \
    -p '{"spec":{"proposedAt":"2000-01-01T00:00:00Z"}}' 2>&1); then
    fail "a change of spec must be refused"
  fi
  grep -qF 'spec is immutable' <<< "$out" || fail "a change of spec must be refused as immutable"
  seen "writes, CEL: ${#CEL_SHAPES[@]} creates that each break one rule, each 422 with its" \
    "message; shapes" \
    "$(printf '%s\n' "${CEL_SHAPES[@]}" | sort -u | paste -sd ' ' -); spec change refused" \
    "'spec is immutable'"

  # A pattern, an unknown field with strict validation, and the same field without it (pruned).
  fpp=$(new_fp)
  rem_body "$WRITES" "$fpp"
  jq '.spec.incident.fingerprint = "NOT-HEX"' "$WORK/rem-$fpp.json" > "$WORK/bad.json"
  code=$(raw POST "$path?fieldValidation=Strict" "$WORK/bad.json")
  [ "$code" = 422 ] || fail "a value off its pattern must get 422, got $code"
  seen "writes, pattern broken: $code $(body_shape)"
  jq '.spec.extra = 1' "$WORK/rem-$fpp.json" > "$WORK/bad.json"
  code=$(raw POST "$path?fieldValidation=Strict" "$WORK/bad.json")
  seen "writes, unknown field with fieldValidation=Strict: $code $(body_shape)"
  [ "$code" = 400 ] || [ "$code" = 422 ] || fail "an unknown field must be refused, got $code"
  code=$(raw POST "$path" "$WORK/bad.json")
  [ "$code" = 201 ] || fail "an unknown field without strict validation must be created, got $code"
  jq -e '.spec | has("extra") | not' "$WORK/body.json" > /dev/null ||
    fail "the unknown field must be pruned"
  seen "writes, unknown field without strict validation: $code, the field pruned"

  # Deletes with preconditions, through the trailing "?" kurita sends.
  rv=$(k -n "$WRITES" get "$REMEDIATIONS" "$name" -o 'jsonpath={.metadata.resourceVersion}')
  uid=$(k -n "$WRITES" get "$REMEDIATIONS" "$name" -o 'jsonpath={.metadata.uid}')
  k -n "$WRITES" annotate "$REMEDIATIONS" "$name" e2e/touched=1 > /dev/null
  rv2=$(k -n "$WRITES" get "$REMEDIATIONS" "$name" -o 'jsonpath={.metadata.resourceVersion}')
  jq -n --arg rv "$rv" --arg u "$uid" '{preconditions: {resourceVersion: $rv, uid: $u}}' \
    > "$WORK/pre.json"
  code=$(raw DELETE "$path/$name?" "$WORK/pre.json")
  [ "$code" = 409 ] || fail "a delete with a stale resourceVersion must get 409, got $code"
  seen "writes, delete with a stale resourceVersion: $code $(body_shape)"
  jq -n --arg rv "$rv2" --arg u "$u" '{preconditions: {resourceVersion: $rv, uid: $u}}' \
    > "$WORK/pre.json"
  code=$(raw DELETE "$path/$name?" "$WORK/pre.json")
  [ "$code" = 409 ] || fail "a delete with another UID must get 409, got $code"
  seen "writes, delete with another UID: $code $(body_shape)"
  jq -n --arg rv "$rv2" --arg u "$uid" '{preconditions: {resourceVersion: $rv, uid: $u}}' \
    > "$WORK/pre.json"
  code=$(raw DELETE "$path/$name?" "$WORK/pre.json")
  [ "$code" = 200 ] || [ "$code" = 202 ] || fail "a delete carried out must get 200 or 202"
  gone=no
  k -n "$WRITES" get "$REMEDIATIONS" "$name" > /dev/null 2>&1 || gone=yes
  seen "writes, delete carried out: $code kind $(jq -r .kind "$WORK/body.json"), gone $gone"
  uri=$(audit_all | jq -r --arg n "$name" 'select(.verb == "delete" and .objectRef.name == $n
    and .responseStatus.code < 300) | .requestURI' | tail -n 1)
  case "$uri" in
    *"$name?") seen "writes, the delete's URI as the API server's audit logged it ends with '?'" ;;
    *"$name") seen "writes, the delete's URI as the API server's audit logged it has no '?'" ;;
    *) fail "the audit must log the delete of $name" ;;
  esac

  # A delete of a Remediation with a finalizer.
  fpf=$(new_fp)
  rem_body "$WRITES" "$fpf"
  k create -f "$WORK/rem-$fpf.json" > /dev/null
  fname=$(rem_name "$fpf")
  k -n "$WRITES" patch "$REMEDIATIONS" "$fname" --type=merge \
    -p '{"metadata":{"finalizers":["e2e.kurita.fedeam.com/hold"]}}' > /dev/null
  rv=$(k -n "$WRITES" get "$REMEDIATIONS" "$fname" -o 'jsonpath={.metadata.resourceVersion}')
  uid=$(k -n "$WRITES" get "$REMEDIATIONS" "$fname" -o 'jsonpath={.metadata.uid}')
  jq -n --arg rv "$rv" --arg u "$uid" '{preconditions: {resourceVersion: $rv, uid: $u}}' \
    > "$WORK/pre.json"
  code=$(raw DELETE "$path/$fname?" "$WORK/pre.json")
  kind=$(jq -r .kind "$WORK/body.json")
  dts=$(k -n "$WRITES" get "$REMEDIATIONS" "$fname" -o 'jsonpath={.metadata.deletionTimestamp}')
  [ -n "$dts" ] || fail "a Remediation with a finalizer must stay, with a deletionTimestamp"
  seen "writes, delete with a finalizer: $code kind $kind; stays with a deletionTimestamp"
  k -n "$WRITES" patch "$REMEDIATIONS" "$fname" --type=merge -p '{"metadata":{"finalizers":null}}' \
    > /dev/null
  wait_for 20 sh -c "! kubectl --context '$CONTEXT' -n '$WRITES' get '$REMEDIATIONS' '$fname' \
    > /dev/null 2>&1" || fail "the Remediation must go once its finalizer is removed"

  # The list's leading empty pair, and continue, on a list of six.
  for _ in 1 2 3 4 5; do
    f=$(new_fp)
    rem_body "$WRITES" "$f"
    k create -f "$WORK/rem-$f.json" > /dev/null
  done
  total=$(remediations_in "$WRITES")
  [ "$total" -ge 6 ] || fail "six Remediations are needed in $WRITES"
  code=$(raw GET "$path?&limit=5")
  [ "$code" = 200 ] || fail "the list ?&limit=5 must get 200, got $code"
  items=$(jq '.items | length' "$WORK/body.json")
  cont=$(jq -r '.metadata.continue // "" | @uri' "$WORK/body.json")
  [ "$items" = 5 ] && [ -n "$cont" ] || fail "?&limit=5 must give 5 items and a continue token"
  code2=$(raw GET "$path?&limit=5&continue=$cont")
  rest=$(jq '.items | length' "$WORK/body.json")
  [ "$code2" = 200 ] && [ $((items + rest)) = "$total" ] || fail "continue must give the rest"
  seen "writes, list ?&limit=5 of $total: $code, $items items and a continue token; then" \
    "$code2, $rest items"
  if [ "$SCOPE" = cluster ]; then
    code=$(raw GET "$V1/remediations?&limit=5")
    seen "writes, list of all namespaces ?&limit=5: $code," \
      "$(jq '.items | length' "$WORK/body.json") items"
  fi
  kurita_list=$(audit | jq -r 'select(.verb == "list" and .objectRef.resource == "remediations")
    | .requestURI | sub("/namespaces/[^/]+"; "/namespaces/N")' | sort -u | paste -sd ' ' -)
  seen "writes, kurita's own lists of remediations: $kurita_list"
  code=$(raw GET "/apis/kausa.fedeam.com/v1alpha1/namespaces/$WRITES/incidents?&limit=10")
  [ "$code" = 200 ] || fail "the list of Incidents ?&limit=10 must get 200, got $code"
  code2=$(raw GET \
    "/apis/kausa.fedeam.com/v1alpha1/namespaces/$WRITES/incidents?&watch=true&timeoutSeconds=1")
  code3=$(raw GET "/apis/apps/v1/namespaces/$WRITES/replicasets?&limit=10")
  [ "$code2" = 200 ] && [ "$code3" = 200 ] || fail "?&watch=true and ?&limit=10 must get 200"
  seen "writes, incidents ?&limit=10: $code; incidents ?&watch=true&timeoutSeconds=1: $code2;" \
    "replicasets ?&limit=10: $code3"
  kurita_incidents=$(audit | jq -r 'select(.objectRef.resource == "incidents") | .requestURI
    | sub("/namespaces/[^/]+"; "/namespaces/N") | sub("resourceVersion=[0-9]+"; "resourceVersion=V")
    | sub("timeoutSeconds=[0-9]+"; "timeoutSeconds=T") | sub("continue=[^&]+"; "continue=C")' |
    sort -u | paste -sd ' ' -)
  seen "writes, kurita's own requests on incidents: $kurita_incidents"
  k -n "$WRITES" delete "$REMEDIATIONS" --all > /dev/null
}

# The largest Remediation the API server takes, and a page of five of them.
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
check_largest() {
  fp=$(new_fp)
  rem_body "$BIG" "$fp"
  base=$WORK/rem-$fp.json
  try() { # $1 labels: 0 when created (and deleted again)
    big_body "$base" "probe-$1" "$1"
    if out=$(k create -f "$WORK/big.json" -o name 2>&1); then
      k -n "$BIG" delete "$REMEDIATIONS" "probe-$1" --wait=true > /dev/null
      return 0
    fi
    # The server's reason only: the text before it names a temporary file.
    LAST_REFUSAL=$(printf '%s' "$out" | tr -d '\n' | sed 's/^.*Error from server[^:]*: //;
      s/^error when creating "[^"]*": //' | head -c 160)
    return 1
  }
  lo=0 hi=12000
  try "$hi" && fail "a Remediation with $hi labels must be too large for the tests' bound"
  refusal_hi=$LAST_REFUSAL
  while [ $((hi - lo)) -gt 25 ]; do
    mid=$(((lo + hi) / 2))
    if try "$mid"; then lo=$mid; else hi=$mid; fi
  done
  big_body "$base" "probe-$lo" "$lo"
  request=$(wc -c < "$WORK/big.json" | tr -d ' ')
  for _ in 1 2 3 4 5; do
    big_body "$base" "kurita.$(new_fp).$(($(date +%s) - 60))" "$lo"
    k create -f "$WORK/big.json" > /dev/null
  done
  one=$(k -n "$BIG" get "$REMEDIATIONS" -o name | head -n 1)
  get_bytes=$(k get --raw "$V1/namespaces/$BIG/remediations/${one#*/}" | wc -c | tr -d ' ')
  page_bytes=$(k get --raw "$V1/namespaces/$BIG/remediations?limit=5" | wc -c | tr -d ' ')
  over=no
  [ "$page_bytes" -gt 8388608 ] && over=yes
  seen "largest: $lo labels accepted (request $request bytes), $((lo + 25)) refused; a get" \
    "$get_bytes bytes; a page of 5: $page_bytes bytes, over 8 MiB: $over"
  seen "largest: the refusal: $(printf '%s' "$refusal_hi" | sed 's/[0-9]\{4,\}/N/g' | cut -c1-120)"
  k -n "$BIG" delete "$REMEDIATIONS" --all > /dev/null
}

# The seven commands of the Proposed Event, each on an object of its kind (src/remediation/
# event.rs), through a kubectl that adds the kind context and, with KURITA_E2E_AS, a subject.
kubectl_shim() {
  mkdir -p "$WORK/bin"
  real=$(command -v kubectl)
  cat > "$WORK/bin/kubectl" << EOF
#!/bin/sh
if [ -n "\${KURITA_E2E_AS:-}" ]; then
  exec "$real" --context "$CONTEXT" --as "\$KURITA_E2E_AS" "\$@"
fi
exec "$real" --context "$CONTEXT" "\$@"
EOF
  chmod +x "$WORK/bin/kubectl"
}
run_cmd() { # $1 the command; prints the exit code, keeps the output in $WORK/cmd.out
  set +e
  PATH="$WORK/bin:$PATH" sh -c "$1" > "$WORK/cmd.out" 2>&1
  rc=$?
  set -e
  echo "$rc"
}
pod_restarted() {
  [ "$(k -n "$INSPECT" get pod "$1" -o 'jsonpath={.status.containerStatuses[0].restartCount}')" \
    -ge 1 ] 2> /dev/null
}
job_failed() {
  k -n "$INSPECT" get job "$1" -o json |
    jq -e 'any(.status.conditions[]?; .type == "Failed" and .status == "True")' > /dev/null
}

check_inspect_commands() {
  kubectl_shim
  ns=$INSPECT
  # A Pod with an init container that succeeds and a main container that crash-loops.
  cat << EOF | k apply -f - > /dev/null
apiVersion: v1
kind: Pod
metadata: {name: initcrash, namespace: $ns}
spec:
  initContainers:
    - {name: init, image: $IMAGE, imagePullPolicy: Never, args: ["--version"]}
  containers:
    - {name: main, image: $IMAGE, imagePullPolicy: Never, args: ["e2e-no-such-argument"]}
EOF
  # A Job whose Pod's init container fails.
  cat << EOF | k apply -f - > /dev/null
apiVersion: batch/v1
kind: Job
metadata: {name: initfail, namespace: $ns}
spec:
  backoffLimit: 0
  template:
    spec:
      restartPolicy: Never
      initContainers:
        - {name: init, image: $IMAGE, imagePullPolicy: Never, args: ["e2e-no-such-argument"]}
      containers:
        - {name: main, image: $IMAGE, imagePullPolicy: Never, args: ["--version"]}
EOF
  # An indexed Job: index 0 fails for good, index 1 keeps running.
  cat << EOF | k apply -f - > /dev/null
apiVersion: batch/v1
kind: Job
metadata: {name: picks, namespace: $ns}
spec:
  completionMode: Indexed
  completions: 2
  parallelism: 2
  backoffLimitPerIndex: 0
  maxFailedIndexes: 1
  template:
    spec:
      restartPolicy: Never
      containers:
        - name: main
          image: $PYTHON_IMAGE
          imagePullPolicy: Never
          command:
            - sh
            - -c
            - |
              echo "index-\$JOB_COMPLETION_INDEX"
              [ "\$JOB_COMPLETION_INDEX" = 1 ] && exec sleep 600
              exit 1
EOF
  wait_for 120 pod_restarted initcrash || fail "the Pod initcrash must restart"
  wait_for 120 job_failed initfail || fail "the Job initfail must fail"
  picks_ready() {
    k -n "$ns" get pods -l batch.kubernetes.io/job-name=picks -o json | jq -e '
      ([.items[] | select(.status.phase == "Failed")] | length) >= 1 and
      ([.items[] | select(.status.phase == "Running")] | length) == 1' > /dev/null
  }
  wait_for 120 picks_ready || fail "the Job picks must have a failed Pod and a running one"

  uid=$(k -n "$ns" get pod initcrash -o 'jsonpath={.metadata.uid}')
  c1="kubectl logs --previous --all-containers --ignore-errors -n '$ns' 'pod/initcrash'"
  # Recorded, not required: the node may have removed the container that --previous names (the
  # one of lastState) by the time the command runs. The same without --previous for comparison.
  printed() { grep -q 'e2e-no-such-argument' "$WORK/cmd.out" && echo yes || echo no; }
  unread() { grep -c 'unable to retrieve container logs' "$WORK/cmd.out" || true; }
  restarts=$(k -n "$ns" get pod initcrash -o 'jsonpath={.status.containerStatuses[0].restartCount}')
  rc=$(run_cmd "$c1")
  log1=$(printed)
  errs=$(grep -c '^error:' "$WORK/cmd.out" || true)
  un1=$(unread)
  bare=$(run_cmd "kubectl logs --previous --all-containers -n '$ns' 'pod/initcrash'")
  rc_now=$(run_cmd "kubectl logs --all-containers --ignore-errors -n '$ns' 'pod/initcrash'")
  seen "inspect, previous-logs pod (init ok, main crash-looping, $restarts restarts): exit $rc," \
    "crash log printed $log1, error lines $errs, 'unable to retrieve container logs' lines $un1;" \
    "without --ignore-errors: exit $bare; without --previous: exit $rc_now, crash log printed" \
    "$(printed)"
  c2="kubectl logs --all-containers --ignore-errors -n '$ns' 'job/initfail'"
  rc=$(run_cmd "$c2")
  grep -q 'e2e-no-such-argument' "$WORK/cmd.out" ||
    fail "previous-logs of the Job must print the failed init container's log"
  errs=$(grep -c '^error:' "$WORK/cmd.out" || true)
  bare=$(run_cmd "kubectl logs --all-containers -n '$ns' 'job/initfail'")
  seen "inspect, previous-logs job (init failed): exit $rc, the init log printed; errors $errs;" \
    "without --ignore-errors: exit $bare"
  rc=$(run_cmd "kubectl logs --all-containers --ignore-errors -n '$ns' 'job/picks'")
  picked=$(grep -o 'index-[01]' "$WORK/cmd.out" | head -n 1)
  seen "inspect, kubectl logs job/ with a failed Pod and a running one: exit $rc, printed" \
    "${picked:-nothing} (index-0 is the failed one)"
  c3="kubectl get events -n '$ns' --field-selector"
  c3="$c3 'involvedObject.name=initcrash,involvedObject.uid=$uid'"
  rc=$(run_cmd "$c3")
  [ "$rc" = 0 ] && [ "$(wc -l < "$WORK/cmd.out")" -ge 2 ] || fail "pod-events must list Events"
  seen "inspect, pod-events: exit $rc, $(($(wc -l < "$WORK/cmd.out") - 1)) Events"
  node_cmd() {
    echo "kubectl get -n '$ns' 'pod/initcrash' -o 'jsonpath={.metadata.uid} {.spec.nodeName}' |" \
      "{ read -r u n; [ \"\$u\" = '$1' ] && [ -n \"\$n\" ] && kubectl describe node \"\$n\"; }"
  }
  rc=$(run_cmd "$(node_cmd "$uid")")
  { [ "$rc" = 0 ] && grep -q '^Name:' "$WORK/cmd.out"; } ||
    fail "node must describe the node as admin"
  k -n "$ns" create serviceaccount viewer > /dev/null
  k -n "$ns" create rolebinding viewer --clusterrole=view --serviceaccount="$ns:viewer" > /dev/null
  export KURITA_E2E_AS=system:serviceaccount:$ns:viewer
  wait_for 20 kubectl --context "$CONTEXT" --as "$KURITA_E2E_AS" -n "$ns" get pod initcrash \
    > /dev/null 2>&1 || fail "view must read the Pod"
  rc_view=$(run_cmd "$(node_cmd "$uid")")
  forbidden=no
  grep -q 'forbidden' "$WORK/cmd.out" && forbidden=yes
  unset KURITA_E2E_AS
  [ "$rc_view" != 0 ] && [ "$forbidden" = yes ] || fail "node as view must be refused the node"
  k -n "$ns" delete pod initcrash --wait=true > /dev/null
  cat << EOF | k apply -f - > /dev/null
apiVersion: v1
kind: Pod
metadata: {name: initcrash, namespace: $ns}
spec:
  containers:
    - {name: main, image: $IMAGE, imagePullPolicy: Never, args: ["--version"]}
  restartPolicy: Never
EOF
  wait_for 30 sh -c "[ -n \"\$(kubectl --context '$CONTEXT' -n '$ns' get pod initcrash \
    -o 'jsonpath={.spec.nodeName}')\" ]" || fail "the new Pod must be scheduled"
  rc_new=$(run_cmd "$(node_cmd "$uid")")
  described=no
  grep -q '^Name:' "$WORK/cmd.out" && described=yes
  [ "$described" = no ] || fail "node must describe no node once the Pod is replaced"
  seen "inspect, node: admin exit $rc, the node described; view exit $rc_view, forbidden;" \
    "the Pod replaced under its name: exit $rc_new, no node described"

  # quota: a ReplicaSet and the quotas of its namespace.
  k -n "$INSPECTQ" create quota pods --hard=pods=10 > /dev/null
  cat << EOF | k apply -f - > /dev/null
apiVersion: apps/v1
kind: ReplicaSet
metadata: {name: rs, namespace: $INSPECTQ}
spec:
  replicas: 0
  selector: {matchLabels: {app: rs}}
  template:
    metadata: {labels: {app: rs}}
    spec:
      containers: [{name: main, image: $IMAGE, imagePullPolicy: Never}]
EOF
  cmd="kubectl describe -n '$INSPECTQ' 'replicaset/rs';"
  rc=$(run_cmd "$cmd kubectl describe resourcequota -n '$INSPECTQ'")
  { [ "$rc" = 0 ] && grep -q '^Name:' "$WORK/cmd.out"; } || fail "quota must describe both"
  seen "inspect, quota: exit $rc"
  cat << EOF | k apply -f - > /dev/null
apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: data, namespace: $ns}
spec:
  accessModes: [ReadWriteOnce]
  resources: {requests: {storage: 1Mi}}
---
apiVersion: autoscaling/v2
kind: HorizontalPodAutoscaler
metadata: {name: web, namespace: $ns}
spec:
  scaleTargetRef: {apiVersion: apps/v1, kind: Deployment, name: web}
  minReplicas: 1
  maxReplicas: 2
  metrics:
    - type: Resource
      resource: {name: cpu, target: {type: Utilization, averageUtilization: 50}}
EOF
  rc=$(run_cmd "kubectl describe -n '$ns' 'persistentvolumeclaim/data'")
  { [ "$rc" = 0 ] && grep -q '^Name:' "$WORK/cmd.out"; } ||
    fail "storage-class must describe the PVC"
  seen "inspect, storage-class: exit $rc"
  rc=$(run_cmd "kubectl describe -n '$ns' 'horizontalpodautoscaler/web'")
  { [ "$rc" = 0 ] && grep -q '^Name:' "$WORK/cmd.out"; } || fail "metrics-api must describe the HPA"
  seen "inspect, metrics-api: exit $rc"
}

# The metrics endpoint's write limit, against a client that never reads (on Linux, in the
# cluster).
check_metrics_writer() {
  pod=$(holder)
  ip=$(k -n "$SYSTEM" get pod "$pod" -o 'jsonpath={.status.podIP}')
  cat > "$WORK/slow.py" << 'EOF'
import json, socket, sys, time
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1)
s.connect((sys.argv[1], 9090))
s.sendall(b"GET /metrics HTTP/1.1\r\nHost: kurita\r\n\r\n")
port = ":%04X" % s.getsockname()[1]
def state():
    for f in ("/proc/net/tcp", "/proc/net/tcp6"):
        for line in open(f).read().splitlines()[1:]:
            p = line.split()
            if p[1].endswith(port):
                return int(p[3], 16), int(p[4].split(":")[1], 16)
    return None, None
t0 = time.monotonic()
closed_after = None
st = rx = None
for _ in range(20):
    time.sleep(0.5)
    st, rx = state()
    if st == 8:
        closed_after = round(time.monotonic() - t0, 1)
        break
queued = rx
data = b""
s.settimeout(5)
try:
    while True:
        chunk = s.recv(65536)
        if not chunk:
            break
        data += chunk
except OSError:
    pass
print(json.dumps({"rcvbuf": s.getsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF),
                  "fin_after_s": closed_after, "queued_unread": queued,
                  "answer_bytes": len(data), "state": st}))
EOF
  k -n "$PROBE" create configmap slow --from-file=slow.py="$WORK/slow.py" > /dev/null
  cat << EOF | k apply -f - > /dev/null
apiVersion: v1
kind: Pod
metadata: {name: slow, namespace: $PROBE}
spec:
  restartPolicy: Never
  containers:
    - name: slow
      image: $PYTHON_IMAGE
      imagePullPolicy: Never
      command: ["python3", "-I", "/probe/slow.py", "$ip"]
      volumeMounts: [{name: probe, mountPath: /probe}]
  volumes: [{name: probe, configMap: {name: slow}}]
EOF
  done_() {
    phase=$(k -n "$PROBE" get pod slow -o 'jsonpath={.status.phase}')
    [ "$phase" = Succeeded ] || [ "$phase" = Failed ]
  }
  wait_for 90 done_ || fail "the slow client must finish"
  out=$(k -n "$PROBE" logs slow | tail -n 1)
  jq -e . <<< "$out" > /dev/null || fail "the slow client must print its result"
  seen "metrics writer, a client with SO_RCVBUF 1 that does not read: $out"
}

# Two replicas: one leader; a leader deleted, the other takes over within the bound; an upgrade
# with no change keeps the holder; the Lease deleted and installed again, the old leader's
# renewal gets 409.
check_lease() {
  install_kurita --reuse-values --set replicaCount=2
  # wc pads its count with blanks on some systems: the count compared as a number.
  two() { [ "$(kurita_pods | wc -w)" -eq 2 ]; }
  wait_for 120 two || fail "two replicas must run"
  wait_for 60 leader_ready || fail "one replica must lead"
  leader=$(holder)
  answers=""
  for p in $(kurita_pods); do
    standby_ready() { [ "$(endpoint "$1" readyz 2> /dev/null)" != "" ]; }
    wait_for 30 standby_ready "$p" || fail "every replica must answer /readyz"
    answers="$answers $p=$(endpoint "$p" readyz)"
  done
  leaders=$(for p in $(kurita_pods); do endpoint "$p" readyz; echo; done |
    grep -c '^ready$' || true)
  [ "$leaders" = 1 ] || fail "exactly one replica must answer ready, $leaders do"
  seen "lease: two replicas, one leader; /readyz 200 ready and 200 standby"

  pods0=$(kurita_pods)
  install_kurita --reuse-values
  sleep 15
  [ "$(holder)" = "$leader" ] || fail "helm upgrade with no change must keep holderIdentity"
  [ "$(kurita_pods)" = "$pods0" ] || fail "helm upgrade with no change must keep the Pods"
  seen "lease: helm upgrade with no change keeps holderIdentity and the Pods"

  save_logs
  start=$(date +%s)
  k -n "$SYSTEM" delete pod "$leader" --wait=false > /dev/null
  taken() { h2=$(holder); [ -n "$h2" ] && [ "$h2" != "$leader" ]; }
  wait_for $((TAKEOVER_BOUND + 20)) taken || fail "the other replica must take the Lease"
  took=$(($(date +%s) - start))
  [ "$took" -le "$TAKEOVER_BOUND" ] ||
    fail "the takeover took $took s, past the bound of $TAKEOVER_BOUND s"
  seen "lease: the leader's Pod deleted, taken over in $took s (bound $TAKEOVER_BOUND s);" \
    "'lease released' lines $(log_lines 'lease released' | wc -l | tr -d ' ')"

  wait_for 60 leader_ready || fail "the new leader must be ready"
  conflicts0=$(audit_count patch leases "$SYSTEM" 409)
  # Which replica sends the 409: the audit log's source address against the Pods' addresses.
  renewer=$(holder)
  ips=$(k -n "$SYSTEM" get pods -l app.kubernetes.io/name=kurita -o json |
    jq -c '[.items[] | select(.status.podIP != null) | {(.status.podIP): .metadata.name}] | add')
  old=$(k -n "$SYSTEM" get lease "$LEASE" -o json)
  old_rv=$(jq -r .metadata.resourceVersion <<< "$old")
  jq '{apiVersion, kind, spec: {},
    metadata: (.metadata | {name, namespace, labels, annotations})}' \
    <<< "$old" > "$WORK/lease.json"
  k -n "$SYSTEM" delete lease "$LEASE" > /dev/null
  k create -f "$WORK/lease.json" > /dev/null
  new_rv=$(k -n "$SYSTEM" get lease "$LEASE" -o 'jsonpath={.metadata.resourceVersion}')
  conflict() { [ "$(audit_count patch leases "$SYSTEM" 409)" -gt "$conflicts0" ]; }
  wait_for 30 conflict || fail "the old leader's renewal must get 409 on the new Lease"
  from=$(audit | jq -s -r --argjson ips "$ips" --argjson skip "$conflicts0" '[.[]
    | select(.objectRef.resource == "leases" and .verb == "patch"
      and .responseStatus.code == 409)][$skip:]
    | map($ips[.sourceIPs[0]] // "an address of no kurita Pod (\(.sourceIPs[0]))") | unique
    | join(", ")')
  [ "$from" = "$renewer" ] ||
    fail "the 409 must come from the holder before the delete, $renewer; it came from $from"
  wait_for 60 leader_ready || fail "a replica must lead the new Lease"
  others=$(audit | jq -s -c '[.[] | select(.objectRef.resource == "leases" and .verb == "patch")
    | .responseStatus.code] | group_by(.) | map({code: .[0], n: length})')
  seen "lease: deleted and installed again (resourceVersion $old_rv -> $new_rv, new is" \
    "$([ "$new_rv" -gt "$old_rv" ] && echo higher || echo 'not higher')); the renewal got 409," \
    "sent from the holder before the delete (by its Pod's address); a replica leads again;" \
    "patches by code $others"
  install_kurita --reuse-values --set replicaCount=1
}

# Release names the chart is installed under: one that starts with a digit, one with a dot.
check_release_names() {
  h uninstall "$RELEASE" -n "$SYSTEM" --wait > /dev/null
  for name in 1e2e e2e.kurita; do
    args=(--namespace "$NAMES" --set image.repository=kurita --set image.tag=e2e
      --set image.pullPolicy=Never --set "rbac.scope=$SCOPE")
    [ "$SCOPE" = namespaced ] && args+=(--set "rbac.namespaces={$NAMES}")
    if out=$(h install "$name" charts/kurita "${args[@]}" --wait --timeout 120s 2>&1); then
      seen "release name $name: installed and ready"
    else
      kind_=$(grep -oE 'Service "[^"]+" is invalid' <<< "$out" | head -n 1 || true)
      [ -n "$kind_" ] || fail "the install of release $name failed otherwise: ${out:0:300}"
      # The rule the API server names, as its message words it.
      rule=$(grep -oE '(lowercase )?(RFC 1123|DNS-1035|DNS-1123) (label|subdomain)' <<< "$out" |
        head -n 1 || true)
      seen "release name $name: refused: $kind_ (metadata.name, not a ${rule:-name it takes})"
    fi
    h uninstall "$name" -n "$NAMES" --wait > /dev/null 2>&1 || true
  done
}

# ---------------------------------------------------------------------------------------------

# kurita's own requests over the whole run, as the audit log records them: each verb, resource
# and query (its keys, with the values dropped) with its status and count, and how long its
# completed watches of Incidents lasted. The empty pair kurita's URLs start with shows as `?&`.
check_requests() {
  shapes=$(audit | jq -s -c '[.[] | select(.stage == "ResponseComplete")
    | "\(.verb) \(.objectRef.resource)\(.requestURI | sub("^[^?]*"; "") | gsub("=[^&]*"; "="))"
      + " \(.responseStatus.code)"] | group_by(.) | map("\(.[0]) x\(length)")')
  [ "$(jq 'length' <<< "$shapes")" -gt 0 ] || fail "the audit log must hold kurita's requests"
  seen "requests: $shapes"
  watches=$(audit | jq -s -c '[.[] | select(.objectRef.resource == "incidents"
    and .verb == "watch" and .stage == "ResponseComplete")
    | ((.stageTimestamp | sub("\\.[0-9]+Z$"; "Z") | fromdate)
      - (.requestReceivedTimestamp | sub("\\.[0-9]+Z$"; "Z") | fromdate))]')
  seen "requests: completed watches of Incidents lasted $watches s"
}

# The memory kurita's containers use after the checks above, as the node's container runtime
# reports it: a measure of the chart's 256Mi limit with a few namespaces and a handful of
# Incidents, not the worst case of the reference page.
check_memory() {
  for pod in $(kurita_pods); do
    id=$(docker exec "$CLUSTER-control-plane" crictl ps -q --label "io.kubernetes.pod.name=$pod" \
      --label io.kubernetes.container.name=kurita)
    [ -n "$id" ] || fail "no container kurita in the Pod $pod"
    bytes=$(docker exec "$CLUSTER-control-plane" crictl stats -o json "$id" |
      jq -r '.stats[0].memory.workingSetBytes.value // empty')
    [ -n "$bytes" ] || fail "the container runtime must report the memory of the Pod $pod"
    # The process's resident memory and its peak, from the node's /proc.
    pid=$(docker exec "$CLUSTER-control-plane" crictl inspect -o json "$id" | jq -r '.info.pid')
    rss=$(docker exec "$CLUSTER-control-plane" cat "/proc/$pid/status" |
      awk '/^Vm(RSS|HWM):/ {printf "%s %s %s; ", $1, $2, $3}')
    seen "memory: kurita working set $((bytes / 1024)) KiB (limit 256Mi); ${rss% }"
  done
}

main() {
  require_free_name
  build_images
  create_cluster
  load_images
  for ns in "${ALL_NAMESPACES[@]}" "$NAMES"; do k create namespace "$ns" > /dev/null; done
  started=$(date +%s)
  install_kurita
  check_not_installed
  check_source_ready
  start_api
  check_rbac
  check_reader
  check_scenario
  check_gitops
  check_forged
  check_hostile
  check_quota
  check_writes
  check_inspect_commands
  check_metrics_writer
  check_memory
  check_lease
  check_largest
  check_requests
  check_release_names
  seen "all checks passed ($SCOPE scope) in $(($(date +%s) - started)) s after the install"
}

main "$@"
